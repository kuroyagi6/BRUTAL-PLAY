//! A Rust port of the part of music-metadata 7.14 (`mm.parseFile` with
//! default options) that electron/scanMetadata.cjs `extract()` reads.
//!
//! Why a port instead of lofty: the renderer stores whatever extract()
//! returned, and the old values came from music-metadata's own rules (which
//! tag wins, how multi-artist tags are joined, Xing vs. size-estimated
//! duration, nominal vs. average bitrate, the codec strings...). lofty gets
//! many of those differently, and can't read WMA at all, so imported tracks
//! would silently change. lofty is kept only as a fallback for formats this
//! port doesn't cover (AIFF, APE, WavPack, Musepack, ...).

mod asf;
mod collector;
mod fallback;
mod flac;
mod id3v2;
mod mp4;
mod mpeg;
mod ogg;
mod riff;
mod tail;
mod tokenizer;
mod util;
mod vorbis;

use std::fs::File;
use std::path::Path;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use collector::{Collector, Val};
use tokenizer::{PErr, Tokenizer};

/// Cover art pulled out of the result so its bytes can travel as binary.
pub struct Cover {
    pub format: String,
    pub hash: String,
    pub data: Vec<u8>,
}

/// One scanned file: extract()'s object minus `cover`, plus the cover.
pub struct Extracted {
    pub meta: Map<String, Value>,
    pub cover: Option<Cover>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Parser {
    Mpeg,
    Mp4,
    Asf,
    Flac,
    Ogg,
    Riff,
    /// Formats music-metadata reads that this port doesn't: lofty.
    Other,
}

/// ParserFactory.getParserIdForExtension.
fn parser_for_ext(ext: &str) -> Option<Parser> {
    Some(match ext {
        ".mp2" | ".mp3" | ".m2a" | ".aac" => Parser::Mpeg,
        ".mp4" | ".m4a" | ".m4b" | ".m4pa" | ".m4v" | ".m4r" | ".3gp" => Parser::Mp4,
        ".wma" | ".wmv" | ".asf" => Parser::Asf,
        ".flac" => Parser::Flac,
        ".ogg" | ".ogv" | ".oga" | ".ogm" | ".ogx" | ".opus" | ".spx" => Parser::Ogg,
        ".wav" | ".bwf" => Parser::Riff,
        ".ape" | ".aif" | ".aiff" | ".aifc" | ".wv" | ".wvp" | ".mpc" | ".dsf" | ".dff" | ".mka" | ".mkv"
        | ".mk3d" | ".mks" | ".webm" => Parser::Other,
        _ => return None,
    })
}

/// The content guess music-metadata falls back to (file-type on the first
/// bytes), reduced to the containers that map to a parser.
fn sniff(b: &[u8]) -> Option<Parser> {
    let at = |o: usize, sig: &[u8]| b.len() >= o + sig.len() && &b[o..o + sig.len()] == sig;
    if at(0, b"ID3") || (b.len() >= 2 && b[0] == 0xff && b[1] & 0xe0 == 0xe0) {
        return Some(Parser::Mpeg);
    }
    if at(0, b"fLaC") {
        return Some(Parser::Flac);
    }
    if at(0, b"OggS") {
        return Some(Parser::Ogg);
    }
    if at(0, b"RIFF") && at(8, b"WAVE") {
        return Some(Parser::Riff);
    }
    if at(4, b"ftyp") {
        return Some(Parser::Mp4);
    }
    if at(0, &[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11]) {
        return Some(Parser::Asf);
    }
    if (at(0, b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC")))
        || at(0, b"MAC ")
        || at(0, b"wvpk")
        || at(0, b"MPCK")
        || at(0, b"MP+")
    {
        return Some(Parser::Other);
    }
    None
}

/// Node's error text for a failed open, as `String(error.message)` showed it.
fn io_message(e: &std::io::Error, shown: &str, syscall: &str) -> String {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => format!("ENOENT: no such file or directory, {syscall} '{shown}'"),
        PermissionDenied => format!("EPERM: operation not permitted, {syscall} '{shown}'"),
        _ => format!("{e}, {syscall} '{shown}'"),
    }
}

/// mm.parseFile(path) then extract(). `shown` is the path as the renderer
/// sent it (used in error text, like Node's).
pub fn scan_file(open: &Path, shown: &str) -> Result<Collector, String> {
    let md = std::fs::metadata(open).map_err(|e| io_message(&e, shown, "stat"))?;
    if md.is_dir() {
        return Err(format!("EISDIR: illegal operation on a directory, open '{shown}'"));
    }
    let f = File::open(open).map_err(|e| io_message(&e, shown, "open"))?;
    let mut t = Tokenizer::from_file(f, md.len());
    let ape = tail::scan_appending_headers(&mut t).map_err(|e| e.message())?;
    t.pos = 0;
    // ParserFactory.getExtension: everything after the last '.' of the whole
    // path (not path.extname), lower-cased.
    let full = open.to_string_lossy();
    let ext = full.rfind('.').map(|i| full[i..].to_lowercase()).unwrap_or_default();
    let parser = match parser_for_ext(&ext) {
        Some(p) => p,
        None => {
            let head = t.peek_less(4100).map_err(|e| e.message())?;
            match sniff(&head) {
                Some(p) => p,
                None => return Err("Failed to determine audio format".into()),
            }
        }
    };
    let mut c = Collector::default();
    let r = match parser {
        Parser::Mpeg => mpeg::parse(&mut c, &mut t, ape),
        Parser::Flac => flac::parse(&mut c, &mut t, ape),
        Parser::Mp4 => mp4::parse(&mut c, &mut t),
        Parser::Asf => asf::parse(&mut c, &mut t),
        Parser::Ogg => ogg::parse(&mut c, &mut t),
        Parser::Riff => riff::parse(&mut c, &mut t),
        Parser::Other => return fallback::read(open),
    };
    r.map(|()| c).map_err(|e: PErr| e.message())
}

fn num(v: Option<f64>) -> Option<Value> {
    let n = v?;
    if !n.is_finite() {
        // NaN/Infinity can't be JSON; the renderer treats both as "unknown".
        return None;
    }
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        return Some(Value::from(n as i64));
    }
    serde_json::Number::from_f64(n).map(Value::Number)
}

fn val_json(v: &Val) -> Option<Value> {
    match v {
        Val::Str(s) => Some(Value::String(s.clone())),
        Val::Num(n) => num(Some(*n)),
        Val::Bool(b) => Some(Value::Bool(*b)),
        Val::Undef => None,
        Val::Other => Some(Value::Object(Map::new())),
    }
}

/// scanMetadata.cjs `extract(nativePath, metadata)`.
pub fn extract(path: &str, c: Collector) -> Extracted {
    let mut m = Map::new();
    m.insert("path".into(), Value::String(path.to_string()));
    for (k, v) in [("title", &c.title), ("artist", &c.artist), ("album", &c.album)] {
        if let Some(v) = v.as_ref().filter(|v| v.truthy()) {
            if let Some(j) = val_json(v) {
                m.insert(k.into(), j);
            }
        }
    }
    if let Some(g) = c.genre_joined() {
        m.insert("genre".into(), Value::String(g));
    }
    if let Some(v) = num(c.format.bitrate) {
        m.insert("bitrate".into(), v);
    }
    if let Some(v) = num(c.format.sample_rate) {
        m.insert("sampleRate".into(), v);
    }
    if let Some(codec) = &c.format.codec {
        m.insert("codec".into(), Value::String(codec.clone()));
    }
    if let Some(v) = num(c.format.duration) {
        m.insert("duration".into(), v);
    }
    let cover = c.picture.as_ref().and_then(|p| p.first()).map(|p| Cover {
        format: p.format.clone().unwrap_or_default(),
        hash: hex(&Sha256::digest(&p.data)),
        data: p.data.clone(),
    });
    if let Some(l) = c.lyrics.as_ref().and_then(|l| l.first()).and_then(val_json) {
        m.insert("lyrics".into(), l);
    }
    Extracted { meta: m, cover }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_table() {
        assert_eq!(parser_for_ext(".m4a"), Some(Parser::Mp4));
        assert_eq!(parser_for_ext(".opus"), Some(Parser::Ogg));
        assert_eq!(parser_for_ext(".aiff"), Some(Parser::Other));
        assert_eq!(parser_for_ext(".txt"), None);
    }

    #[test]
    fn sniffing() {
        assert_eq!(sniff(b"ID3\x04"), Some(Parser::Mpeg));
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), Some(Parser::Riff));
        assert_eq!(sniff(b"hello"), None);
    }

    #[test]
    fn numbers_become_json_like_node() {
        assert_eq!(num(Some(32000.0)), Some(Value::from(32000)));
        assert_eq!(num(Some(0.3)).unwrap().as_f64(), Some(0.3));
        assert_eq!(num(Some(f64::NAN)), None);
    }
}
