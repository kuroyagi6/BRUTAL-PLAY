//! Video help for the phone, done with ffmpeg when it is installed on the PC
//! (on PATH, or in C:\ffmpeg\…\bin). ffprobe reads each video's length and
//! codecs once; ffmpeg makes the list thumbnails, and converts while streaming
//! when a phone can't play a file as it is (MKV / MOV containers, codecs like
//! HEVC) or asks for the data saver. Without ffmpeg, phones get the files as
//! they are, like before.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant, UNIX_EPOCH};

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Data-saver video: at most this tall, roughly 0.4 GB an hour.
pub const SAVER_HEIGHT: u32 = 480;
/// Videos a phone can't decode are re-encoded at most this tall.
pub const CONVERT_HEIGHT: u32 = 720;
const THUMB_WIDTH: u32 = 320;
const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
const THUMB_TIMEOUT: Duration = Duration::from_secs(20);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
const FFMPEG: &str = "ffmpeg.exe";
#[cfg(windows)]
const FFPROBE: &str = "ffprobe.exe";
#[cfg(not(windows))]
const FFMPEG: &str = "ffmpeg";
#[cfg(not(windows))]
const FFPROBE: &str = "ffprobe";

#[derive(Clone, Debug)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

/// ffmpeg + ffprobe, looked up once per run. None: not installed.
pub fn tools() -> Option<&'static Tools> {
    static TOOLS: OnceLock<Option<Tools>> = OnceLock::new();
    TOOLS.get_or_init(find_tools).as_ref()
}

fn tools_in(dir: &Path) -> Option<Tools> {
    let (ffmpeg, ffprobe) = (dir.join(FFMPEG), dir.join(FFPROBE));
    (ffmpeg.is_file() && ffprobe.is_file()).then_some(Tools { ffmpeg, ffprobe })
}

fn find_tools() -> Option<Tools> {
    if let Some(path) = std::env::var_os("PATH") {
        if let Some(t) = std::env::split_paths(&path).find_map(|d| tools_in(&d)) {
            return Some(t);
        }
    }
    // Hand-made installs that never made it onto PATH: C:\ffmpeg\bin, or the
    // unzipped C:\ffmpeg\<build>\bin.
    for root in [r"C:\ffmpeg", r"C:\Program Files\ffmpeg"] {
        let root = Path::new(root);
        if let Some(t) = tools_in(&root.join("bin")) {
            return Some(t);
        }
        if let Ok(dirs) = std::fs::read_dir(root) {
            if let Some(t) = dirs.flatten().find_map(|e| tools_in(&e.path().join("bin"))) {
                return Some(t);
            }
        }
    }
    None
}

fn command(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW); // no console flash
    }
    c
}

/// Run to the end and return stdout, or None on failure or after `timeout`
/// (a damaged file must not hang a helper forever).
fn run_capture(mut cmd: Command, timeout: Duration) -> Option<Vec<u8>> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = child.stdout.take()?;
    // Read on a thread: a full pipe would otherwise stall the child.
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    let ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let bytes = reader.join().ok()?;
    ok.then_some(bytes)
}

/// What ffprobe says about a video, as far as the phone cares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Probe {
    pub duration: Option<f64>,
    pub video: Option<String>,
    pub audio: Option<String>,
    pub height: Option<u32>,
    /// The picture's pixel format: phones only decode 8-bit 4:2:0 H.264.
    pub pix_fmt: Option<String>,
}

pub fn probe(tools: &Tools, file: &Path) -> Option<Probe> {
    let mut cmd = command(&tools.ffprobe);
    cmd.args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]).arg(file);
    let out = run_capture(cmd, PROBE_TIMEOUT)?;
    parse_probe(&serde_json::from_slice(&out).ok()?)
}

pub fn parse_probe(v: &Value) -> Option<Probe> {
    let streams = v.get("streams")?.as_array()?;
    // An MP4's cover picture is a "video" stream too; skip it.
    let cover = |s: &Value| s.pointer("/disposition/attached_pic").and_then(Value::as_i64) == Some(1);
    let video = streams.iter().find(|s| s["codec_type"] == "video" && !cover(s));
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let duration = v
        .pointer("/format/duration")
        .and_then(|d| d.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| d.as_f64()))
        .filter(|d| d.is_finite() && *d > 0.0);
    let codec = |s: Option<&Value>| s.and_then(|s| s["codec_name"].as_str()).map(str::to_owned);
    Some(Probe {
        duration,
        video: codec(video),
        audio: codec(audio),
        height: video.and_then(|s| s["height"].as_u64()).and_then(|h| u32::try_from(h).ok()),
        pix_fmt: video.and_then(|s| s["pix_fmt"].as_str()).map(str::to_owned),
    })
}

/// How a phone gets a video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    /// The file as it is, with Range requests, so the phone seeks natively.
    Direct,
    /// The same video and sound, repackaged into a container phones play.
    Remux,
    /// The picture re-encoded to H.264: a codec phones can't decode.
    Convert,
}

impl Play {
    pub fn as_str(self) -> &'static str {
        match self {
            Play::Direct => "direct",
            Play::Remux => "remux",
            Play::Convert => "convert",
        }
    }
}

/// Codecs a phone browser decodes.
fn phone_video(c: &str) -> bool {
    matches!(c, "h264" | "vp8" | "vp9" | "av1")
}

/// From the extension and, once ffprobe ran, the codecs. Before that, phone
/// containers are tried as they are and others repackaged.
pub fn classify(ext: &str, probe: Option<&Probe>) -> Play {
    let ext = ext.to_ascii_lowercase();
    let native = matches!(ext.as_str(), ".mp4" | ".m4v" | ".webm" | ".ogv");
    let Some(p) = probe else {
        return if native { Play::Direct } else { Play::Remux };
    };
    let v = p.video.as_deref().unwrap_or("");
    let a = p.audio.as_deref();
    let audio_in = |ok: &[&str]| a.is_none_or(|a| ok.contains(&a));
    if v.is_empty() {
        // Sound only: copy it over if the container is the trouble.
        return if native { Play::Direct } else { Play::Remux };
    }
    if ext == ".ogv" && matches!(v, "theora" | "vp8") && audio_in(&["vorbis", "opus"]) {
        return Play::Direct; // Ogg: Firefox plays it
    }
    if !phone_video(v) {
        return Play::Convert;
    }
    // 10-bit / 4:4:4 H.264 ("High 10"): phones can't decode it.
    if v == "h264" && p.pix_fmt.as_deref().is_some_and(|f| !matches!(f, "yuv420p" | "yuvj420p")) {
        return Play::Convert;
    }
    let fits = match ext.as_str() {
        ".mp4" | ".m4v" => matches!(v, "h264" | "av1" | "vp9") && audio_in(&["aac", "mp3", "opus"]),
        ".webm" => matches!(v, "vp8" | "vp9" | "av1") && audio_in(&["opus", "vorbis"]),
        _ => false,
    };
    if fits {
        Play::Direct
    } else if v == "vp8" && !audio_in(&["opus", "vorbis"]) {
        Play::Convert // VP8 only fits WebM, which needs Opus / Vorbis sound
    } else {
        Play::Remux
    }
}

/// What a phone asked for: `remux` / `convert` (whatever the file needs), or
/// `saver` (small H.264 whatever the file is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Remux,
    Convert,
    Saver,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "remux" => Some(Mode::Remux),
            "convert" => Some(Mode::Convert),
            "saver" => Some(Mode::Saver),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Remux => "remux",
            Mode::Convert => "convert",
            Mode::Saver => "saver",
        }
    }
}

/// One ffmpeg run's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// WebM out (VP8/VP9 with Opus/Vorbis kept as they are), else fragmented MP4.
    pub webm: bool,
    pub copy_video: bool,
    pub copy_audio: bool,
    /// Re-encode: at most this tall, this quality (x264 CRF) and peak rate.
    pub max_height: u32,
    pub crf: u32,
    pub maxrate: &'static str,
    pub bufsize: &'static str,
    pub audio_kbps: u32,
}

pub fn plan(mode: Mode, probe: Option<&Probe>) -> Plan {
    let v = probe.and_then(|p| p.video.as_deref()).unwrap_or("");
    let a = probe.and_then(|p| p.audio.as_deref());
    let base = Plan {
        webm: false,
        copy_video: false,
        copy_audio: false,
        max_height: CONVERT_HEIGHT,
        crf: 23,
        maxrate: "3M",
        bufsize: "6M",
        audio_kbps: 160,
    };
    match mode {
        Mode::Saver => Plan { max_height: SAVER_HEIGHT, crf: 28, maxrate: "900k", bufsize: "1800k", audio_kbps: 96, ..base },
        Mode::Convert => Plan { copy_audio: a.is_some_and(|a| matches!(a, "aac" | "mp3")), ..base },
        Mode::Remux => {
            let webm = matches!(v, "vp8" | "vp9") && a.is_none_or(|a| matches!(a, "opus" | "vorbis"));
            let copy_audio = webm || a.is_none_or(|a| matches!(a, "aac" | "mp3" | "opus"));
            Plan { webm, copy_video: true, copy_audio, ..base }
        }
    }
}

fn push(args: &mut Vec<OsString>, items: &[&str]) {
    args.extend(items.iter().map(OsString::from));
}

/// ffmpeg arguments that stream `file` from `start` seconds to stdout. The
/// output can't seek, so a phone seeking far restarts it at a new `start`.
pub fn stream_args(file: &Path, start: f64, plan: &Plan) -> Vec<OsString> {
    let mut a = Vec::new();
    push(&mut a, &["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if start >= 0.5 {
        push(&mut a, &["-ss", &format!("{start:.3}")]);
    }
    push(&mut a, &["-i"]);
    a.push(file.as_os_str().to_owned());
    push(&mut a, &["-map", "0:V:0?", "-map", "0:a:0?", "-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1"]);
    if plan.copy_video {
        push(&mut a, &["-c:v", "copy", "-avoid_negative_ts", "make_zero"]);
    } else {
        let scale = format!("scale=-2:'trunc(min({},ih)/2)*2'", plan.max_height);
        let crf = plan.crf.to_string();
        push(&mut a, &["-c:v", "libx264", "-preset", "veryfast", "-crf", &crf]);
        push(&mut a, &["-maxrate", plan.maxrate, "-bufsize", plan.bufsize, "-vf", &scale]);
        // Main profile, 8-bit 4:2:0, a keyframe every ~2 s so playback starts fast.
        push(&mut a, &["-pix_fmt", "yuv420p", "-profile:v", "main", "-g", "48"]);
    }
    if plan.copy_audio {
        push(&mut a, &["-c:a", "copy"]);
    } else {
        let rate = format!("{}k", plan.audio_kbps);
        push(&mut a, &["-c:a", "aac", "-b:a", &rate, "-ac", "2"]);
    }
    if plan.webm {
        push(&mut a, &["-f", "webm", "-live", "1", "-cluster_time_limit", "2000", "pipe:1"]);
    } else {
        push(&mut a, &["-movflags", "frag_keyframe+empty_moov+default_base_moof"]);
        push(&mut a, &["-frag_duration", "2000000", "-f", "mp4", "pipe:1"]);
    }
    a
}

/// Start a streaming ffmpeg. It is killed when the returned child is dropped
/// (the phone went away, seeked elsewhere, or the server stopped).
pub fn spawn_stream(tools: &Tools, args: &[OsString]) -> std::io::Result<tokio::process::Child> {
    let mut c = tokio::process::Command::new(&tools.ffmpeg);
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    c.creation_flags(CREATE_NO_WINDOW);
    c.spawn()
}

/// Where in a video its thumbnail comes from: past any opening titles.
pub fn thumb_time(duration: Option<f64>) -> f64 {
    match duration {
        Some(d) if d > 20.0 => (d * 0.1).min(90.0),
        Some(d) => d / 3.0,
        None => 3.0,
    }
}

/// A small JPEG of one frame, or None.
pub fn thumbnail(tools: &Tools, file: &Path, at: f64) -> Option<Vec<u8>> {
    let grab = |t: f64| {
        let mut cmd = command(&tools.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-ss", &format!("{t:.3}"), "-i"])
            .arg(file)
            .args(["-frames:v", "1", "-vf", &format!("scale={THUMB_WIDTH}:-2"), "-q:v", "6"])
            .args(["-c:v", "mjpeg", "-f", "image2pipe", "pipe:1"]);
        run_capture(cmd, THUMB_TIMEOUT).filter(|b| b.len() > 100 && b.starts_with(&[0xFF, 0xD8]))
    };
    // A time past the end gives nothing: fall back to the first frame.
    grab(at).or_else(|| (at > 0.0).then(|| grab(0.0)).flatten())
}

/// (size, modified time in ns): a changed file gets a new probe / thumbnail.
pub fn file_key(path: &Path) -> Option<(u64, u128)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    md.is_file().then_some((md.len(), mtime))
}

pub fn thumb_path(dir: &Path, src: &Path, size: u64, mtime: u128) -> PathBuf {
    let mut h = Sha256::new();
    h.update(src.to_string_lossy().as_bytes());
    h.update(size.to_le_bytes());
    h.update(mtime.to_le_bytes());
    h.update(format!("thumb{THUMB_WIDTH}").as_bytes());
    let hex: String = h.finalize()[..16].iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!("{hex}.jpg"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    fn p(video: &str, audio: Option<&str>) -> Probe {
        Probe {
            duration: Some(60.0),
            video: Some(video.into()),
            audio: audio.map(Into::into),
            height: Some(1080),
            pix_fmt: Some("yuv420p".into()),
        }
    }

    #[test]
    fn phones_get_files_as_they_are_when_they_can() {
        assert_eq!(classify(".mp4", Some(&p("h264", Some("aac")))), Play::Direct);
        assert_eq!(classify(".M4V", Some(&p("h264", Some("aac")))), Play::Direct);
        assert_eq!(classify(".webm", Some(&p("vp9", Some("opus")))), Play::Direct);
        assert_eq!(classify(".mp4", Some(&p("h264", None))), Play::Direct);
        // Not probed yet: phone containers are tried, others repackaged.
        assert_eq!(classify(".mp4", None), Play::Direct);
        assert_eq!(classify(".mkv", None), Play::Remux);
    }

    #[test]
    fn containers_are_repackaged_and_odd_codecs_converted() {
        // The user's color-theory video: VP9 + Opus in MKV.
        assert_eq!(classify(".mkv", Some(&p("vp9", Some("opus")))), Play::Remux);
        assert_eq!(classify(".mov", Some(&p("h264", Some("aac")))), Play::Remux);
        assert_eq!(classify(".mp4", Some(&p("h264", Some("ac3")))), Play::Remux);
        assert_eq!(classify(".mkv", Some(&p("hevc", Some("aac")))), Play::Convert);
        assert_eq!(classify(".avi", Some(&p("mpeg4", Some("mp3")))), Play::Convert);
        assert_eq!(classify(".mkv", Some(&p("vp8", Some("aac")))), Play::Convert);
        let ten_bit = Probe { pix_fmt: Some("yuv420p10le".into()), ..p("h264", Some("aac")) };
        assert_eq!(classify(".mp4", Some(&ten_bit)), Play::Convert);
    }

    #[test]
    fn plans_keep_what_they_can() {
        let webm = plan(Mode::Remux, Some(&p("vp9", Some("opus"))));
        assert!(webm.webm && webm.copy_video && webm.copy_audio);
        let mp4 = plan(Mode::Remux, Some(&p("h264", Some("dts"))));
        assert!(!mp4.webm && mp4.copy_video && !mp4.copy_audio);
        let conv = plan(Mode::Convert, Some(&p("hevc", Some("aac"))));
        assert!(!conv.copy_video && conv.copy_audio && conv.max_height == CONVERT_HEIGHT);
        let saver = plan(Mode::Saver, Some(&p("h264", Some("aac"))));
        assert!(!saver.copy_video && !saver.copy_audio && saver.max_height == SAVER_HEIGHT && !saver.webm);
    }

    #[test]
    fn stream_args_seek_scale_and_fragment() {
        let a: Vec<String> = stream_args(Path::new("F:/v/x.mkv"), 75.5, &plan(Mode::Saver, None))
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        let at = |k: &str| a.iter().position(|x| x == k).map(|i| a[i + 1].clone());
        assert_eq!(at("-ss").as_deref(), Some("75.500"));
        assert!(a.iter().position(|x| x == "-ss") < a.iter().position(|x| x == "-i"), "fast seek before -i");
        assert_eq!(at("-vf").as_deref(), Some("scale=-2:'trunc(min(480,ih)/2)*2'"));
        assert_eq!(at("-movflags").as_deref(), Some("frag_keyframe+empty_moov+default_base_moof"));
        assert_eq!(a.last().map(String::as_str), Some("pipe:1"));
        let from_start = stream_args(Path::new("x.mkv"), 0.0, &plan(Mode::Remux, None));
        assert!(!from_start.iter().any(|x| x == "-ss"));
    }

    #[test]
    fn probe_json_skips_cover_pictures() {
        let v = json!({
            "streams": [
                { "codec_type": "video", "codec_name": "mjpeg", "disposition": { "attached_pic": 1 } },
                { "codec_type": "video", "codec_name": "h264", "height": 720, "pix_fmt": "yuv420p", "disposition": { "attached_pic": 0 } },
                { "codec_type": "audio", "codec_name": "aac" }
            ],
            "format": { "duration": "6853.21", "format_name": "mov,mp4,m4a,3gp,3g2,mj2" }
        });
        let got = parse_probe(&v).unwrap();
        let want = Probe {
            duration: Some(6853.21),
            video: Some("h264".into()),
            audio: Some("aac".into()),
            height: Some(720),
            pix_fmt: Some("yuv420p".into()),
        };
        assert_eq!(got, want);
    }

    #[test]
    fn thumbnails_come_from_past_the_titles() {
        assert_eq!(thumb_time(Some(6000.0)), 90.0);
        assert_eq!(thumb_time(Some(300.0)), 30.0);
        assert_eq!(thumb_time(Some(9.0)), 3.0);
        assert_eq!(thumb_time(None), 3.0);
    }

    /// A short H.264/AAC clip in MKV, made by ffmpeg itself. None without ffmpeg.
    pub(crate) fn make_clip(dir: &Path) -> Option<PathBuf> {
        let t = tools()?;
        let out = dir.join("clip.mkv");
        let mut cmd = command(&t.ffmpeg);
        cmd.args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=25:duration=3"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=3"])
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", "-y"])
            .arg(&out);
        run_capture(cmd, Duration::from_secs(60))?;
        out.is_file().then_some(out)
    }

    #[test]
    fn ffmpeg_probes_and_thumbnails_a_real_clip() {
        let dir = tempfile::tempdir().unwrap();
        let Some(clip) = make_clip(dir.path()) else {
            eprintln!("ffmpeg not installed: skipped");
            return;
        };
        let t = tools().unwrap();
        let got = probe(t, &clip).unwrap();
        assert_eq!((got.video.as_deref(), got.audio.as_deref(), got.height), (Some("h264"), Some("aac"), Some(240)));
        assert!((got.duration.unwrap() - 3.0).abs() < 0.2);
        assert_eq!(classify(".mkv", Some(&got)), Play::Remux);
        let jpg = thumbnail(t, &clip, thumb_time(got.duration)).unwrap();
        assert!(jpg.starts_with(&[0xFF, 0xD8]));
        // Past the end falls back to the first frame.
        assert!(thumbnail(t, &clip, 500.0).is_some());
    }
}
