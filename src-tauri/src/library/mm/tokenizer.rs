//! A byte source with strtok3 6.3 semantics (the tokenizer music-metadata
//! reads through), so the ported parsers hit end-of-file at exactly the same
//! points the JS did:
//! - `read` advances by however many bytes it got, then fails with `Eof` if
//!   that was fewer than asked for;
//! - `peek` never advances;
//! - `ignore` never fails: it clamps at the end of the file and may go
//!   backwards for a negative length.
//!
//! File reads go through a small read-ahead window so the many 1–4 byte header
//! reads don't each cost a syscall.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug)]
pub enum PErr {
    /// strtok3's EndOfStreamError. Several parsers catch this specifically.
    Eof,
    /// Any other thrown Error; the message is what the JS would have thrown.
    Msg(String),
}

pub type PResult<T> = Result<T, PErr>;

pub fn fail<T>(msg: impl Into<String>) -> PResult<T> {
    Err(PErr::Msg(msg.into()))
}

/// The RangeError V8 throws for a DataView/Buffer read past the end.
pub fn oob<T>() -> PResult<T> {
    fail("Offset is outside the bounds of the DataView")
}

impl From<std::io::Error> for PErr {
    fn from(e: std::io::Error) -> Self {
        PErr::Msg(e.to_string())
    }
}

impl PErr {
    pub fn message(&self) -> String {
        match self {
            PErr::Eof => "End-Of-Stream".to_string(),
            PErr::Msg(m) => m.clone(),
        }
    }
}

const WINDOW: usize = 64 * 1024;

enum Src {
    File { f: File, cache: Vec<u8>, cache_at: u64 },
    Mem(Vec<u8>),
}

pub struct Tokenizer {
    src: Src,
    pub pos: u64,
    pub size: u64,
}

impl Tokenizer {
    pub fn from_file(f: File, size: u64) -> Self {
        Tokenizer { src: Src::File { f, cache: Vec::new(), cache_at: 0 }, pos: 0, size }
    }

    pub fn from_bytes(b: Vec<u8>) -> Self {
        let size = b.len() as u64;
        Tokenizer { src: Src::Mem(b), pos: 0, size }
    }

    /// Fill `buf` from absolute offset `at`; returns how many bytes exist there.
    fn read_raw(&mut self, at: u64, buf: &mut [u8]) -> PResult<usize> {
        if at >= self.size || buf.is_empty() {
            return Ok(0);
        }
        let avail = ((self.size - at) as usize).min(buf.len());
        match &mut self.src {
            Src::Mem(b) => {
                let start = at as usize;
                buf[..avail].copy_from_slice(&b[start..start + avail]);
                Ok(avail)
            }
            Src::File { f, cache, cache_at } => {
                if avail >= WINDOW {
                    f.seek(SeekFrom::Start(at))?;
                    let mut got = 0;
                    while got < avail {
                        let n = f.read(&mut buf[got..avail])?;
                        if n == 0 {
                            break;
                        }
                        got += n;
                    }
                    return Ok(got);
                }
                let in_cache = at >= *cache_at && at + avail as u64 <= *cache_at + cache.len() as u64;
                if !in_cache {
                    let want = ((self.size - at) as usize).min(WINDOW);
                    cache.resize(want, 0);
                    f.seek(SeekFrom::Start(at))?;
                    let mut got = 0;
                    while got < want {
                        let n = f.read(&mut cache[got..])?;
                        if n == 0 {
                            break;
                        }
                        got += n;
                    }
                    cache.truncate(got);
                    *cache_at = at;
                }
                let off = (at - *cache_at) as usize;
                let n = avail.min(cache.len().saturating_sub(off));
                buf[..n].copy_from_slice(&cache[off..off + n]);
                Ok(n)
            }
        }
    }

    fn remaining(&self) -> u64 {
        self.size.saturating_sub(self.pos)
    }

    /// readToken / readBuffer: advance by what was read, Eof when short.
    pub fn read(&mut self, len: usize) -> PResult<Vec<u8>> {
        if len as u64 > self.remaining() {
            // Don't allocate a corrupt length; the JS would hit EOF here too.
            self.pos = self.size.max(self.pos);
            return Err(PErr::Eof);
        }
        let mut v = vec![0u8; len];
        let n = self.read_raw(self.pos, &mut v)?;
        self.pos += n as u64;
        if n < len {
            return Err(PErr::Eof);
        }
        Ok(v)
    }

    /// readToken(token, position): strtok3 refuses to go backwards.
    pub fn read_at(&mut self, len: usize, position: u64) -> PResult<Vec<u8>> {
        if position < self.pos {
            return fail("`options.position` must be equal or greater than `tokenizer.position`");
        }
        self.pos = position;
        self.read(len)
    }

    /// Skip `len` bytes as if read (an IgnoreObjectState-style readToken)
    /// without buffering them.
    pub fn skip_read(&mut self, len: i64) -> PResult<()> {
        if len < 0 {
            return fail(format!(
                "The value of \"size\" is out of range. It must be >= 0 && <= 9007199254740991. Received {len}"
            ));
        }
        if len as u64 > self.remaining() {
            self.pos = self.size.max(self.pos);
            return Err(PErr::Eof);
        }
        self.pos += len as u64;
        Ok(())
    }

    pub fn peek(&mut self, len: usize) -> PResult<Vec<u8>> {
        let v = self.peek_less(len)?;
        if v.len() < len {
            return Err(PErr::Eof);
        }
        Ok(v)
    }

    /// peekBuffer with { mayBeLess: true }.
    pub fn peek_less(&mut self, len: usize) -> PResult<Vec<u8>> {
        let n = (len as u64).min(self.remaining()) as usize;
        let mut v = vec![0u8; n];
        let got = self.read_raw(self.pos, &mut v)?;
        v.truncate(got);
        Ok(v)
    }

    pub fn ignore(&mut self, len: i64) {
        let left = self.remaining();
        if len > 0 && len as u64 > left {
            self.pos += left;
        } else if len >= 0 {
            self.pos += len as u64;
        } else {
            self.pos = self.pos.saturating_sub(len.unsigned_abs());
        }
    }

    pub fn u16le(&mut self) -> PResult<u16> {
        let b = self.read(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    pub fn u32be(&mut self) -> PResult<u32> {
        let b = self.read(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}
