//! Port of music-metadata 7.14 asf/AsfParser.js (WMA). Everything after the
//! top-level header runs inside a try/catch that swallows every error, so a
//! malformed object just ends the parse with whatever was collected.

use super::collector::{Collector, Picture, TagType, TagVal, Val};
use super::tokenizer::{PResult, Tokenizer};
use super::util::{self, Enc};

const HEADER: &str = "75B22630-668E-11CF-A6D9-00AA0062CE6C";
const FILE_PROPERTIES: &str = "8CABDCA1-A947-11CF-8EE4-00C00C205365";
const STREAM_PROPERTIES: &str = "B7DC0791-A9B7-11CF-8EE6-00C00C205365";
const HEADER_EXTENSION: &str = "5FBF03B5-A92E-11CF-8EE3-00C00C205365";
const CODEC_LIST: &str = "86D15240-311D-11D0-A3A4-00A0C90348F6";
const CONTENT_DESCRIPTION: &str = "75B22633-668E-11CF-A6D9-00AA0062CE6C";
const EXT_CONTENT_DESCRIPTION: &str = "D2D0A440-E307-11D2-97F0-00A0C95EA850";
const STREAM_BITRATE: &str = "7BF875CE-468D-11D1-8D82-006097C9A2B2";
const PADDING: &str = "1806D474-CADF-4509-A4BA-9AABCB96AAE8";
const EXT_STREAM_PROPERTIES: &str = "14E6A5CB-C672-4332-8399-A96952065B5A";
const METADATA: &str = "C5F8CBEA-5BAF-4877-8467-AA8C44FA4CCA";
const METADATA_LIBRARY: &str = "44231C94-9498-49D1-A141-1D134E457054";
const COMPATIBILITY: &str = "26F18B5D-4584-47EC-9F5F-0E651F0452C9";
const INDEX_PLACEHOLDER: &str = "D9AADE20-7C17-4F9C-BC28-8555DD98E2A2";

/// GUID.decode: note the parts are not zero-padded (`toString(16)`).
fn guid(b: &[u8]) -> PResult<String> {
    let s = format!(
        "{:x}-{:x}-{:x}-{:x}-{}",
        util::node_u32le(b, 0)?,
        util::node_u16le(b, 4)?,
        util::node_u16le(b, 6)?,
        util::node_u16be(b, 8)?,
        util::js_slice(b, 10, 16).iter().map(|x| format!("{x:02x}")).collect::<String>()
    );
    Ok(s.to_uppercase())
}

fn unicode(b: &[u8]) -> PResult<String> {
    match util::decode_string(b, Enc::Utf16le) {
        Ok(s) => Ok(util::strip_nulls(&s).to_string()),
        Err(e) => super::tokenizer::fail(e),
    }
}

pub fn parse(c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
    let h = t.read(30)?;
    let id = guid(&h[..16])?;
    if id != HEADER {
        return super::tokenizer::fail(format!("expected asf header; but was not found; got: {id}"));
    }
    let count = util::le_u32(&h, 24)?;
    let _ = objects(c, t, count);
    Ok(())
}

fn obj_header(t: &mut Tokenizer) -> PResult<(String, f64)> {
    let b = t.read(24)?;
    Ok((guid(&b[..16])?, util::le_u64(&b, 16)? as f64))
}

/// State tokens read objectSize - 24 bytes; Buffer.alloc rejects negatives.
fn read_state(t: &mut Tokenizer, size: f64) -> PResult<Vec<u8>> {
    let len = size - 24.0;
    if len < 0.0 {
        return super::tokenizer::fail("The value of \"size\" is out of range.");
    }
    t.read(len as usize)
}

fn objects(c: &mut Collector, t: &mut Tokenizer, mut n: u32) -> PResult<()> {
    loop {
        let (id, size) = obj_header(t)?;
        match id.as_str() {
            FILE_PROPERTIES => {
                let b = read_state(t, size)?;
                let play = util::le_u64(&b, 40)?;
                let preroll = util::le_u64(&b, 56)?;
                util::le_u32(&b, 68)?;
                util::le_u32(&b, 72)?;
                let max_bitrate = util::le_u32(&b, 76)?;
                c.format.duration = Some((play / 1000) as f64 / 10000.0 - preroll as f64 / 1000.0);
                c.format.bitrate = Some(max_bitrate as f64);
            }
            STREAM_PROPERTIES => {
                let b = read_state(t, size)?;
                guid(&b)?;
                guid(util::js_slice(&b, 8, b.len()))?;
            }
            HEADER_EXTENSION => {
                let b = t.read(22)?;
                let ext_size = util::node_u32le(&b, 18)?;
                extensions(c, t, ext_size as f64)?;
            }
            CONTENT_DESCRIPTION => {
                let b = read_state(t, size)?;
                let mut pos = 10usize;
                let mut tags = Vec::new();
                for (i, name) in ["Title", "Author", "Copyright", "Description", "Rating"].iter().enumerate() {
                    let len = util::node_u16le(&b, i * 2)? as usize;
                    if len > 0 {
                        let end = pos + len;
                        let v = unicode(util::js_slice(&b, pos, end))?;
                        tags.push((name.to_string(), TagVal::V(Val::Str(v))));
                        pos = end;
                    }
                }
                add_tags(c, tags);
            }
            EXT_CONTENT_DESCRIPTION => {
                let b = read_state(t, size)?;
                let tags = ext_content(&b)?;
                add_tags(c, tags);
            }
            CODEC_LIST => {
                let hb = t.read(20)?;
                let entries = util::node_u16le(&hb, 16)?;
                let mut audio: Vec<String> = Vec::new();
                for _ in 0..entries {
                    let kind = t.u16le()?;
                    let name = codec_string(t)?;
                    codec_string(t)?;
                    let info_len = t.u16le()?;
                    t.read(info_len as usize)?;
                    if kind & 2 != 0 {
                        audio.push(name);
                    }
                }
                c.set_format_codec(audio.join("/"));
            }
            STREAM_BITRATE | PADDING => t.ignore((size - 24.0) as i64),
            _ => t.skip_read((size - 24.0) as i64)?,
        }
        // do { ... } while (--numberOfObjectHeaders): 0 wraps to "forever".
        n = n.wrapping_sub(1);
        if n == 0 {
            return Ok(());
        }
    }
}

fn extensions(c: &mut Collector, t: &mut Tokenizer, mut size: f64) -> PResult<()> {
    loop {
        let (id, obj_size) = obj_header(t)?;
        let remaining = obj_size - 24.0;
        match id.as_str() {
            EXT_STREAM_PROPERTIES => {
                let b = read_state(t, obj_size)?;
                for off in (0..=56).step_by(4) {
                    // The fields it decodes end at offset 60.
                    if off + 4 > b.len() {
                        return super::tokenizer::fail("ExtendedStreamPropertiesObject out of range");
                    }
                }
            }
            METADATA | METADATA_LIBRARY => {
                let b = read_state(t, obj_size)?;
                let tags = metadata_records(&b)?;
                add_tags(c, tags);
            }
            PADDING | COMPATIBILITY | INDEX_PLACEHOLDER => t.ignore(remaining as i64),
            _ => t.skip_read(remaining as i64)?,
        }
        size -= obj_size;
        if size <= 0.0 {
            return Ok(());
        }
    }
}

/// readString: u16 length in characters, utf16le, first NUL removed.
fn codec_string(t: &mut Tokenizer) -> PResult<String> {
    let len = t.u16le()? as usize;
    let b = t.read(len * 2)?;
    let s = util::buf_to_string(&b, Enc::Utf16le, 0, b.len());
    Ok(s.replacen('\0', "", 1))
}

fn add_tags(c: &mut Collector, tags: Vec<(String, TagVal)>) {
    for (name, v) in tags {
        c.add_tag(TagType::Asf, &name, v);
    }
}

fn ext_content(b: &[u8]) -> PResult<Vec<(String, TagVal)>> {
    let mut tags = Vec::new();
    let count = util::node_u16le(b, 0)?;
    let mut pos = 2usize;
    for _ in 0..count {
        let name_len = util::node_u16le(b, pos)? as usize;
        pos += 2;
        let name = unicode(util::js_slice(b, pos, pos + name_len))?;
        pos += name_len;
        let kind = util::node_u16le(b, pos)?;
        pos += 2;
        let value_len = util::node_u16le(b, pos)? as usize;
        pos += 2;
        let value = util::js_slice(b, pos, pos + value_len);
        pos += value_len;
        tags.push(post_process(&name, kind, value)?);
    }
    Ok(tags)
}

fn metadata_records(b: &[u8]) -> PResult<Vec<(String, TagVal)>> {
    let mut tags = Vec::new();
    let count = util::node_u16le(b, 0)?;
    let mut pos = 2usize;
    for _ in 0..count {
        pos += 4;
        let name_len = util::node_u16le(b, pos)? as usize;
        pos += 2;
        let kind = util::node_u16le(b, pos)?;
        pos += 2;
        let data_len = util::node_u32le(b, pos)? as usize;
        pos += 4;
        let name = unicode(util::js_slice(b, pos, pos + name_len))?;
        pos += name_len;
        let data = util::js_slice(b, pos, pos.saturating_add(data_len));
        pos = pos.saturating_add(data_len);
        tags.push(post_process(&name, kind, data)?);
    }
    Ok(tags)
}

/// State.postProcessTag + AsfUtil attribute parsers.
fn post_process(name: &str, kind: u16, data: &[u8]) -> PResult<(String, TagVal)> {
    if name == "WM/Picture" {
        return Ok((name.to_string(), TagVal::Pic(wm_picture(data)?)));
    }
    let v = match kind {
        0 => Val::Str(unicode(data)?),
        1 | 6 => Val::Other,
        2 => Val::Bool(util::node_u16le(data, 0)? == 1),
        3 => Val::Num(util::node_u32le(data, 0)? as f64),
        4 => Val::Num(util::le_u64(data, 0)? as f64),
        5 => Val::Num(util::node_u16le(data, 0)? as f64),
        _ => return super::tokenizer::fail(format!("unexpected value headerType: {kind}")),
    };
    Ok((name.to_string(), TagVal::V(v)))
}

/// WmPictureToken.get, including its quirk that the description is never
/// read separately: data starts 4 bytes after the MIME type's terminator.
fn wm_picture(b: &[u8]) -> PResult<Picture> {
    util::node_u8(b, 0)?;
    util::node_i32le(b, 1)?;
    let mut index = 5usize;
    while util::node_u16be(b, index)? != 0 {
        index += 2;
    }
    let format = util::buf_to_string(b, Enc::Utf16le, 5, index);
    let data = util::js_slice(b, index + 4, b.len()).to_vec();
    Ok(Picture { format: Some(format), data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guid_strings_are_unpadded_upper_hex() {
        assert_eq!(guid(&[b'x'; 16]).unwrap(), "78787878-7878-7878-7878-787878787878");
        let header = [
            0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11, 0xa6, 0xd9, 0x00, 0xaa, 0x00, 0x62, 0xce, 0x6c,
        ];
        assert_eq!(guid(&header).unwrap(), HEADER);
        let mut small = [0u8; 16];
        small[0] = 0x0a;
        assert_eq!(guid(&small).unwrap(), "A-0-0-0-000000000000");
    }

    #[test]
    fn wm_picture_quirk() {
        let mut b = vec![3u8, 4, 0, 0, 0];
        for ch in "image/png".encode_utf16() {
            b.extend(ch.to_le_bytes());
        }
        b.extend([0, 0, 0, 0, 9, 9]);
        let p = wm_picture(&b).unwrap();
        assert_eq!(p.format.as_deref(), Some("image/png"));
        assert_eq!(p.data, vec![9, 9]);
    }
}
