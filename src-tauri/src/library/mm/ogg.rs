//! Port of music-metadata 7.14 ogg/OggParser.js with its Vorbis, Opus, Speex
//! and Theora page consumers.

use super::collector::Collector;
use super::tokenizer::{fail, PErr, PResult, Tokenizer};
use super::util::{self, Enc};
use super::vorbis;

#[derive(Clone, Copy)]
struct PageHeader {
    continued: bool,
    first: bool,
    last: bool,
    granule: f64,
}

enum Kind {
    Vorbis,
    Opus { pre_skip: i16, last_pos: f64 },
    Speex,
    Theora,
}

struct Consumer {
    kind: Kind,
    segments: Vec<Vec<u8>>,
}

fn packet_type(page: &[u8]) -> PResult<u8> {
    util::node_u8(page, 0)
}

impl Consumer {
    fn parse_page(&mut self, c: &mut Collector, t: &Tokenizer, h: PageHeader, page: Vec<u8>) -> PResult<()> {
        if let Kind::Theora = self.kind {
            if h.first {
                c.set_format_codec("Theora");
                let nombr = util::be_u24(&page, 37)?;
                c.format.bitrate = Some(nombr as f64);
            }
            return Ok(());
        }
        if h.first {
            self.parse_first_page(c, &page)?;
        } else {
            if h.continued {
                if self.segments.is_empty() {
                    return fail("Cannot continue on previous page");
                }
                self.segments.push(page.clone());
            }
            if h.last || !h.continued {
                if !self.segments.is_empty() {
                    let full = self.segments.concat();
                    self.parse_full_page(c, t, &full)?;
                }
                self.segments = if h.last { Vec::new() } else { vec![page] };
            }
        }
        if h.last {
            self.calculate_duration(c, t, h);
        }
        Ok(())
    }

    fn flush(&mut self, c: &mut Collector, t: &Tokenizer) -> PResult<()> {
        if let Kind::Theora = self.kind {
            return Ok(());
        }
        let full = self.segments.concat();
        self.parse_full_page(c, t, &full)
    }

    fn parse_first_page(&mut self, c: &mut Collector, page: &[u8]) -> PResult<()> {
        match &mut self.kind {
            Kind::Vorbis => {
                c.set_format_codec("Vorbis I");
                let pt = packet_type(page)?;
                if util::buf_to_string(page, Enc::Ascii, 1, 7) != "vorbis" {
                    return fail("Metadata does not look like Vorbis");
                }
                if pt != 1 {
                    return fail("First Ogg page should be type 1: the identification header");
                }
                let sample_rate = util::le_u32(page, 12)?;
                let nominal = util::le_u32(page, 20)?;
                util::le_u32(page, 24)?; // bitrateMin, read through the same DataView
                c.format.sample_rate = Some(sample_rate as f64);
                c.format.bitrate = Some(nominal as f64);
            }
            Kind::Opus { pre_skip, .. } => {
                c.set_format_codec("Opus");
                if page.len() < 19 {
                    return fail("ID-header-page 0 should be at least 19 bytes long");
                }
                if util::buf_to_string(page, Enc::Ascii, 0, 8) != "OpusHead" {
                    return fail("Illegal ogg/Opus magic-signature");
                }
                *pre_skip = util::node_i16le(page, 10)?;
                c.format.sample_rate = Some(util::node_i32le(page, 12)? as f64);
            }
            Kind::Speex => {
                let version = util::buf_to_string(page, Enc::Ascii, 8, 28);
                let version = util::trim_right_null(&version).to_string();
                // Speex.Header reads all twelve int32 fields, in order.
                let mut f = [0i32; 13];
                for (i, off) in (28usize..=76).step_by(4).enumerate() {
                    f[i] = util::node_i32le(page, off)?;
                }
                let (rate, bitrate) = (f[2], f[6]);
                c.set_format_codec(format!("Speex {version}"));
                c.format.sample_rate = Some(rate as f64);
                if bitrate != -1 {
                    c.format.bitrate = Some(bitrate as f64);
                }
            }
            Kind::Theora => {}
        }
        Ok(())
    }

    fn parse_full_page(&mut self, c: &mut Collector, t: &Tokenizer, page: &[u8]) -> PResult<()> {
        match &mut self.kind {
            Kind::Opus { last_pos, .. } => {
                if util::buf_to_string(page, Enc::Ascii, 0, 8) == "OpusTags" {
                    vorbis::comment_list(c, page, 8)?;
                    *last_pos = t.pos as f64 - page.len() as f64;
                }
                Ok(())
            }
            _ => {
                if packet_type(page)? == 3 {
                    vorbis::comment_list(c, page, 7)?;
                }
                Ok(())
            }
        }
    }

    fn calculate_duration(&self, c: &mut Collector, t: &Tokenizer, h: PageHeader) {
        let sr = c.format.sample_rate.filter(|s| *s != 0.0 && !s.is_nan());
        match &self.kind {
            Kind::Theora => {}
            Kind::Opus { pre_skip, last_pos } => {
                if sr.is_some() {
                    let duration = (h.granule - *pre_skip as f64) / 48000.0;
                    c.format.duration = Some(duration);
                    if *last_pos != -1.0 && t.size > 0 && duration != 0.0 && !duration.is_nan() {
                        c.format.bitrate = Some(8.0 * (t.size as f64 - *last_pos) / duration);
                    }
                }
            }
            _ => {
                if let Some(sr) = sr {
                    c.format.duration = Some(h.granule / sr);
                }
            }
        }
    }
}

pub fn parse(c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
    let mut consumer: Option<Consumer> = None;
    let mut header: Option<PageHeader> = None;
    let mut page_number: Option<u32> = None;
    let r = pages(c, t, &mut consumer, &mut header, &mut page_number);
    match r {
        Ok(()) => Ok(()),
        Err(PErr::Eof) => {
            if let Some(h) = header {
                match consumer.as_ref() {
                    Some(cons) => cons.calculate_duration(c, t, h),
                    None => return fail("Cannot read properties of undefined (reading 'calculateDuration')"),
                }
            }
            Ok(())
        }
        Err(PErr::Msg(m)) if m.starts_with("FourCC") => {
            if page_number.is_some_and(|n| n > 0) {
                match consumer.as_mut() {
                    Some(cons) => cons.flush(c, t)?,
                    None => return fail("Cannot read properties of undefined (reading 'flush')"),
                }
            }
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn pages(
    c: &mut Collector,
    t: &mut Tokenizer,
    consumer: &mut Option<Consumer>,
    header: &mut Option<PageHeader>,
    page_number: &mut Option<u32>,
) -> PResult<()> {
    loop {
        let hb = t.read(27)?;
        if util::fourcc(&hb[..4])? != "OggS" {
            return fail("Invalid Ogg capture pattern");
        }
        let h = PageHeader {
            continued: hb[5] & 1 != 0,
            first: hb[5] & 2 != 0,
            last: hb[5] & 4 != 0,
            granule: util::le_u64(&hb, 6)? as f64,
        };
        *header = Some(h);
        *page_number = Some(util::le_u32(&hb, 18)?);
        let segs = t.read(hb[26] as usize)?;
        let total: usize = segs.iter().map(|&b| b as usize).sum();
        let page = t.read(total)?;
        if h.first {
            let id = util::buf_to_string(&page, Enc::Ascii, 0, 7);
            let kind = match id.as_str() {
                "\u{1}vorbis" => Kind::Vorbis,
                "OpusHea" => Kind::Opus { pre_skip: 0, last_pos: -1.0 },
                "Speex  " => Kind::Speex,
                "fishead" | "\u{0}theora" => Kind::Theora,
                _ => return fail(format!("gg audio-codec not recognized (id={id})")),
            };
            *consumer = Some(Consumer { kind, segments: Vec::new() });
        }
        match consumer.as_mut() {
            Some(cons) => cons.parse_page(c, t, h, page)?,
            None => return fail("Cannot read properties of undefined (reading 'parsePage')"),
        }
        if h.last {
            return Ok(());
        }
    }
}
