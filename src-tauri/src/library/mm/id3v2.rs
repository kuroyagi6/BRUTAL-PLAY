//! Port of music-metadata 7.14 id3v2/ID3v2Parser.js + FrameParser.js for the
//! frames that reach our fields. Quirks kept on purpose (Electron had them):
//! only per-frame unsynchronisation, v2.4 frame flags read for v2.3 too, v2.3
//! TPE1 split on '/', encoding 2 decoded as UTF-16LE, USLT never mapped to
//! lyrics while each SYLT line is.

use super::collector::{Collector, Picture, TagType, TagVal, Val};
use super::tokenizer::{fail, PResult, Tokenizer};
use super::util::{self, Enc};

pub struct Header {
    pub major: u8,
    pub ext_header: bool,
    pub size: u32,
}

pub fn read_header(b: &[u8]) -> Option<Header> {
    if b.len() < 10 || &b[..3] != b"ID3" {
        return None;
    }
    let ss = |o: usize| ((b[o] as u32 & 0x7f) << 21) | ((b[o + 1] as u32 & 0x7f) << 14) | ((b[o + 2] as u32 & 0x7f) << 7) | (b[o + 3] as u32 & 0x7f);
    Some(Header { major: b[3], ext_header: b[5] & 0x40 != 0, size: ss(6) })
}

/// UINT32SYNCSAFE as written in ID3v2Token.js: only the low byte is masked.
fn syncsafe_js(b: &[u8]) -> u32 {
    (b[3] as u32 & 0x7f) | ((b[2] as u32) << 7) | ((b[1] as u32) << 14) | ((b[0] as u32) << 21)
}

fn text_encoding(b: u8) -> Enc {
    match b {
        0 => Enc::Latin1,
        1 | 2 => Enc::Utf16le,
        _ => Enc::Utf8,
    }
}

fn null_len(enc: Enc) -> usize {
    if enc == Enc::Utf16le {
        2
    } else {
        1
    }
}

/// ID3v2Parser.parse on a tokenizer positioned at an 'ID3' header.
pub fn parse(c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
    let hb = t.read(10)?;
    let h = match read_header(&hb) {
        Some(h) => h,
        None => return fail("expected ID3-header file-identifier 'ID3' was not found"),
    };
    let data_len: i64 = if h.ext_header {
        let ext = t.read(10)?;
        let ext_size = util::be_u32(&ext, 0)? as i64;
        let remaining = ext_size - 10;
        if remaining > 0 {
            t.ignore(remaining);
        }
        h.size as i64 - ext_size
    } else {
        h.size as i64
    };
    if data_len < 0 {
        return fail(format!(
            "The value of \"size\" is out of range. It must be >= 0 && <= 9007199254740991. Received {data_len}"
        ));
    }
    let data = t.read(data_len as usize)?;
    let tag_type = TagType::id3v2(h.major);
    for (id, values) in parse_frames(&data, h.major)? {
        // A mapper exists only for 2.2–2.4; other versions never get here
        // with frames because the frame header read throws first.
        let Some(tt) = tag_type else { continue };
        for (key, v) in values {
            // makeDescriptionTagName: an empty description adds no suffix.
            let full = match key {
                Some(desc) if !desc.is_empty() => format!("{id}:{desc}"),
                _ => id.clone(),
            };
            c.add_tag(tt, &full, v);
        }
    }
    Ok(())
}

/// One frame's contribution: (description suffix for TXXX/COMM keys, value).
type FrameValues = Vec<(Option<String>, TagVal)>;

fn parse_frames(data: &[u8], major: u8) -> PResult<Vec<(String, FrameValues)>> {
    let hlen = match major {
        2 => 6,
        3 | 4 => 10,
        _ => {
            if data.is_empty() {
                return Ok(vec![]);
            }
            return fail("header versionIndex is incorrect");
        }
    };
    let mut out = Vec::new();
    let mut off = 0usize;
    loop {
        if off == data.len() || off + hlen > data.len() {
            break;
        }
        let fh = &data[off..off + hlen];
        off += hlen;
        let (id, len, unsync, dli) = if major == 2 {
            let id: String = fh[..3].iter().map(|&b| (b & 0x7f) as char).collect();
            (id, ((fh[3] as usize) << 16) | ((fh[4] as usize) << 8) | fh[5] as usize, false, false)
        } else {
            let id: String = fh[..4].iter().map(|&b| (b & 0x7f) as char).collect();
            let len = if major == 4 { syncsafe_js(&fh[4..8]) } else { util::be_u32(fh, 4)? } as usize;
            (id, len, fh[9] & 0x02 != 0, fh[9] & 0x01 != 0)
        };
        let end = off.saturating_add(len);
        let mut frame: Vec<u8> = util::js_slice(data, off, end).to_vec();
        off = end;
        if major >= 3 {
            if unsync {
                frame = remove_unsync(&frame);
            }
            if dli {
                frame = util::js_slice(&frame, 4, frame.len()).to_vec();
            }
        }
        if let Some(values) = read_frame(&frame, &id, major)? {
            out.push((id, values));
        }
        if off > data.len() {
            break;
        }
    }
    Ok(out)
}

fn remove_unsync(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i + 1 < b.len() {
        out.push(b[i]);
        i += if b[i] == 0xff && b[i + 1] == 0 { 2 } else { 1 };
    }
    if i < b.len() {
        out.push(b[i]);
    }
    out
}

fn split_value(major: u8, text: &str) -> Vec<String> {
    let values: Vec<&str> = if major < 4 {
        let v: Vec<&str> = text.split('\0').collect();
        if v.len() > 1 {
            v
        } else {
            text.split('/').collect()
        }
    } else {
        text.split('\0').collect()
    };
    values.into_iter().map(|v| util::js_trim(util::trim_trailing_nuls(v)).to_string()).collect()
}

/// FrameParser.parseGenre; `None` is a JS `undefined` entry.
pub fn parse_genre(orig: &str) -> Vec<Option<String>> {
    let mut genres: Vec<Option<String>> = Vec::new();
    let mut code: Option<String> = None;
    let mut word = String::new();
    for ch in orig.chars() {
        if let Some(cd) = code.as_mut() {
            if ch == '(' && cd.is_empty() {
                word.push('(');
                code = None;
            } else if ch == ')' {
                if !word.is_empty() {
                    genres.push(Some(std::mem::take(&mut word)));
                }
                let g = parse_genre_code(cd);
                if let Some(g) = g {
                    genres.push(Some(g));
                }
                code = None;
            } else {
                cd.push(ch);
            }
        } else if ch == '(' {
            code = Some(String::new());
        } else {
            word.push(ch);
        }
    }
    if !word.is_empty() {
        if genres.is_empty() && word.chars().all(|c| c.is_ascii_digit()) {
            genres.push(util::genre_by_str(&word));
        } else {
            genres.push(Some(word));
        }
    }
    genres
}

fn parse_genre_code(code: &str) -> Option<String> {
    match code {
        "RX" => Some("Remix".into()),
        "CR" => Some("Cover".into()),
        c if c.chars().all(|x| x.is_ascii_digit()) => util::genre_by_str(c),
        _ => None,
    }
}

fn sv(s: String) -> (Option<String>, TagVal) {
    (None, TagVal::V(Val::Str(s)))
}

/// FrameParser.readData, limited to what can reach a common field. Returns
/// None where the JS returned undefined (the frame is dropped).
fn read_frame(b: &[u8], id: &str, major: u8) -> PResult<Option<FrameValues>> {
    if b.is_empty() {
        return Ok(None);
    }
    let enc = text_encoding(b[0]);
    let len = b.len();
    let kind = match id {
        "IPLS" | "MVIN" | "MVNM" | "PCS" | "PCST" => "T*",
        _ if id != "TXXX" && id.starts_with('T') => "T*",
        _ => id,
    };
    let out: FrameValues = match kind {
        "T*" => {
            let text = util::decode_string(&b[1..], enc).ok().map(|s| util::trim_trailing_nuls(&s).to_string());
            match id {
                "TPE1" | "TCOM" | "TEXT" | "TOLY" | "TOPE" | "TSRC" | "TCON" | "TCO" => {
                    let Some(text) = text else {
                        return fail("Cannot read properties of undefined (reading 'split')");
                    };
                    let parts = split_value(major, &text);
                    if id == "TCON" || id == "TCO" {
                        parts
                            .iter()
                            .flat_map(|p| parse_genre(p))
                            .map(|g| (None, TagVal::V(g.map(Val::Str).unwrap_or(Val::Undef))))
                            .collect()
                    } else {
                        parts.into_iter().map(sv).collect()
                    }
                }
                // Frames whose values never reach our fields (TMCL/TIPL lists,
                // TRCK, TPOS, ...) are reported as an opaque value.
                "TMCL" | "TIPL" | "IPLS" if text.is_none() => {
                    return fail("Cannot read properties of undefined (reading 'split')");
                }
                "TMCL" | "TIPL" | "IPLS" | "TRK" | "TRCK" | "TPOS" | "PCS" | "PCST" => {
                    if matches!(id, "PCS" | "PCST") && major >= 4 && text.is_none() {
                        return fail("Cannot read properties of undefined (reading 'split')");
                    }
                    vec![(None, TagVal::V(Val::Other))]
                }
                _ => match text {
                    None if major >= 4 => return fail("Cannot read properties of undefined (reading 'split')"),
                    None => vec![(None, TagVal::V(Val::Undef))],
                    Some(t) if major >= 4 => split_value(major, &t).into_iter().map(sv).collect(),
                    Some(t) => vec![sv(t)],
                },
            }
        }
        "TXXX" => {
            let fz = util::find_zero(b, 1, len, enc);
            let desc = match util::decode_string(util::js_slice(b, 1, fz), enc) {
                Ok(d) => d,
                Err(e) => return fail(e),
            };
            let data = util::js_slice(b, fz + null_len(enc), len);
            let text = match util::decode_string(data, enc) {
                Ok(s) => util::trim_trailing_nuls(&s).to_string(),
                Err(e) => return fail(e),
            };
            split_value(major, &text).into_iter().map(|t| (Some(desc.clone()), TagVal::V(Val::Str(t)))).collect()
        }
        "PIC" | "APIC" => {
            let mut off = 1usize;
            let format = if major == 2 {
                let f = util::decode_string(util::js_slice(b, off, off + 3), Enc::Latin1).unwrap_or_default();
                off += 3;
                f
            } else {
                let fz = util::find_zero(b, off, len, Enc::Latin1);
                let f = util::decode_string(util::js_slice(b, off, fz), Enc::Latin1).unwrap_or_default();
                off = fz + 1;
                f
            };
            let format = fix_picture_mime(&format);
            off += 1; // picture type
            let fz = util::find_zero(b, off, len, enc);
            off = fz + null_len(enc);
            let data = util::js_slice(b, off, len).to_vec();
            vec![(None, TagVal::Pic(Picture { format: Some(format), data }))]
        }
        "SYLT" => {
            // Text lines only (timestamps are skipped), exactly as 7.14 does.
            let mut off = 7usize;
            let mut lines = Vec::new();
            while off < len {
                let fz = util::find_zero(b, off, len, enc);
                let txt = util::js_slice(b, off, fz);
                off = fz + 5;
                match util::decode_string(txt, enc) {
                    Ok(s) => lines.push(sv(s)),
                    Err(e) => return fail(e),
                }
            }
            lines
        }
        // USLT/COMM carry objects keyed by the bare frame id, which no mapper
        // turns into a common field; COMM's description suffix doesn't either.
        "ULT" | "USLT" | "COM" | "COMM" => vec![(None, TagVal::V(Val::Other))],
        _ => vec![],
    };
    Ok(Some(out))
}

fn fix_picture_mime(f: &str) -> String {
    let l = f.to_lowercase();
    match l.as_str() {
        "jpg" => "image/jpeg".into(),
        "png" => "image/png".into(),
        _ => l,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genre_parsing_matches_frame_parser() {
        let g = |s: &str| parse_genre(s);
        assert_eq!(g("(17)"), vec![Some("Rock".to_string())]);
        assert_eq!(g("(13)(RX)Custom"), vec![Some("Pop".into()), Some("Remix".into()), Some("Custom".into())]);
        assert_eq!(g("((Paren)"), vec![Some("(Paren)".into())]);
        assert_eq!(g("255"), vec![None]);
        assert_eq!(g("8"), vec![Some("Jazz".into())]);
        assert_eq!(g("Rock"), vec![Some("Rock".into())]);
    }

    #[test]
    fn v23_splits_slash_only_without_nulls() {
        assert_eq!(split_value(3, "AC/DC"), vec!["AC", "DC"]);
        assert_eq!(split_value(3, "A\0B/C"), vec!["A", "B/C"]);
        assert_eq!(split_value(4, "AC/DC"), vec!["AC/DC"]);
        assert_eq!(split_value(4, " A \0B"), vec!["A", "B"]);
    }

    #[test]
    fn unsync_removal() {
        assert_eq!(remove_unsync(&[0xff, 0, 1, 0xff, 0]), vec![0xff, 1, 0xff]);
    }
}
