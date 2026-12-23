//! Port of music-metadata 7.14 mpeg/MpegParser.js (MP3/MP2 and ADTS AAC),
//! including its frame-sync walk, so duration and bitrate come out
//! bit-for-bit as in Electron: Xing/Info frame count when present, otherwise
//! a file-size estimate for CBR, and no duration at all for VBR without Xing
//! (music-metadata's default header-only mode).

use super::collector::Collector;
use super::tokenizer::{fail, PErr, PResult, Tokenizer};
use super::util::{self, Enc};
use super::{id3v2, tail};

const MAX_PEEK: usize = 1024;

#[derive(Clone)]
struct Header {
    version: Option<f64>,
    layer: u8,
    bitrate: f64,
    sampling_rate: Option<f64>,
    padding: bool,
    channel_mode_index: u8,
    protected: bool,
    codec: String,
    /// ADTS only.
    frame_length: u32,
    codec_profile: Option<&'static str>,
}

const BITRATES: [[u32; 6]; 14] = [
    // 11, 12, 13, 21, 22, 23
    [32, 32, 32, 32, 8, 8],
    [64, 48, 40, 48, 16, 16],
    [96, 56, 48, 56, 24, 24],
    [128, 64, 56, 64, 32, 32],
    [160, 80, 64, 80, 40, 40],
    [192, 96, 80, 96, 48, 48],
    [224, 112, 96, 112, 56, 56],
    [256, 128, 112, 128, 64, 64],
    [288, 160, 128, 144, 80, 80],
    [320, 192, 160, 160, 96, 96],
    [352, 224, 192, 176, 112, 112],
    [384, 256, 224, 192, 128, 128],
    [416, 320, 256, 224, 144, 144],
    [448, 384, 320, 256, 160, 160],
];

const AAC_PROFILES: [&str; 4] = ["AAC Main", "AAC LC", "AAC SSR", "AAC LTP"];
const AAC_RATES: [Option<f64>; 16] = [
    Some(96000.0),
    Some(88200.0),
    Some(64000.0),
    Some(48000.0),
    Some(44100.0),
    Some(32000.0),
    Some(24000.0),
    Some(22050.0),
    Some(16000.0),
    Some(12000.0),
    Some(11025.0),
    Some(8000.0),
    Some(7350.0),
    None,
    None,
    Some(-1.0),
];

fn version_str(v: Option<f64>) -> String {
    match v {
        Some(2.5) => "2.5".into(),
        Some(x) => format!("{}", x as i64),
        None => "null".into(),
    }
}

/// MpegFrameHeader constructor; Err is any exception it threw.
fn parse_header(b: &[u8; 4]) -> Result<Header, String> {
    let version_index = (b[1] >> 3) & 0x03;
    let layer = [0u8, 3, 2, 1][((b[1] >> 1) & 0x03) as usize];
    let protected = b[1] & 0x01 == 0;
    if version_index > 1 && layer == 0 {
        let version = if version_index == 2 { 4.0 } else { 2.0 };
        let profile = AAC_PROFILES[(b[2] >> 6) as usize];
        let sampling_rate = AAC_RATES[((b[2] >> 2) & 0x0f) as usize];
        let channel_index = ((b[2] & 0x01) << 2) | (b[3] >> 6);
        if channel_index == 0 {
            // `mp4ChannelConfig.join` on undefined inside a debug template.
            return Err("Cannot read properties of undefined (reading 'join')".into());
        }
        return Ok(Header {
            version: Some(version),
            layer,
            bitrate: 0.0,
            sampling_rate,
            padding: false,
            channel_mode_index: 0,
            protected,
            codec: "AAC".into(),
            frame_length: ((b[3] & 0x03) as u32) << 11,
            codec_profile: Some(profile),
        });
    }
    let version = [Some(2.5), None, Some(2.0), Some(1.0)][version_index as usize];
    let bitrate_index = b[2] >> 4;
    let sr_index = (b[2] >> 2) & 0x03;
    let padding = b[2] & 0x02 != 0;
    let channel_mode_index = b[3] >> 6;
    let codec = format!("MPEG {} Layer {}", version_str(version), layer);
    let kbps = if bitrate_index == 0 || bitrate_index == 0x0f {
        None
    } else {
        let col = match (version.map(|v| v.floor() as i64), layer) {
            (Some(1), 1) => Some(0),
            (Some(1), 2) => Some(1),
            (Some(1), 3) => Some(2),
            (Some(2), 1) => Some(3),
            (Some(2), 2) => Some(4),
            (Some(2), 3) => Some(5),
            _ => None,
        };
        col.map(|c| BITRATES[bitrate_index as usize - 1][c])
    };
    let Some(kbps) = kbps else {
        return Err("Cannot determine bit-rate".into());
    };
    let sampling_rate = if sr_index == 3 {
        None
    } else {
        let row = match version {
            Some(1.0) => [44100.0, 48000.0, 32000.0],
            Some(2.0) => [22050.0, 24000.0, 16000.0],
            _ => [11025.0, 12000.0, 8000.0],
        };
        Some(row[sr_index as usize])
    };
    if sampling_rate.is_none() {
        return Err("Cannot determine sampling-rate".into());
    }
    Ok(Header {
        version,
        layer,
        bitrate: kbps as f64 * 1000.0,
        sampling_rate,
        padding,
        channel_mode_index,
        protected,
        codec,
        frame_length: 0,
        codec_profile: None,
    })
}

impl Header {
    fn samples_per_frame(&self) -> u32 {
        let row = if self.version == Some(1.0) { [0, 384, 1152, 1152] } else { [0, 384, 1152, 576] };
        row[self.layer as usize]
    }
    fn side_info_len(&self) -> usize {
        if self.layer != 3 {
            return 2;
        }
        let v1 = self.version == Some(1.0);
        match (self.channel_mode_index == 3, v1) {
            (true, true) => 17,
            (true, false) => 9,
            (false, true) => 32,
            (false, false) => 17,
        }
    }
    fn calc_duration(&self, frames: Option<u32>) -> f64 {
        match (frames, self.sampling_rate) {
            (Some(n), Some(sr)) => n as f64 * self.samples_per_frame() as f64 / sr,
            _ => f64::NAN,
        }
    }
}

struct Mpeg {
    frame_count: i64,
    sync_frame_count: i64,
    total_data_length: f64,
    bitrates: Vec<f64>,
    frame_size: f64,
    samples_per_frame: Option<u32>,
    mpeg_offset: Option<u64>,
    offset: i64,
    header: Option<Header>,
    frame_header: [u8; 4],
    peek_buf: [u8; MAX_PEEK],
}

/// MpegParser (an AbstractID3Parser) over the whole file.
pub fn parse(c: &mut Collector, t: &mut Tokenizer, ape: Option<tail::ApeHeader>) -> PResult<()> {
    match parse_inner(c, t, ape) {
        Err(PErr::Eof) => Ok(()),
        r => r,
    }
}

/// AbstractID3Parser.parseID3v2 body shared by MPEG and FLAC.
pub fn read_leading_id3v2(c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
    loop {
        let head = t.peek(10)?;
        if &head[..3] != b"ID3" {
            return Ok(());
        }
        id3v2::parse(c, t)?;
    }
}

fn parse_inner(c: &mut Collector, t: &mut Tokenizer, ape: Option<tail::ApeHeader>) -> PResult<()> {
    read_leading_id3v2(c, t)?;
    let mut m = Mpeg {
        frame_count: 0,
        sync_frame_count: -1,
        total_data_length: 0.0,
        bitrates: Vec::new(),
        frame_size: 0.0,
        samples_per_frame: None,
        mpeg_offset: None,
        offset: 0,
        header: None,
        frame_header: [0; 4],
        peek_buf: [0; MAX_PEEK],
    };
    match m.walk(c, t) {
        Ok(()) | Err(PErr::Eof) => {}
        Err(e) => return Err(e),
    }
    tail::parse_id3v1(c, t, ape)?;
    m.finalize(c, t);
    Ok(())
}

impl Mpeg {
    fn walk(&mut self, c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
        loop {
            self.sync(t)?;
            if self.parse_common_header(c, t)? {
                return Ok(());
            }
        }
    }

    fn sync(&mut self, t: &mut Tokenizer) -> PResult<()> {
        let mut got_first_sync = false;
        loop {
            let mut bo = 0usize;
            let peeked = t.peek_less(MAX_PEEK)?;
            let len = peeked.len();
            self.peek_buf[..len].copy_from_slice(&peeked);
            if len <= 163 {
                return Err(PErr::Eof);
            }
            loop {
                let byte = self.peek_buf.get(bo).copied();
                if got_first_sync && byte.is_some_and(|b| b & 0xe0 == 0xe0) {
                    self.frame_header[0] = 0xff;
                    self.frame_header[1] = byte.unwrap_or(0);
                    t.ignore(bo as i64);
                    if self.sync_frame_count == self.frame_count {
                        self.frame_count = 0;
                        self.frame_size = 0.0;
                    }
                    self.sync_frame_count = self.frame_count;
                    return Ok(());
                }
                got_first_sync = false;
                // Buffer#indexOf scans the whole persistent buffer, stale tail included.
                match self.peek_buf.iter().skip(bo).position(|&b| b == 0xff) {
                    None => {
                        if len < MAX_PEEK {
                            return Err(PErr::Eof);
                        }
                        t.ignore(len as i64);
                        break;
                    }
                    Some(p) => {
                        bo += p + 1;
                        got_first_sync = true;
                    }
                }
            }
        }
    }

    /// Returns true when the parser should stop.
    fn parse_common_header(&mut self, c: &mut Collector, t: &mut Tokenizer) -> PResult<bool> {
        if self.frame_count == 0 {
            self.mpeg_offset = Some(t.pos.saturating_sub(1));
        }
        let rest = t.peek(3)?;
        self.frame_header[1..4].copy_from_slice(&rest);
        let header = match parse_header(&self.frame_header) {
            Ok(h) => h,
            Err(_) => {
                t.ignore(1);
                return Ok(false);
            }
        };
        t.ignore(3);
        c.set_format_codec(header.codec.clone());
        c.format.sample_rate = header.sampling_rate;
        self.frame_count += 1;
        if header.version.is_some_and(|v| v >= 2.0) && header.layer == 0 {
            self.parse_adts(c, t, header)
        } else {
            self.parse_audio_frame_header(c, t, header)
        }
    }

    fn parse_audio_frame_header(&mut self, c: &mut Collector, t: &mut Tokenizer, h: Header) -> PResult<bool> {
        c.format.bitrate = Some(h.bitrate);
        let slot_size = [0.0, 4.0, 1.0, 1.0][h.layer as usize];
        let spf = h.samples_per_frame();
        let bps = spf as f64 / 8.0;
        let sr = h.sampling_rate.unwrap_or(f64::NAN);
        let fsize = (bps * h.bitrate / sr) + if h.padding { slot_size } else { 0.0 };
        self.frame_size = fsize.floor();
        self.bitrates.push(h.bitrate);
        let protected = h.protected;
        self.header = Some(h);
        if self.frame_count == 1 {
            self.offset = 4;
            self.skip_side_information(c, t)?;
            return Ok(false);
        }
        if self.frame_count == 3 {
            let first = self.bitrates[0];
            if self.bitrates.iter().all(|&b| b == first) {
                self.samples_per_frame = Some(spf);
                c.format.codec_profile = Some("CBR".into());
                if t.size > 0 {
                    return Ok(true);
                }
            } else if c.format.duration.is_some_and(|d| d != 0.0 && !d.is_nan()) {
                return Ok(true);
            }
            // options.duration is never set by scanMetadata.
            return Ok(true);
        }
        self.offset = 4;
        if protected {
            t.read(2)?;
            self.offset += 2;
        }
        self.skip_side_information(c, t)?;
        Ok(false)
    }

    fn parse_adts(&mut self, c: &mut Collector, t: &mut Tokenizer, mut h: Header) -> PResult<bool> {
        let buf = t.read(3)?;
        h.frame_length += ((buf[0] as u32) << 3) | (buf[1] as u32 >> 5);
        self.total_data_length += h.frame_length as f64;
        self.samples_per_frame = Some(1024);
        let fps = h.sampling_rate.unwrap_or(f64::NAN) / 1024.0;
        let bytes_per_frame = if self.frame_count == 0 { 0.0 } else { self.total_data_length / self.frame_count as f64 };
        c.format.bitrate = Some(8.0 * bytes_per_frame * fps + 0.5);
        t.ignore(if h.frame_length > 7 { h.frame_length as i64 - 7 } else { 1 });
        if self.frame_count == 3 {
            c.format.codec_profile = h.codec_profile.map(String::from);
            return Ok(true);
        }
        Ok(false)
    }

    fn skip_side_information(&mut self, c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
        let len = self.header.as_ref().map(Header::side_info_len).unwrap_or(2);
        t.read(len)?;
        self.offset += len as i64;
        self.read_xtra_info_header(c, t)
    }

    fn read_xtra_info_header(&mut self, c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
        let tag = util::buf_to_string(&t.read(4)?, Enc::Ascii, 0, 4);
        self.offset += 4;
        match tag.as_str() {
            "Info" => {
                c.format.codec_profile = Some("CBR".into());
                self.read_xing_info_header(c, t)?;
                return Ok(());
            }
            "Xing" => {
                let vbr_scale = self.read_xing_info_header(c, t)?;
                let profile = match vbr_scale {
                    Some(s) => format!("V{}", ((100.0 - s as f64) / 10.0).floor() as i64),
                    None => "VNaN".into(),
                };
                c.format.codec_profile = Some(profile);
                return Ok(());
            }
            "LAME" => {
                t.read(6)?;
                if self.frame_size >= (self.offset + 6) as f64 {
                    self.offset += 6;
                    let left = self.frame_size - self.offset as f64;
                    return self.skip_frame_data(t, left);
                }
            }
            _ => {}
        }
        let left = self.frame_size - self.offset as f64;
        if left >= 0.0 {
            self.skip_frame_data(t, left)?;
        }
        Ok(())
    }

    /// readXingInfoHeader; returns the VBR scale (for the Xing profile).
    fn read_xing_info_header(&mut self, c: &mut Collector, t: &mut Tokenizer) -> PResult<Option<u32>> {
        let start = t.pos;
        let flags = t.read(4)?;
        let f = flags[3];
        let num_frames = if f & 1 != 0 { Some(t.u32be()?) } else { None };
        let stream_size = if f & 2 != 0 { Some(t.u32be()?) } else { None };
        if f & 4 != 0 {
            t.read(100)?;
        }
        let vbr_scale = if f & 8 != 0 { Some(t.u32be()?) } else { None };
        let lame = t.peek(4)?;
        if util::buf_to_string(&lame, Enc::Ascii, 0, 4) == "LAME" {
            t.ignore(4);
            let version = util::buf_to_string(&t.read(5)?, Enc::Ascii, 0, 5);
            if lame_has_extended(&version) {
                let ext = t.read(27)?;
                let music_length = util::be_u32(&ext, 20)?;
                c.format.duration = Some(music_length as f64 / 1000.0);
            }
        }
        self.offset += (t.pos - start) as i64;
        if stream_size.is_some_and(|s| s != 0) {
            let d = self.header.as_ref().map(|h| h.calc_duration(num_frames)).unwrap_or(f64::NAN);
            c.format.duration = Some(d);
            return Ok(vbr_scale);
        }
        let left = self.frame_size - self.offset as f64;
        self.skip_frame_data(t, left)?;
        Ok(vbr_scale)
    }

    fn skip_frame_data(&mut self, t: &mut Tokenizer, left: f64) -> PResult<()> {
        if left < 0.0 {
            return fail("frame-data-left cannot be negative");
        }
        t.ignore(left as i64);
        Ok(())
    }

    fn finalize(&self, c: &mut Collector, t: &Tokenizer) {
        let size = t.size as f64;
        let id3v1 = if c.has_id3v1 { 128.0 } else { 0.0 };
        let mpeg_size = size - self.mpeg_offset.map(|o| o as f64).unwrap_or(f64::NAN) - id3v1;
        let duration = c.format.duration.filter(|d| *d != 0.0 && !d.is_nan());
        if let (Some(d), true) = (duration, t.size > 0) {
            if c.format.codec_profile.as_deref().is_some_and(|p| p.starts_with('V')) {
                c.format.bitrate = Some(mpeg_size * 8.0 / d);
            }
        } else if t.size > 0 && c.format.codec_profile.as_deref() == Some("CBR") {
            let spf = self.samples_per_frame.map(|s| s as f64).unwrap_or(f64::NAN);
            let samples = (mpeg_size / self.frame_size).round() * spf;
            c.format.duration = Some(samples / c.format.sample_rate.unwrap_or(f64::NAN));
        }
    }
}

/// `version.match(/\d+.\d+/g)[0]` split on '.', major >= 3 && minor >= 90.
fn lame_has_extended(v: &str) -> bool {
    let b: Vec<char> = v.chars().collect();
    for start in 0..b.len() {
        if !b[start].is_ascii_digit() || (start > 0 && b[start - 1].is_ascii_digit()) {
            continue;
        }
        let mut i = start;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        // `.` matches any character, then one or more digits.
        if i + 1 < b.len() && b[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            let m: String = b[start..j].iter().collect();
            let parts: Vec<&str> = m.split('.').collect();
            let major: Option<i64> = parts.first().and_then(|p| p.parse().ok());
            let minor: Option<i64> = parts.get(1).and_then(|p| p.parse().ok());
            return matches!((major, minor), (Some(a), Some(b)) if a >= 3 && b >= 90);
        }
        return false;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_tables() {
        // MPEG-1 Layer III, 128 kbps, 44.1 kHz.
        let h = parse_header(&[0xff, 0xfb, 0x90, 0x00]).unwrap();
        assert_eq!(h.codec, "MPEG 1 Layer 3");
        assert_eq!(h.bitrate, 128000.0);
        assert_eq!(h.sampling_rate, Some(44100.0));
        // MPEG-2 Layer III 32 kbps 22.05 kHz (our fixtures).
        let h = parse_header(&[0xff, 0xf3, 0x40, 0xc4]).unwrap();
        assert_eq!(h.codec, "MPEG 2 Layer 3");
        assert_eq!(h.bitrate, 32000.0);
        assert!(parse_header(&[0xff, 0xfb, 0x00, 0x00]).is_err()); // free bitrate
        assert!(parse_header(&[0xff, 0xfb, 0x9c, 0x00]).is_err()); // reserved rate
    }

    #[test]
    fn lame_version_gate() {
        assert!(lame_has_extended("3.100"));
        assert!(lame_has_extended("3.99r"));
        assert!(!lame_has_extended("3.80 "));
        assert!(!lame_has_extended("Lavf5"));
    }
}
