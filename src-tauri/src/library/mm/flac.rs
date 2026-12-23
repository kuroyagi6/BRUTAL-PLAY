//! Port of music-metadata 7.14 flac/FlacParser.js (an AbstractID3Parser, so
//! leading ID3v2, then the metadata blocks, then APEv2/ID3v1 at the end).

use super::collector::{Collector, TagType, TagVal};
use super::tokenizer::{fail, PErr, PResult, Tokenizer};
use super::{mpeg, tail, util, vorbis};

pub fn parse(c: &mut Collector, t: &mut Tokenizer, ape: Option<tail::ApeHeader>) -> PResult<()> {
    match parse_inner(c, t, ape) {
        Err(PErr::Eof) => Ok(()),
        r => r,
    }
}

fn parse_inner(c: &mut Collector, t: &mut Tokenizer, ape: Option<tail::ApeHeader>) -> PResult<()> {
    mpeg::read_leading_id3v2(c, t)?;
    let magic = t.read(4)?;
    if util::fourcc(&magic)? != "fLaC" {
        return fail("Invalid FLAC preamble");
    }
    loop {
        let h = t.read(4)?;
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7f;
        let len = util::be_u24(&h, 1)? as usize;
        match kind {
            0 => {
                if len != 34 {
                    return fail("Unexpected block-stream-info length");
                }
                let b = t.read(34)?;
                c.set_format_codec("FLAC");
                let sample_rate = (util::be_u24(&b, 10)? >> 4) as f64;
                c.format.sample_rate = Some(sample_rate);
                // getBitAllignedNumber(buf, 13, 4, 36): JS `<< 32` is a no-op,
                // so this ORs the low nibble into a signed 32-bit value.
                let total = ((b[13] & 0x0f) as i32) | util::be_i32(&b, 14)?;
                if total > 0 {
                    c.format.duration = Some(total as f64 / sample_rate);
                }
            }
            4 => {
                let data = t.read(len)?;
                let mut d = vorbis::Decoder::new(&data, 0);
                d.read_string()?; // vendor
                let count = d.read_u32()?;
                for _ in 0..count {
                    let (k, v) = d.user_comment()?;
                    vorbis::add_tag(c, &k, v)?;
                }
            }
            6 => {
                let data = t.read(len)?;
                let pic = vorbis::picture(&data)?;
                c.add_tag(TagType::Vorbis, "METADATA_BLOCK_PICTURE", TagVal::Pic(pic));
            }
            _ => t.ignore(len as i64),
        }
        if last {
            break;
        }
    }
    let size = t.size;
    if size > 0 {
        if let Some(d) = c.format.duration.filter(|d| *d != 0.0 && !d.is_nan()) {
            let data_size = size as f64 - t.pos as f64;
            c.format.bitrate = Some(8.0 * data_size / d);
        }
    }
    tail::parse_id3v1(c, t, ape)?;
    Ok(())
}
