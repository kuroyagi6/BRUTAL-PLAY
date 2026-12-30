//! Data saver for the phone: decode any library format (symphonia, pure Rust)
//! and re-encode it to constant-bitrate MP3 (LAME). Used by
//! `GET /stream/{id}?q=saver` when the phone's connection is weak, and for
//! songs saved on the phone, so they take a fraction of the space.
//!
//! The output is cached on disk (see `cache_path`), so a song is converted
//! once and every later request, including seeks, is served from the file.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use mp3lame_encoder::{Bitrate, Builder, DualPcm, Encoder, FlushNoGap, MonoPcm, Quality};
use sha2::{Digest, Sha256};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Saver bitrate. 128 kbps CBR MP3: about 1 MB a minute, plays on every phone.
pub const SAVER_KBPS: u32 = 128;
/// Converted files kept on disk, oldest dropped first past this.
pub const CACHE_MAX_BYTES: u64 = 1024 * 1024 * 1024;

/// Whether converting would save anything. Files already at or under ~192 kbps
/// in a format every phone plays (MP3/AAC) are served as they are.
pub fn worth_transcoding(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let phone_safe = matches!(ext.as_str(), "mp3" | "m4a" | "aac" | "mp4");
    match source_kbps(path) {
        Some(k) if phone_safe => k > SAVER_KBPS * 3 / 2,
        _ => true,
    }
}

/// The file's audio bitrate in kbps, when its tags/headers say.
fn source_kbps(path: &Path) -> Option<u32> {
    use lofty::file::AudioFile;
    use lofty::probe::Probe;
    let f = Probe::open(path).ok()?.guess_file_type().ok()?.read().ok()?;
    let p = f.properties();
    p.audio_bitrate().or(p.overall_bitrate()).filter(|k| *k > 0)
}

/// Where the converted copy of `src` lives. The name hashes the path, size and
/// modified time, so an edited or retagged file gets converted again.
pub fn cache_path(dir: &Path, src: &Path, size: u64, kbps: u32) -> PathBuf {
    let mtime = fs::metadata(src)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut h = Sha256::new();
    h.update(src.to_string_lossy().as_bytes());
    h.update(size.to_le_bytes());
    h.update(mtime.to_le_bytes());
    h.update(kbps.to_le_bytes());
    let hex: String = h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect();
    dir.join(format!("{hex}.mp3"))
}

/// Decode `src` and encode MP3, handing each encoded chunk to `sink`. Stops
/// early (Ok) when `keep_going` returns false. Returns the bytes produced.
pub fn transcode(
    src: &Path,
    kbps: u32,
    mut sink: impl FnMut(&[u8]) -> std::io::Result<()>,
    keep_going: impl Fn() -> bool,
) -> Result<u64, String> {
    let file = File::open(src).map_err(|e| e.to_string())?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = src.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("probe: {e}"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("no audio track")?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("codec: {e}"))?;

    let mut enc: Option<(Encoder, usize)> = None; // (encoder, channels fed: 1 or 2)
    let mut out: Vec<u8> = Vec::new();
    let mut left: Vec<f32> = Vec::new();
    let mut right: Vec<f32> = Vec::new();
    let mut total: u64 = 0;

    loop {
        if !keep_going() {
            return Ok(total);
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(format!("read: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue, // one bad frame: skip it
            Err(e) => return Err(format!("decode: {e}")),
        };
        let spec = *decoded.spec();
        let ch = spec.channels.count().max(1);
        if enc.is_none() {
            enc = Some((build_encoder(spec.rate, ch.min(2), kbps)?, ch.min(2)));
        }
        let mut sb = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        sb.copy_interleaved_ref(decoded);
        let samples = sb.samples();
        let frames = samples.len() / ch;
        if frames == 0 {
            continue;
        }
        let Some((encoder, fed)) = enc.as_mut() else { continue };
        out.clear();
        out.reserve(mp3lame_encoder::max_required_buffer_size(frames));
        let res = if *fed == 1 {
            left.clear();
            left.extend(samples.iter().step_by(ch).take(frames));
            encoder.encode_to_vec(MonoPcm(&left[..]), &mut out)
        } else {
            // Stereo; anything wider keeps its front left/right.
            left.clear();
            right.clear();
            for f in samples.chunks_exact(ch) {
                left.push(f[0]);
                right.push(f[1]);
            }
            encoder.encode_to_vec(DualPcm { left: &left, right: &right }, &mut out)
        };
        res.map_err(|e| format!("encode: {e}"))?;
        if !out.is_empty() {
            sink(&out).map_err(|e| e.to_string())?;
            total += out.len() as u64;
        }
    }

    if let Some((mut encoder, _)) = enc {
        out.clear();
        out.reserve(7200);
        encoder.flush_to_vec::<FlushNoGap>(&mut out).map_err(|e| format!("flush: {e}"))?;
        if !out.is_empty() {
            sink(&out).map_err(|e| e.to_string())?;
            total += out.len() as u64;
        }
    }
    if total == 0 {
        return Err("no audio decoded".into());
    }
    Ok(total)
}

fn build_encoder(rate: u32, channels: usize, kbps: u32) -> Result<Encoder, String> {
    let mut b = Builder::new().ok_or("lame: could not start")?;
    b.set_num_channels(channels as u8).map_err(|e| format!("lame channels: {e}"))?;
    b.set_sample_rate(rate).map_err(|e| format!("lame rate {rate}: {e}"))?;
    b.set_brate(bitrate(kbps)).map_err(|e| format!("lame bitrate: {e}"))?;
    b.set_quality(Quality::Good).map_err(|e| format!("lame quality: {e}"))?;
    // Streamed, so there is no going back to write a VBR/LAME header frame.
    b.set_to_write_vbr_tag(false).map_err(|e| format!("lame tag: {e}"))?;
    b.build().map_err(|e| format!("lame build: {e}"))
}

fn bitrate(kbps: u32) -> Bitrate {
    match kbps {
        0..=64 => Bitrate::Kbps64,
        65..=96 => Bitrate::Kbps96,
        97..=128 => Bitrate::Kbps128,
        129..=160 => Bitrate::Kbps160,
        _ => Bitrate::Kbps192,
    }
}

/// Convert `src` into `dest` (via a `.part` file, renamed when complete),
/// also passing every chunk to `tap`. A failing tap (the phone went away) is
/// ignored, so the cache still fills. Returns false if it was abandoned.
pub fn transcode_to_cache(
    src: &Path,
    dest: &Path,
    kbps: u32,
    mut tap: impl FnMut(&[u8]) -> bool,
    keep_going: impl Fn() -> bool,
) -> Result<bool, String> {
    let dir = dest.parent().ok_or("bad cache path")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let part = dest.with_extension(format!("{}.part", std::process::id() ^ rand_u32()));
    let mut file = File::create(&part).map_err(|e| e.to_string())?;
    let mut tapping = true;
    let res = transcode(
        src,
        kbps,
        |chunk| {
            file.write_all(chunk)?;
            if tapping {
                tapping = tap(chunk);
            }
            Ok(())
        },
        &keep_going,
    );
    drop(file);
    match res {
        Ok(_) if keep_going() => {
            // A parallel request may have finished first; either copy is fine.
            if fs::rename(&part, dest).is_err() {
                let _ = fs::remove_file(&part);
            }
            prune(dir, CACHE_MAX_BYTES);
            Ok(true)
        }
        Ok(_) => {
            let _ = fs::remove_file(&part);
            Ok(false)
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

fn rand_u32() -> u32 {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    u32::from_le_bytes(b)
}

/// Drop the oldest converted files until the folder is under `max` bytes.
/// Leftover `.part` files older than an hour go too.
pub fn prune(dir: &Path, max: u64) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if !md.is_file() {
            continue;
        }
        let modified = md.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let path = e.path();
        if path.extension().is_some_and(|x| x == "part") {
            if modified.elapsed().is_ok_and(|a| a.as_secs() > 3600) {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        files.push((modified, md.len(), path));
    }
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, len, path) in files {
        if total <= max {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A 2 s 44.1 kHz stereo 16-bit WAV of a 440 Hz tone.
    pub(crate) fn write_wav(path: &Path) {
        let rate = 44_100u32;
        let frames = rate * 2;
        let data_len = frames * 4;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&rate.to_le_bytes());
        v.extend_from_slice(&(rate * 4).to_le_bytes());
        v.extend_from_slice(&4u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12000.0) as i16;
            v.extend_from_slice(&s.to_le_bytes());
            v.extend_from_slice(&s.to_le_bytes());
        }
        fs::write(path, v).unwrap();
    }

    #[test]
    fn wav_becomes_a_much_smaller_mp3_in_the_cache() {
        let dir = std::env::temp_dir().join(format!("brutal-transcode-test-{}", rand_u32()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("tone.wav");
        write_wav(&src);
        let size = fs::metadata(&src).unwrap().len();
        assert!(worth_transcoding(&src));
        let dest = cache_path(&dir.join("cache"), &src, size, SAVER_KBPS);
        let mut tapped = 0usize;
        let done = transcode_to_cache(&src, &dest, SAVER_KBPS, |c| { tapped += c.len(); true }, || true).unwrap();
        assert!(done);
        let mp3 = fs::read(&dest).unwrap();
        assert_eq!(mp3.len(), tapped);
        // MPEG audio frame sync on the first frame (no ID3 tag is written).
        assert_eq!(mp3[0], 0xFF);
        assert_eq!(mp3[1] & 0xE0, 0xE0);
        // 2 s at 128 kbps ≈ 32 KB, against ~350 KB of WAV.
        assert!(mp3.len() > 20_000 && mp3.len() < 45_000, "{}", mp3.len());
        // Same file, same key; nothing left half-written.
        assert_eq!(cache_path(&dir.join("cache"), &src, size, SAVER_KBPS), dest);
        let leftovers = fs::read_dir(dir.join("cache")).unwrap().count();
        assert_eq!(leftovers, 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn abandoned_conversion_leaves_no_cache_file() {
        let dir = std::env::temp_dir().join(format!("brutal-transcode-test-{}", rand_u32()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("tone.wav");
        write_wav(&src);
        let dest = dir.join("cache").join("x.mp3");
        let done = transcode_to_cache(&src, &dest, SAVER_KBPS, |_| true, || false).unwrap();
        assert!(!done);
        assert!(!dest.exists());
        assert_eq!(fs::read_dir(dir.join("cache")).unwrap().count(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prune_drops_oldest_first() {
        let dir = std::env::temp_dir().join(format!("brutal-prune-test-{}", rand_u32()));
        fs::create_dir_all(&dir).unwrap();
        for (i, name) in ["a.mp3", "b.mp3", "c.mp3"].iter().enumerate() {
            fs::write(dir.join(name), vec![0u8; 100]).unwrap();
            let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000 + i as u64);
            File::options().write(true).open(dir.join(name)).unwrap().set_modified(t).unwrap();
        }
        prune(&dir, 200);
        assert!(!dir.join("a.mp3").exists());
        assert!(dir.join("b.mp3").exists() && dir.join("c.mp3").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
