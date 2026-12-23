//! Vorbis comments and METADATA_BLOCK_PICTURE, shared by FLAC and Ogg
//! (ogg/vorbis/VorbisDecoder.js, Vorbis.js VorbisPictureToken, and
//! VorbisParser.addTag).

use super::collector::{Collector, Picture, TagType, TagVal, Val};
use super::tokenizer::{oob, PResult};
use super::util;

/// VorbisDecoder over `data` starting at `offset`.
pub struct Decoder<'a> {
    data: &'a [u8],
    pub offset: usize,
}

impl<'a> Decoder<'a> {
    pub fn new(data: &'a [u8], offset: usize) -> Self {
        Decoder { data, offset }
    }

    pub fn read_u32(&mut self) -> PResult<u32> {
        let v = util::le_u32(self.data, self.offset)?;
        self.offset += 4;
        Ok(v)
    }

    pub fn read_string(&mut self) -> PResult<String> {
        let len = self.read_u32()? as usize;
        let s = String::from_utf8_lossy(util::js_slice(self.data, self.offset, self.offset.saturating_add(len)))
            .into_owned();
        self.offset = self.offset.saturating_add(len);
        Ok(s)
    }

    /// parseUserComment → (KEY, value). The key is `slice(0, idx)` upper-cased,
    /// so a comment without '=' keeps all but its last character as the key.
    pub fn user_comment(&mut self) -> PResult<(String, String)> {
        let v = self.read_string()?;
        Ok(match v.find('=') {
            Some(i) => (v[..i].to_uppercase(), v[i + 1..].to_string()),
            None => {
                let mut k = v.clone();
                k.pop();
                (k.to_uppercase(), v)
            }
        })
    }
}

/// VorbisPictureToken.get.
pub fn picture(b: &[u8]) -> PResult<Picture> {
    let at = |off: Option<usize>| -> PResult<u32> {
        match off {
            Some(o) => util::be_u32(b, o),
            None => oob(),
        }
    };
    let mut off = 0usize;
    at(Some(off))?; // picture type
    off += 4;
    let mime_len = at(Some(off))? as usize;
    off += 4;
    let format = String::from_utf8_lossy(util::js_slice(b, off, off.saturating_add(mime_len))).into_owned();
    let off2 = off.checked_add(mime_len);
    let desc_len = at(off2)? as usize;
    let mut off = off2.unwrap_or(usize::MAX).saturating_add(4);
    off = off.checked_add(desc_len).ok_or(super::tokenizer::PErr::Msg(
        "Offset is outside the bounds of the DataView".into(),
    ))?;
    for _ in 0..4 {
        at(Some(off))?; // width, height, colour depth, indexed colours
        off += 4;
    }
    let data_len = at(Some(off))? as usize;
    off += 4;
    let data = util::js_slice(b, off, off.saturating_add(data_len)).to_vec();
    Ok(Picture { format: Some(format), data })
}

/// VorbisParser.addTag: a base64 METADATA_BLOCK_PICTURE becomes a picture.
pub fn add_tag(c: &mut Collector, key: &str, value: String) -> PResult<()> {
    if key == "METADATA_BLOCK_PICTURE" {
        let pic = picture(&util::base64_decode(&value))?;
        c.add_tag(TagType::Vorbis, key, TagVal::Pic(pic));
    } else {
        c.add_tag(TagType::Vorbis, key, TagVal::V(Val::Str(value)));
    }
    Ok(())
}

/// VorbisParser.parseUserCommentList.
pub fn comment_list(c: &mut Collector, page: &[u8], offset: usize) -> PResult<()> {
    let vendor_len = util::le_u32(page, offset)? as usize;
    let off = offset + 4 + vendor_len;
    let mut count = util::le_u32(page, off)?;
    let mut d = Decoder::new(page, off + 4);
    while count > 0 {
        count -= 1;
        let (k, v) = d.user_comment()?;
        add_tag(c, &k, v)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn comment(s: &str) -> Vec<u8> {
        let mut v = (s.len() as u32).to_le_bytes().to_vec();
        v.extend_from_slice(s.as_bytes());
        v
    }

    #[test]
    fn comment_keys() {
        let mut data = comment("title=Lower Key");
        data.extend(comment("NOEQUALS"));
        let mut d = Decoder::new(&data, 0);
        assert_eq!(d.user_comment().unwrap(), ("TITLE".into(), "Lower Key".into()));
        assert_eq!(d.user_comment().unwrap(), ("NOEQUAL".into(), "NOEQUALS".into()));
        assert!(d.user_comment().is_err());
    }

    #[test]
    fn picture_token() {
        let mut b = Vec::new();
        b.extend(3u32.to_be_bytes());
        b.extend(9u32.to_be_bytes());
        b.extend(b"image/png");
        b.extend(0u32.to_be_bytes());
        b.extend([0u8; 16]);
        b.extend(2u32.to_be_bytes());
        b.extend([7u8, 8]);
        let p = picture(&b).unwrap();
        assert_eq!(p.format.as_deref(), Some("image/png"));
        assert_eq!(p.data, vec![7, 8]);
        assert!(picture(&b[..10]).is_err());
    }
}
