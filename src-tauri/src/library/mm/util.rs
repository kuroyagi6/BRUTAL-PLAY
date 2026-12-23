//! Helpers that reproduce Node/music-metadata byte and string semantics exactly
//! (Buffer decoders, findZero, JS trim, the ID3v1 genre table, ...).

use super::tokenizer::{oob, PResult};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Enc {
    Latin1,
    Utf16le,
    Utf8,
    /// Node's 'ascii' decoder clears the high bit of every byte.
    Ascii,
}

fn to_string(b: &[u8], enc: Enc) -> String {
    match enc {
        Enc::Latin1 => b.iter().map(|&c| c as char).collect(),
        Enc::Ascii => b.iter().map(|&c| (c & 0x7f) as char).collect(),
        Enc::Utf8 => String::from_utf8_lossy(b).into_owned(),
        Enc::Utf16le => {
            let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
            String::from_utf16_lossy(&units)
        }
    }
}

/// music-metadata `util.decodeString`: a leading FF FE is dropped whatever the
/// encoding; a big-endian BOM is honoured only for utf16.
pub fn decode_string(b: &[u8], enc: Enc) -> Result<String, String> {
    if b.len() >= 2 && b[0] == 0xff && b[1] == 0xfe {
        return decode_string(&b[2..], enc);
    }
    if enc == Enc::Utf16le && b.len() >= 2 && b[0] == 0xfe && b[1] == 0xff {
        if b.len() % 2 != 0 {
            return Err("Expected even number of octets for 16-bit unicode string".into());
        }
        let swapped: Vec<u8> = b.chunks_exact(2).flat_map(|c| [c[1], c[0]]).collect();
        return decode_string(&swapped, enc);
    }
    Ok(to_string(b, enc))
}

/// Buffer#toString(enc, start, end): out-of-range bounds are clamped.
pub fn buf_to_string(b: &[u8], enc: Enc, start: usize, end: usize) -> String {
    to_string(js_slice(b, start, end), enc)
}

/// Uint8Array#slice for non-negative bounds (clamped, empty when inverted).
pub fn js_slice(b: &[u8], start: usize, end: usize) -> &[u8] {
    let s = start.min(b.len());
    let e = end.min(b.len());
    if s >= e {
        &[]
    } else {
        &b[s..e]
    }
}

/// music-metadata `util.findZero`, including its out-of-range quirks.
pub fn find_zero(b: &[u8], start: usize, end: usize, enc: Enc) -> usize {
    let at = |i: usize| b.get(i).copied();
    let mut i = start;
    if enc == Enc::Utf16le {
        while at(i) != Some(0) || at(i + 1) != Some(0) {
            if i >= end {
                return end;
            }
            i += 2;
        }
        i
    } else {
        while at(i) != Some(0) {
            if i >= end {
                return end;
            }
            i += 1;
        }
        i
    }
}

/// String.prototype.trim (JS whitespace, which differs from Rust's).
pub fn js_trim(s: &str) -> &str {
    let ws = |c: char| {
        matches!(
            c,
            '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
                ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
        )
    };
    s.trim_matches(ws)
}

/// .replace(/\x00+$/, '')
pub fn trim_trailing_nuls(s: &str) -> &str {
    s.trim_end_matches('\0')
}

/// util.stripNulls: leading and trailing NULs.
pub fn strip_nulls(s: &str) -> &str {
    s.trim_matches('\0')
}

/// util.trimRightNull: cut at the first NUL.
pub fn trim_right_null(s: &str) -> &str {
    match s.find('\0') {
        Some(i) => &s[..i],
        None => s,
    }
}

pub fn be_u16(b: &[u8], off: usize) -> PResult<u16> {
    match b.get(off..off + 2) {
        Some(x) => Ok(u16::from_be_bytes([x[0], x[1]])),
        None => oob(),
    }
}
pub fn le_u16(b: &[u8], off: usize) -> PResult<u16> {
    match b.get(off..off + 2) {
        Some(x) => Ok(u16::from_le_bytes([x[0], x[1]])),
        None => oob(),
    }
}
pub fn be_i16(b: &[u8], off: usize) -> PResult<i16> {
    be_u16(b, off).map(|v| v as i16)
}
pub fn be_u24(b: &[u8], off: usize) -> PResult<u32> {
    match b.get(off..off + 3) {
        Some(x) => Ok(((x[0] as u32) << 16) | ((x[1] as u32) << 8) | x[2] as u32),
        None => oob(),
    }
}
pub fn be_u32(b: &[u8], off: usize) -> PResult<u32> {
    match b.get(off..off + 4) {
        Some(x) => Ok(u32::from_be_bytes([x[0], x[1], x[2], x[3]])),
        None => oob(),
    }
}
pub fn le_u32(b: &[u8], off: usize) -> PResult<u32> {
    match b.get(off..off + 4) {
        Some(x) => Ok(u32::from_le_bytes([x[0], x[1], x[2], x[3]])),
        None => oob(),
    }
}
pub fn be_i32(b: &[u8], off: usize) -> PResult<i32> {
    be_u32(b, off).map(|v| v as i32)
}
pub fn le_u64(b: &[u8], off: usize) -> PResult<u64> {
    match b.get(off..off + 8) {
        Some(x) => Ok(u64::from_le_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]])),
        None => oob(),
    }
}
pub fn be_u64(b: &[u8], off: usize) -> PResult<u64> {
    match b.get(off..off + 8) {
        Some(x) => Ok(u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]])),
        None => oob(),
    }
}

/// The error Node's Buffer#readXxx throws for a read of `size` bytes at
/// `offset` that doesn't fit in a buffer of `len` bytes.
pub fn node_bounds<T>(len: usize, offset: usize, size: usize) -> PResult<T> {
    if len < size {
        super::tokenizer::fail("Attempt to access memory outside buffer bounds")
    } else {
        super::tokenizer::fail(format!(
            "The value of \"offset\" is out of range. It must be >= 0 and <= {}. Received {offset}",
            len - size
        ))
    }
}

/// Buffer#readUInt8 / readUInt16LE / readInt32LE ... with Node's bounds errors.
pub fn node_u8(b: &[u8], off: usize) -> PResult<u8> {
    match b.get(off) {
        Some(v) => Ok(*v),
        None => node_bounds(b.len(), off, 1),
    }
}
pub fn node_u16le(b: &[u8], off: usize) -> PResult<u16> {
    le_u16(b, off).or_else(|_| node_bounds(b.len(), off, 2))
}
pub fn node_u16be(b: &[u8], off: usize) -> PResult<u16> {
    be_u16(b, off).or_else(|_| node_bounds(b.len(), off, 2))
}
pub fn node_i16le(b: &[u8], off: usize) -> PResult<i16> {
    node_u16le(b, off).map(|v| v as i16)
}
pub fn node_i16be(b: &[u8], off: usize) -> PResult<i16> {
    node_u16be(b, off).map(|v| v as i16)
}
pub fn node_u32le(b: &[u8], off: usize) -> PResult<u32> {
    le_u32(b, off).or_else(|_| node_bounds(b.len(), off, 4))
}
pub fn node_i32le(b: &[u8], off: usize) -> PResult<i32> {
    node_u32le(b, off).map(|v| v as i32)
}
pub fn node_i32be(b: &[u8], off: usize) -> PResult<i32> {
    be_u32(b, off).map(|v| v as i32).or_else(|_| node_bounds(b.len(), off, 4))
}

/// common/FourCC.js validation: /^[\x21-\x7e©][\x20-\x7e\x00()]{3}/ on a
/// latin1 decode. Returns the id or the exact error the JS threw.
pub fn fourcc(b: &[u8]) -> PResult<String> {
    let s: String = b.iter().take(4).map(|&c| c as char).collect();
    let ok = b.len() >= 4
        && ((0x21..=0x7e).contains(&b[0]) || b[0] == 0xa9)
        && b[1..4].iter().all(|&c| (0x20..=0x7e).contains(&c) || c == 0);
    if ok {
        Ok(s)
    } else {
        let hex: Vec<String> = s.chars().map(|c| format!("{:02x}", c as u32)).collect();
        super::tokenizer::fail(format!("FourCC contains invalid characters: {} \"{}\"", hex.join(" "), s))
    }
}

pub const GENRES: [&str; 192] = [
    "Blues", "Classic Rock", "Country", "Dance", "Disco", "Funk", "Grunge", "Hip-Hop", "Jazz", "Metal", "New Age",
    "Oldies", "Other", "Pop", "R&B", "Rap", "Reggae", "Rock", "Techno", "Industrial", "Alternative", "Ska",
    "Death Metal", "Pranks", "Soundtrack", "Euro-Techno", "Ambient", "Trip-Hop", "Vocal", "Jazz+Funk", "Fusion",
    "Trance", "Classical", "Instrumental", "Acid", "House", "Game", "Sound Clip", "Gospel", "Noise", "Alt. Rock",
    "Bass", "Soul", "Punk", "Space", "Meditative", "Instrumental Pop", "Instrumental Rock", "Ethnic", "Gothic",
    "Darkwave", "Techno-Industrial", "Electronic", "Pop-Folk", "Eurodance", "Dream", "Southern Rock", "Comedy",
    "Cult", "Gangsta Rap", "Top 40", "Christian Rap", "Pop/Funk", "Jungle", "Native American", "Cabaret",
    "New Wave", "Psychedelic", "Rave", "Showtunes", "Trailer", "Lo-Fi", "Tribal", "Acid Punk", "Acid Jazz",
    "Polka", "Retro", "Musical", "Rock & Roll", "Hard Rock", "Folk", "Folk/Rock", "National Folk", "Swing",
    "Fast-Fusion", "Bebob", "Latin", "Revival", "Celtic", "Bluegrass", "Avantgarde", "Gothic Rock",
    "Progressive Rock", "Psychedelic Rock", "Symphonic Rock", "Slow Rock", "Big Band", "Chorus", "Easy Listening",
    "Acoustic", "Humour", "Speech", "Chanson", "Opera", "Chamber Music", "Sonata", "Symphony", "Booty Bass",
    "Primus", "Porn Groove", "Satire", "Slow Jam", "Club", "Tango", "Samba", "Folklore", "Ballad", "Power Ballad",
    "Rhythmic Soul", "Freestyle", "Duet", "Punk Rock", "Drum Solo", "A Cappella", "Euro-House", "Dance Hall",
    "Goa", "Drum & Bass", "Club-House", "Hardcore", "Terror", "Indie", "BritPop", "Negerpunk", "Polsk Punk",
    "Beat", "Christian Gangsta Rap", "Heavy Metal", "Black Metal", "Crossover", "Contemporary Christian",
    "Christian Rock", "Merengue", "Salsa", "Thrash Metal", "Anime", "JPop", "Synthpop", "Abstract", "Art Rock",
    "Baroque", "Bhangra", "Big Beat", "Breakbeat", "Chillout", "Downtempo", "Dub", "EBM", "Eclectic", "Electro",
    "Electroclash", "Emo", "Experimental", "Garage", "Global", "IDM", "Illbient", "Industro-Goth", "Jam Band",
    "Krautrock", "Leftfield", "Lounge", "Math Rock", "New Romantic", "Nu-Breakz", "Post-Punk", "Post-Rock",
    "Psytrance", "Shoegaze", "Space Rock", "Trop Rock", "World Music", "Neoclassical", "Audiobook",
    "Audio Theatre", "Neue Deutsche Welle", "Podcast", "Indie Rock", "G-Funk", "Dubstep", "Garage Rock",
    "Psybient",
];

/// `Genres[word]` for a string index, as JS property lookup does: only a
/// canonical decimal integer string ("17", not "017") hits an element.
pub fn genre_by_str(word: &str) -> Option<String> {
    let n: usize = word.parse().ok()?;
    if n.to_string() != word {
        return None;
    }
    GENRES.get(n).map(|s| s.to_string())
}

/// The image part of file-type 16's `fromBuffer`, which music-metadata uses
/// only to name a picture that arrived without a MIME type.
pub fn sniff_image(b: &[u8]) -> Option<&'static str> {
    let starts = |sig: &[u8]| b.len() >= sig.len() && &b[..sig.len()] == sig;
    if starts(&[0xff, 0xd8, 0xff]) {
        return Some("image/jpeg");
    }
    if starts(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return Some("image/png");
    }
    if starts(b"GIF") {
        return Some("image/gif");
    }
    if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if starts(b"BM") {
        return Some("image/bmp");
    }
    if starts(&[0x49, 0x49, 0x2a, 0x00]) || starts(&[0x4d, 0x4d, 0x00, 0x2a]) {
        return Some("image/tiff");
    }
    if starts(b"8BPS") {
        return Some("image/vnd.adobe.photoshop");
    }
    if starts(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("image/x-icon");
    }
    if b.len() >= 12 && &b[4..8] == b"ftyp" {
        match &b[8..12] {
            b"avif" => return Some("image/avif"),
            b"mif1" => return Some("image/heif"),
            b"msf1" => return Some("image/heif-sequence"),
            b"heic" | b"heix" => return Some("image/heic"),
            b"hevc" | b"hevx" => return Some("image/heic-sequence"),
            _ => {}
        }
    }
    None
}

/// Buffer.from(str, 'base64'): lenient (skips junk, accepts URL-safe chars,
/// stops at padding).
pub fn base64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}

/// Number#toString for the values a genre list can hold.
pub fn js_number_string(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if n == n.trunc() && n.abs() < 1e21 {
        format!("{}", n as i128)
    } else {
        format!("{n}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_string_matches_node() {
        assert_eq!(decode_string(&[0xff, 0xfe, b'h', 0, b'i', 0], Enc::Utf16le).unwrap(), "hi");
        assert_eq!(decode_string(&[0xfe, 0xff, 0, b'h', 0, b'i'], Enc::Utf16le).unwrap(), "hi");
        assert!(decode_string(&[0xfe, 0xff, 0], Enc::Utf16le).is_err());
        // FF FE is stripped even for latin1, as in the JS.
        assert_eq!(decode_string(&[0xff, 0xfe, b'a'], Enc::Latin1).unwrap(), "a");
        assert_eq!(decode_string(&[0x41, 0xe9, 0xff], Enc::Ascii).unwrap(), "Ai\u{7f}");
        assert_eq!(decode_string(&[0x41, 0xe9], Enc::Latin1).unwrap(), "Aé");
        // Odd trailing byte of utf16 is dropped.
        assert_eq!(decode_string(&[b'a', 0, b'b'], Enc::Utf16le).unwrap(), "a");
    }

    #[test]
    fn find_zero_quirks() {
        assert_eq!(find_zero(b"ab\0c", 0, 4, Enc::Latin1), 2);
        assert_eq!(find_zero(b"abc", 0, 3, Enc::Latin1), 3);
        // A zero at `start` wins even past `end`.
        assert_eq!(find_zero(b"a\0", 1, 0, Enc::Latin1), 1);
        assert_eq!(find_zero(&[b'a', 0, 0, 0], 0, 4, Enc::Utf16le), 2);
    }

    #[test]
    fn js_trim_uses_js_whitespace() {
        assert_eq!(js_trim("\u{feff} a \u{a0}"), "a");
        assert_eq!(js_trim("\u{85}a"), "\u{85}a");
    }

    #[test]
    fn genre_lookup_is_property_lookup() {
        assert_eq!(genre_by_str("17").as_deref(), Some("Rock"));
        assert_eq!(genre_by_str("017"), None);
        assert_eq!(genre_by_str("255"), None);
        assert_eq!(genre_by_str(""), None);
    }

    #[test]
    fn base64_is_lenient() {
        assert_eq!(base64_decode("aGk="), b"hi");
        assert_eq!(base64_decode("aG k"), b"hi");
        assert_eq!(base64_decode("_-8"), vec![0xff, 0xef]);
    }

    #[test]
    fn fourcc_validation() {
        assert_eq!(fourcc(b"OggS").unwrap(), "OggS");
        assert!(fourcc(&[0, 1, 2, 3]).is_err());
        assert_eq!(fourcc(&[0xa9, b'n', b'a', b'm']).unwrap(), "©nam");
    }
}
