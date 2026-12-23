//! Port of music-metadata 7.14 mp4/MP4Parser.js + Atom.js for M4A/MP4/ALAC.
//! Atom lengths are JS numbers in the original, so they're f64 here, and the
//! quirks are kept: a 64-bit atom size still counts an 8-byte header, a
//! `meta` atom without `hdlr` skips 4 bytes, and duration/bitrate come from
//! the first audio track's mdhd and the last mdat.

use super::collector::{Collector, Picture, TagType, TagVal, Val};
use super::tokenizer::{fail, PResult, Tokenizer};
use super::util;

#[derive(Default)]
struct Track {
    time_scale: Option<f64>,
    duration: Option<f64>,
    ssd: Option<Vec<Ssd>>,
    stts: Option<Vec<(i32, i32)>>,
}

struct Ssd {
    data_format: String,
    desc: Option<Desc>,
}

struct Desc {
    channels: i16,
    sample_rate: f64,
}

struct Header {
    length: f64,
    name: String,
}

impl Header {
    fn payload(&self, remaining: f64) -> f64 {
        // `extended` is tested after the 64-bit size replaced `length`, so it is
        // (practically) always false and the header always counts as 8 bytes.
        let hlen = if self.length == 1.0 { 16.0 } else { 8.0 };
        (if self.length == 0.0 { remaining } else { self.length }) - hlen
    }
}

#[derive(Default)]
struct Mp4 {
    tracks: Vec<Track>,
    audio_length: f64,
}

/// Which dataHandler readAtoms was given: the parser's own, or the one
/// parseMetadataItemData passes for the children of an ilst item.
enum Handler<'a> {
    Main,
    Item(&'a mut String),
}

fn encoder(fmt: &str) -> Option<&'static str> {
    Some(match fmt {
        "raw" => "raw",
        "MAC3" => "MACE 3:1",
        "MAC6" => "MACE 6:1",
        "ima4" => "IMA 4:1",
        "ulaw" | "alaw" => "uLaw 2:1",
        "Qclp" => "QUALCOMM PureVoice",
        ".mp3" => "MPEG-1 layer 3",
        "alac" => "ALAC",
        "ac-3" => "AC-3",
        "mp4a" => "MPEG-4/AAC",
        "mp4s" => "MP4S",
        "c608" => "CEA-608",
        "c708" => "CEA-708",
        _ => return None,
    })
}

fn no_track<T>(prop: &str) -> PResult<T> {
    fail(format!("Cannot set properties of undefined (setting '{prop}')"))
}

/// Read `len` bytes as a token; a negative length is Buffer.alloc's RangeError.
fn read_len(t: &mut Tokenizer, len: f64) -> PResult<Vec<u8>> {
    if len < 0.0 {
        return fail(format!(
            "The value of \"size\" is out of range. It must be >= 0 && <= 9007199254740991. Received {}",
            util::js_number_string(len)
        ));
    }
    t.read(len as usize)
}

pub fn parse(c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
    let mut m = Mp4::default();
    let mut remaining = t.size as f64;
    while t.size == 0 || remaining > 0.0 {
        match t.peek(8) {
            Ok(h) if h[4..8] == [0, 0, 0, 0] => break,
            Ok(_) => {}
            Err(_) => break,
        }
        let root = m.read_atom(c, t, None, remaining, &mut Handler::Main)?;
        remaining -= if root.length == 0.0 { remaining } else { root.length };
    }
    m.finish(c)
}

impl Mp4 {
    fn read_atom(
        &mut self,
        c: &mut Collector,
        t: &mut Tokenizer,
        parent: Option<&str>,
        remaining: f64,
        handler: &mut Handler,
    ) -> PResult<Header> {
        let hb = t.read(8)?;
        let mut header = Header {
            length: util::be_u32(&hb, 0)? as f64,
            name: hb[4..8].iter().map(|&b| b as char).collect(),
        };
        if header.length == 1.0 {
            let ext = t.read(8)?;
            header.length = util::be_u64(&ext, 0)? as f64;
        }
        let payload = header.payload(remaining);
        match header.name.as_str() {
            "moov" | "udta" | "trak" | "mdia" | "minf" | "stbl" | "<id>" | "ilst" | "tref" => {
                let size = header.payload(payload);
                self.read_atoms(c, t, &header.name, size, handler)?;
            }
            "meta" => {
                let peek = t.peek(8)?;
                let pad = if &peek[4..8] == b"hdlr" { 0.0 } else { 4.0 };
                t.ignore(pad as i64);
                let size = header.payload(payload) - pad;
                self.read_atoms(c, t, &header.name, size, handler)?;
            }
            _ => match handler {
                Handler::Main => self.handle_atom(c, t, parent, &header, payload)?,
                Handler::Item(key) => self.handle_item_child(c, t, key, &header, payload)?,
            },
        }
        Ok(header)
    }

    fn read_atoms(
        &mut self,
        c: &mut Collector,
        t: &mut Tokenizer,
        parent: &str,
        mut size: f64,
        handler: &mut Handler,
    ) -> PResult<()> {
        while size > 0.0 {
            let a = self.read_atom(c, t, Some(parent), size, handler)?;
            size -= if a.length == 0.0 { size } else { a.length };
        }
        Ok(())
    }

    fn handle_atom(
        &mut self,
        c: &mut Collector,
        t: &mut Tokenizer,
        parent: Option<&str>,
        atom: &Header,
        len: f64,
    ) -> PResult<()> {
        if matches!(parent, Some("ilst") | Some("<id>")) {
            // parseMetadataItemData
            let mut key = atom.name.clone();
            let size = atom.payload(0.0);
            return self.read_atoms(c, t, &atom.name, size, &mut Handler::Item(&mut key));
        }
        match atom.name.as_str() {
            "mvhd" => {
                if len < 100.0 {
                    return fail(format!(
                        "Atom mvhd expected to be 100, but specifies {} bytes long.",
                        util::js_number_string(len)
                    ));
                }
                read_len(t, len)?;
            }
            "mdhd" => {
                if len < 24.0 {
                    return fail(format!(
                        "Atom mdhd expected to be 24, but specifies {} bytes long.",
                        util::js_number_string(len)
                    ));
                }
                let b = read_len(t, len)?;
                let Some(td) = self.tracks.last_mut() else { return no_track("creationTime") };
                td.time_scale = Some(util::be_u32(&b, 12)? as f64);
                td.duration = Some(util::be_u32(&b, 16)? as f64);
            }
            "chap" => {
                let mut l = len;
                while l >= 4.0 {
                    t.u32be()?;
                    l -= 4.0;
                }
                if self.tracks.is_empty() {
                    return no_track("chapterList");
                }
            }
            "tkhd" => {
                let b = read_len(t, len)?;
                for off in [0usize, 1, 4, 8, 12, 20, 24, 26, 28] {
                    // version, flags, times, trackId, duration, layer, group, volume
                    let w = match off {
                        0 => 1,
                        1 => 3,
                        24 | 26 | 28 => 2,
                        _ => 4,
                    };
                    if b.len() < off + w {
                        return super::tokenizer::oob();
                    }
                }
                self.tracks.push(Track::default());
            }
            "mdat" => {
                self.audio_length = len;
                t.ignore(len as i64);
            }
            "ftyp" => {
                let mut l = len;
                while l > 0.0 {
                    t.read(4)?;
                    l -= 4.0;
                }
            }
            "stsd" => {
                let b = read_len(t, len)?;
                let table = parse_stsd(&b)?;
                let Some(td) = self.tracks.last_mut() else { return no_track("soundSampleDescription") };
                td.ssd = Some(table);
            }
            "stsc" => {
                let b = read_len(t, len)?;
                simple_table(&b, 12)?;
                if self.tracks.is_empty() {
                    return no_track("sampleToChunkTable");
                }
            }
            "stts" => {
                let b = read_len(t, len)?;
                let entries = simple_table(&b, 8)?;
                let Some(td) = self.tracks.last_mut() else { return no_track("timeToSampleTable") };
                td.stts = Some(
                    entries
                        .iter()
                        .map(|&o| Ok((util::be_i32(&b, o)?, util::be_i32(&b, o + 4)?)))
                        .collect::<PResult<Vec<_>>>()?,
                );
            }
            "stsz" => {
                let b = read_len(t, len)?;
                let n = util::be_i32(&b, 8)?;
                util::be_u32(&b, 0)?;
                util::be_i32(&b, 4)?;
                token_table(b.len() as f64 - 12.0, n, 4)?;
                if self.tracks.is_empty() {
                    return no_track("sampleSize");
                }
            }
            "stco" => {
                let b = read_len(t, len)?;
                simple_table(&b, 4)?;
                if self.tracks.is_empty() {
                    return no_track("chunkOffsetTable");
                }
            }
            "date" => {
                read_len(t, len)?;
            }
            _ => t.ignore(len as i64),
        }
        Ok(())
    }

    /// The dataHandler of parseMetadataItemData.
    fn handle_item_child(
        &mut self,
        c: &mut Collector,
        t: &mut Tokenizer,
        key: &mut String,
        child: &Header,
        remaining: f64,
    ) -> PResult<()> {
        let payload = child.payload(remaining);
        match child.name.as_str() {
            "data" => parse_value_atom(c, t, key, child),
            "name" | "mean" | "rate" => {
                let b = read_len(t, payload)?;
                let name = String::from_utf8_lossy(util::js_slice(&b, 4, b.len())).into_owned();
                key.push(':');
                key.push_str(&name);
                Ok(())
            }
            _ => {
                read_len(t, payload)?;
                Ok(())
            }
        }
    }

    fn finish(&mut self, c: &mut Collector) -> PResult<()> {
        let mut formats: Vec<String> = Vec::new();
        for track in &self.tracks {
            let Some(ssds) = &track.ssd else {
                return fail("Cannot read properties of undefined (reading 'forEach')");
            };
            let names: Vec<&str> = ssds.iter().filter_map(|s| encoder(&s.data_format)).collect();
            if !names.is_empty() {
                formats.push(names.join("/"));
            }
        }
        if !formats.is_empty() {
            let mut distinct: Vec<String> = Vec::new();
            for f in formats {
                if !distinct.contains(&f) {
                    distinct.push(f);
                }
            }
            c.set_format_codec(distinct.join("+"));
        }
        let audio = self.tracks.iter().find(|tr| {
            tr.ssd.as_ref().and_then(|s| s.first()).and_then(|s| s.desc.as_ref()).is_some_and(|d| d.channels > 0)
        });
        let Some(track) = audio else { return Ok(()) };
        if let (Some(ts), Some(d)) = (track.time_scale, track.duration) {
            if ts > 0.0 {
                c.format.duration = Some(d / ts);
            }
        }
        let ssd = &track.ssd.as_ref().map(|s| &s[0]);
        if let Some(desc) = ssd.and_then(|s| s.desc.as_ref()) {
            c.format.sample_rate = Some(desc.sample_rate);
            if track.time_scale == Some(0.0) {
                let Some(stts) = &track.stts else {
                    return fail("Cannot read properties of undefined (reading 'length')");
                };
                if !stts.is_empty() {
                    let total: f64 = stts.iter().map(|&(n, d)| n as f64 * d as f64).sum();
                    c.format.duration = Some(total / desc.sample_rate);
                }
            }
        }
        if self.audio_length != 0.0 && !self.audio_length.is_nan() {
            if let Some(d) = c.format.duration.filter(|d| *d != 0.0 && !d.is_nan()) {
                c.format.bitrate = Some(8.0 * self.audio_length / d);
            }
        }
        Ok(())
    }
}

/// readTokenTable's length check.
fn token_table(remaining: f64, n: i32, size: usize) -> PResult<()> {
    if remaining == 0.0 {
        return Ok(());
    }
    if remaining != n as f64 * size as f64 {
        return fail("mismatch number-of-entries with remaining atom-length");
    }
    Ok(())
}

/// SimpleTableAtom: returns the byte offsets of its entries.
fn simple_table(b: &[u8], entry: usize) -> PResult<Vec<usize>> {
    let n = util::be_i32(b, 4)?;
    util::be_u32(b, 0)?;
    let remaining = b.len() as f64 - 8.0;
    token_table(remaining, n, entry)?;
    if remaining == 0.0 {
        return Ok(vec![]);
    }
    Ok((0..n.max(0) as usize).map(|i| 8 + i * entry).collect())
}

/// StsdAtom + parseSoundSampleDescription. A description is a view into the
/// stsd buffer, and the DataView over it runs to the end of that buffer.
fn parse_stsd(b: &[u8]) -> PResult<Vec<Ssd>> {
    util::be_u32(b, 0)?;
    let count = util::be_u32(b, 4)?;
    let mut off = 8usize;
    let mut table = Vec::new();
    for _ in 0..count {
        let size = util::be_u32(b, off)? as usize;
        off += 4;
        let fourcc_bytes = util::js_slice(b, off, off + 4);
        let data_format = util::fourcc(fourcc_bytes)?;
        util::be_u16(b, off + 10)?;
        let desc_start = (off + 12).min(b.len());
        let version = util::be_i16(b, desc_start)?;
        util::be_i16(b, desc_start + 2)?;
        util::be_i32(b, desc_start + 4)?;
        let desc = if version == 0 || version == 1 {
            let d = desc_start + 8;
            let channels = util::be_i16(b, d)?;
            for o in [2usize, 4, 6] {
                util::be_i16(b, d + o)?;
            }
            let sample_rate = util::be_u16(b, d + 8)? as f64 + util::be_u16(b, d + 10)? as f64 / 10000.0;
            Some(Desc { channels, sample_rate })
        } else {
            None
        };
        table.push(Ssd { data_format, desc });
        off = off.saturating_add(size);
    }
    Ok(table)
}

fn parse_value_atom(c: &mut Collector, t: &mut Tokenizer, key: &str, atom: &Header) -> PResult<()> {
    let len = atom.length - 8.0;
    let b = read_len(t, len)?;
    let set = match b.first() {
        Some(v) => *v,
        None => return super::tokenizer::oob(),
    };
    let kind = util::be_u24(&b, 1)?;
    util::be_u24(&b, 4)?;
    let value = util::js_slice(&b, 8, b.len());
    if set != 0 {
        return fail(format!("Unsupported type-set != 0: {set}"));
    }
    let tag = |c: &mut Collector, v: TagVal| c.add_tag(TagType::ITunes, key, v);
    match kind {
        0 => match key {
            "gnre" => {
                let n = value.get(1).copied().unwrap_or(0) as usize;
                let g = n.checked_sub(1).and_then(|i| util::GENRES.get(i));
                tag(c, TagVal::V(g.map(|s| Val::s(*s)).unwrap_or(Val::Undef)));
            }
            "trkn" | "disk" | "rate" => tag(c, TagVal::V(Val::Other)),
            _ => {}
        },
        1 | 18 => tag(c, TagVal::V(Val::Str(String::from_utf8_lossy(value).into_owned()))),
        13 => tag(c, TagVal::Pic(Picture { format: Some("image/jpeg".into()), data: value.to_vec() })),
        14 => tag(c, TagVal::Pic(Picture { format: Some("image/png".into()), data: value.to_vec() })),
        21 | 22 => {
            let n = match value.len() {
                1 => {
                    if kind == 21 {
                        value[0] as i8 as f64
                    } else {
                        value[0] as f64
                    }
                }
                2 | 3 | 4 | 8 => be_int(value, kind == 21),
                l => {
                    let name = format!(
                        "{}{}{}",
                        if kind == 21 { "INT" } else { "UINT" },
                        l * 8,
                        if l > 1 { "_BE" } else { "" }
                    );
                    return fail(format!("Token for integer type not found: \"{name}\""));
                }
            };
            tag(c, TagVal::V(Val::Num(n)));
        }
        65 => tag(c, TagVal::V(Val::Num(util::node_u8(value, 0)? as i8 as f64))),
        66 => tag(c, TagVal::V(Val::Num(util::node_i16be(value, 0)? as f64))),
        67 => tag(c, TagVal::V(Val::Num(util::node_i32be(value, 0)? as f64))),
        _ => {}
    }
    Ok(())
}

fn be_int(b: &[u8], signed: bool) -> f64 {
    let mut v: u64 = 0;
    for &x in b {
        v = (v << 8) | x as u64;
    }
    if !signed {
        return v as f64;
    }
    let bits = b.len() * 8;
    if bits == 64 {
        v as i64 as f64
    } else {
        let shift = 64 - bits;
        ((v << shift) as i64 >> shift) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn be_ints() {
        assert_eq!(be_int(&[0xff, 0xfe], true), -2.0);
        assert_eq!(be_int(&[0xff, 0xfe], false), 65534.0);
        assert_eq!(be_int(&[0x80, 0, 0], true), -8388608.0);
    }

    #[test]
    fn table_length_check() {
        assert!(token_table(0.0, 5, 8).is_ok());
        assert!(token_table(16.0, 2, 8).is_ok());
        assert!(token_table(15.0, 2, 8).is_err());
    }
}
