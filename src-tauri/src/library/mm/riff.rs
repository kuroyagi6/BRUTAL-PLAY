//! Port of music-metadata 7.14 wav/WaveParser.js (RIFF/WAVE: fmt, fact, data,
//! LIST/INFO and embedded 'id3 ' chunks).

use super::collector::{Collector, TagType, TagVal, Val};
use super::tokenizer::{fail, PErr, PResult, Tokenizer};
use super::util::{self, Enc};
use super::id3v2;

fn chunk_header(t: &mut Tokenizer) -> PResult<(String, u32)> {
    let b = t.read(8)?;
    let id: String = b[..4].iter().map(|&c| c as char).collect();
    Ok((id, util::le_u32(&b, 4)?))
}

fn wave_format(tag: u16) -> Option<&'static str> {
    Some(match tag {
        1 => "PCM",
        2 => "ADPCM",
        3 => "IEEE_FLOAT",
        80 => "MPEG",
        146 => "DOLBY_AC3_SPDIF",
        255 => "RAW_AAC1",
        576 => "RAW_SPORT",
        577 => "ESST_AC3",
        5632 => "MPEG_ADTS_AAC",
        5634 => "MPEG_LOAS",
        8192 => "DVM",
        8193 => "DTS2",
        9 => "DRM",
        _ => return None,
    })
}

#[derive(Default)]
struct Wave {
    block_align: Option<f64>,
    fact_samples: Option<f64>,
}

pub fn parse(c: &mut Collector, t: &mut Tokenizer) -> PResult<()> {
    let (id, size) = chunk_header(t)?;
    if id != "RIFF" {
        return Ok(());
    }
    match parse_riff(c, t, size) {
        Err(PErr::Eof) => Ok(()),
        r => r,
    }
}

fn parse_riff(c: &mut Collector, t: &mut Tokenizer, chunk_size: u32) -> PResult<()> {
    let kind = util::fourcc(&t.read(4)?)?;
    if kind != "WAVE" {
        return fail(format!("Unsupported RIFF format: RIFF/{kind}"));
    }
    let mut w = Wave::default();
    let mut remaining = chunk_size as f64 - 4.0;
    while remaining >= 8.0 {
        let (id, size) = chunk_header(t)?;
        remaining -= 8.0 + size as f64;
        match id.as_str() {
            "LIST" => {
                let lt: String = t.read(4)?.iter().map(|&b| b as char).collect();
                if lt == "INFO" {
                    parse_info(c, t, size as f64 - 4.0)?;
                } else {
                    t.ignore(size as i64 - 4);
                }
            }
            "fact" => {
                if size < 4 {
                    return fail("Invalid fact chunk size.");
                }
                let b = t.read(size as usize)?;
                w.fact_samples = Some(util::le_u32(&b, 0)? as f64);
            }
            "fmt " => {
                if size < 16 {
                    return fail("Invalid chunk size");
                }
                let b = t.read(size as usize)?;
                let tag = util::le_u16(&b, 0)?;
                let rate = util::le_u32(&b, 4)? as f64;
                let align = util::le_u16(&b, 12)? as f64;
                let codec = match wave_format(tag) {
                    Some(n) => n.to_string(),
                    None => format!("non-PCM ({tag})"),
                };
                c.set_format_codec(codec);
                c.format.sample_rate = Some(rate);
                c.format.bitrate = Some(align * rate * 8.0);
                w.block_align = Some(align);
            }
            "id3 " | "ID3 " => {
                let b = t.read(size as usize)?;
                let mut sub = Tokenizer::from_bytes(b);
                id3v2::parse(c, &mut sub)?;
            }
            "data" => {
                let mut cs = size as f64;
                let left = t.size as f64 - t.pos as f64;
                if t.size > 0 && left < cs {
                    cs = left;
                }
                let align = w.block_align.unwrap_or(f64::NAN);
                let samples = match w.fact_samples {
                    Some(n) => n,
                    None if cs == 4294967295.0 => f64::NAN,
                    None => cs / align,
                };
                let sr = c.format.sample_rate.unwrap_or(f64::NAN);
                if samples != 0.0 && !samples.is_nan() {
                    c.format.duration = Some(samples / sr);
                }
                c.format.bitrate =
                    Some(if c.format.codec.as_deref() == Some("ADPCM") { 352000.0 } else { align * sr * 8.0 });
                t.ignore(size as i64);
            }
            "bext" => {
                t.read(420)?;
                t.ignore(size as i64 - 420);
            }
            _ => t.ignore(size as i64),
        }
        if size % 2 == 1 {
            t.ignore(1);
        }
    }
    Ok(())
}

fn parse_info(c: &mut Collector, t: &mut Tokenizer, mut size: f64) -> PResult<()> {
    while size >= 8.0 {
        let (id, len) = chunk_header(t)?;
        let padded = len as usize + (len as usize & 1);
        let b = t.read(padded)?;
        let value = util::buf_to_string(&b, Enc::Ascii, 0, len as usize);
        c.add_tag(TagType::Exif, &id, TagVal::V(Val::s(util::strip_nulls(&value))));
        size -= 8.0 + padded as f64;
    }
    if size != 0.0 {
        return fail(format!("Illegal remaining size: {}", util::js_number_string(size)));
    }
    Ok(())
}
