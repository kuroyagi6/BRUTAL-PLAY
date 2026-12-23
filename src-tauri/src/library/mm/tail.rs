//! Tags appended at the end of a file: core.js scanAppendingHeaders (APEv2
//! footer location, skipping ID3v1 and Lyrics3v2), APEv2 item parsing and the
//! ID3v1 reader that MPEG and FLAC run after their own parse.

use super::collector::{Collector, Picture, TagType, TagVal, Val};
use super::tokenizer::{fail, PResult, Tokenizer};
use super::util::{self, Enc};

#[derive(Clone, Copy, Debug)]
pub struct ApeFooter {
    pub size: u32,
    pub fields: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct ApeHeader {
    pub footer: ApeFooter,
    pub offset: i64,
}

fn random_read(t: &mut Tokenizer, len: usize, position: i64) -> PResult<Vec<u8>> {
    if position < -1 {
        return fail(format!(
            "The value of \"position\" is out of range. It must be >= -1 && <= 9007199254740991. Received {position}"
        ));
    }
    // position -1 means "current file position", which is 0 on a fresh handle.
    let at = position.max(0) as u64;
    let save = t.pos;
    t.pos = at;
    let got = t.peek_less(len);
    t.pos = save;
    let mut buf = got?;
    buf.resize(len, 0);
    Ok(buf)
}

/// core.js scanAppendingHeaders → options.apeHeader.
pub fn scan_appending_headers(t: &mut Tokenizer) -> PResult<Option<ApeHeader>> {
    let size = t.size as i64;
    let mut ape_offset = size;
    if size >= 128 {
        let tag = random_read(t, 3, size - 128)?;
        if &tag == b"TAG" {
            ape_offset -= 128;
            if size >= 143 {
                let buf = random_read(t, 15, size - 143)?;
                if &buf[6..] == b"LYRICS200" {
                    let digits: String = buf[..6].iter().map(|&b| b as char).collect();
                    match js_parse_int(&digits) {
                        Some(n) => ape_offset -= n + 15,
                        // parseInt gave NaN, and fs.read rejects a NaN position.
                        None => {
                            return fail(
                                "The value of \"position\" is out of range. It must be an integer. Received NaN",
                            )
                        }
                    }
                }
            }
        }
    }
    let buf = random_read(t, 32, ape_offset - 32)?;
    if &buf[..8] == b"APETAGEX" {
        let footer = ApeFooter { size: util::le_u32(&buf, 12)?, fields: util::le_u32(&buf, 16)? };
        return Ok(Some(ApeHeader { footer, offset: ape_offset - footer.size as i64 }));
    }
    Ok(None)
}

/// parseInt(str, 10) for the 6-digit Lyrics3 size field.
fn js_parse_int(s: &str) -> Option<i64> {
    let t = util::js_trim(s);
    let (neg, rest) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let n: i64 = digits.parse().ok()?;
    Some(if neg { -n } else { n })
}

/// APEv2Parser.parseTags at the tokenizer's position.
pub fn parse_ape_tags(c: &mut Collector, t: &mut Tokenizer, footer: ApeFooter) -> PResult<()> {
    let mut key_buffer = vec![0u8; 256];
    let mut remaining: i64 = footer.size as i64 - 32;
    for _ in 0..footer.fields {
        if remaining < 8 {
            break;
        }
        let ih = t.read(8)?;
        let size = util::le_u32(&ih, 0)? as i64;
        let flags = util::le_u32(&ih, 4)?;
        remaining -= 8 + size;
        let want = remaining.min(256);
        let want = if want == 0 { 256 } else { want };
        if want < 0 {
            return fail(format!(
                "The value of \"length\" is out of range. It must be >= 0. Received {want}"
            ));
        }
        let peeked = t.peek(want as usize)?;
        key_buffer[..peeked.len()].copy_from_slice(&peeked);
        let zero = util::find_zero(&key_buffer, 0, key_buffer.len(), Enc::Latin1);
        let key_bytes = t.read(zero)?;
        let key: String = key_bytes.iter().map(|&b| (b & 0x7f) as char).collect();
        t.ignore(1);
        remaining -= key.len() as i64 + 1;
        match (flags & 6) >> 1 {
            0 => {
                let v = t.read(size as usize)?;
                let value = String::from_utf8_lossy(&v).into_owned();
                for part in value.split('\0') {
                    c.add_tag(TagType::Ape, &key, TagVal::V(Val::s(part)));
                }
            }
            1 => {
                let pic = t.read(size as usize)?;
                let zero = util::find_zero(&pic, 0, pic.len(), Enc::Latin1);
                let data = util::js_slice(&pic, zero + 1, pic.len()).to_vec();
                c.add_tag(TagType::Ape, &key, TagVal::Pic(Picture { format: None, data }));
            }
            _ => t.ignore(size),
        }
    }
    Ok(())
}

fn id3v1_str(b: &[u8]) -> Option<String> {
    let s: String = b.iter().map(|&c| c as char).collect();
    let s = util::js_trim(util::trim_right_null(&s));
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

/// ID3v1Parser.parse (which also parses the APE tag when one was found).
pub fn parse_id3v1(c: &mut Collector, t: &mut Tokenizer, ape: Option<ApeHeader>) -> PResult<()> {
    if t.size == 0 {
        return Ok(());
    }
    if let Some(ape) = ape {
        t.ignore(ape.offset - t.pos as i64);
        parse_ape_tags(c, t, ape.footer)?;
    }
    let offset = t.size as i64 - 128;
    if (t.pos as i64) > offset {
        return Ok(());
    }
    let b = t.read_at(128, offset as u64)?;
    if &b[..3] != b"TAG" {
        return Ok(());
    }
    for (id, range) in [("title", 3..33), ("artist", 33..63), ("album", 63..93)] {
        if let Some(v) = id3v1_str(&b[range]) {
            c.add_tag(TagType::Id3v1, id, TagVal::V(Val::Str(v)));
        }
    }
    // comment/track/year don't reach our fields but still mark ID3v1 present.
    let comment = id3v1_str(&b[97..125]);
    let year = id3v1_str(&b[93..97]);
    if comment.is_some() || year.is_some() || b[126] != 0 {
        c.add_tag(TagType::Id3v1, "comment", TagVal::V(Val::Other));
    }
    if let Some(g) = util::GENRES.get(b[127] as usize) {
        c.add_tag(TagType::Id3v1, "genre", TagVal::V(Val::s(*g)));
    }
    Ok(())
}
