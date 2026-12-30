//! The tag editor's file side: read every editable tag from a music file, and
//! write edits back into it, through lofty (FLAC Vorbis comments, ID3v2, MP4
//! atoms, APE, ...).
//!
//! Deliberately separate from library::mm, the exact music-metadata port the
//! importer uses: that one must keep matching the old Electron output, while
//! this one only has to round-trip what the editor shows. Nothing here runs
//! unless the user opens the editor or saves.

use std::path::Path;

use base64::Engine;
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::paths::resolve_existing_path;

#[derive(Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TagCover {
    pub mime: String,
    /// Base64 image bytes.
    pub data: String,
}

#[derive(Serialize, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TagData {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    pub lyrics: Option<String>,
    /// iTunes advisory: true = explicit, false = clean, none = unmarked.
    pub explicit: Option<bool>,
    pub cover: Option<TagCover>,
    /// Which tag format the edits go into (e.g. "VorbisComments", "Id3v2").
    pub tag_type: String,
}

/// One edit. Every field is three-way: missing = leave alone, `null` or "" =
/// remove, a value = set. Numbers arrive as JSON numbers (or null).
#[derive(Deserialize, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct TagEdit {
    #[serde(deserialize_with = "present")]
    pub title: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub artist: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub album: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub album_artist: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub year: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub track: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub track_total: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub disc: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub disc_total: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub genre: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub composer: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub lyrics: Option<Value>,
    #[serde(deserialize_with = "present")]
    pub explicit: Option<Value>,
    /// `null` removes the front cover; `{ mime, data }` (base64) replaces it.
    #[serde(deserialize_with = "present")]
    pub cover: Option<Value>,
}

/// A field that is present (even as `null`) becomes `Some(..)`; only a missing
/// field stays `None` (via `default`). Plain `Option` would read `null` as
/// missing, and "remove this tag" would silently mean "leave it".
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}

fn s(v: Option<std::borrow::Cow<'_, str>>) -> Option<String> {
    v.map(|c| c.trim().to_string()).filter(|c| !c.is_empty())
}

fn year_of(tag: &Tag) -> Option<u32> {
    // `Accessor::year` reads the year field; fall back to the leading digits of
    // a full date ("2017-09-01") for formats that only keep RecordingDate.
    tag.year().or_else(|| {
        [ItemKey::RecordingDate, ItemKey::Year, ItemKey::OriginalReleaseDate]
            .iter()
            .find_map(|k| tag.get_string(k))
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse().ok())
    })
}

/// Vorbis comments (FLAC/Ogg) have no standard advisory field, so it goes in a
/// free-form ITUNESADVISORY comment: the name the importer already recognises
/// (src/library/explicit.ts).
fn custom_advisory() -> ItemKey {
    ItemKey::Unknown("ITUNESADVISORY".into())
}

fn advisory(tag: &Tag) -> Option<&str> {
    tag.get_string(&ItemKey::ParentalAdvisory).or_else(|| tag.get_string(&custom_advisory()))
}

fn set_advisory(tag: &mut Tag, v: &str) {
    if !tag.insert_text(ItemKey::ParentalAdvisory, v.into()) {
        // `insert` refuses keys the format doesn't define; Vorbis comments take
        // any field name, so add it as-is (replacing an earlier one).
        tag.remove_key(&custom_advisory());
        tag.insert_unchecked(TagItem::new(custom_advisory(), ItemValue::Text(v.into())));
    }
}

/// Read the file's primary tag (or the first one it has). The cover's bytes
/// only come along when asked: an album's worth of them is megabytes of IPC.
pub fn read(path: &Path, with_cover: bool) -> Result<TagData, String> {
    let tagged = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let tag_type = tagged.primary_tag_type();
    let mut out = TagData { tag_type: format!("{tag_type:?}"), ..Default::default() };
    let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) else {
        return Ok(out);
    };
    out.title = s(tag.title());
    out.artist = s(tag.artist());
    out.album = s(tag.album());
    out.album_artist = tag.get_string(&ItemKey::AlbumArtist).map(str::trim).filter(|x| !x.is_empty()).map(String::from);
    out.year = year_of(tag);
    out.track = tag.track();
    out.track_total = tag.track_total();
    out.disc = tag.disk();
    out.disc_total = tag.disk_total();
    out.genre = s(tag.genre());
    out.composer = tag.get_string(&ItemKey::Composer).map(str::trim).filter(|x| !x.is_empty()).map(String::from);
    out.lyrics = tag.get_string(&ItemKey::Lyrics).map(str::to_string).filter(|x| !x.trim().is_empty());
    out.explicit = advisory(tag).and_then(|v| match v.trim() {
        "1" | "4" => Some(true),
        "2" => Some(false),
        _ => None,
    });
    if !with_cover {
        return Ok(out);
    }
    let pic = tag
        .pictures()
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| tag.pictures().first());
    out.cover = pic.map(|p| TagCover {
        mime: p.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| "image/jpeg".into()),
        data: base64::engine::general_purpose::STANDARD.encode(p.data()),
    });
    Ok(out)
}

enum Change<T> {
    Keep,
    Remove,
    Set(T),
}

fn text(v: &Option<Value>) -> Change<String> {
    match v {
        None => Change::Keep,
        Some(Value::Null) => Change::Remove,
        Some(Value::String(x)) if x.trim().is_empty() => Change::Remove,
        Some(Value::String(x)) => Change::Set(x.trim().to_string()),
        Some(other) => Change::Set(other.to_string()),
    }
}

fn number(v: &Option<Value>) -> Result<Change<u32>, String> {
    Ok(match v {
        None => Change::Keep,
        Some(Value::Null) => Change::Remove,
        Some(Value::String(x)) if x.trim().is_empty() => Change::Remove,
        Some(Value::Number(n)) => Change::Set(n.as_u64().filter(|n| *n <= u32::MAX as u64).ok_or("Numbers must be whole and positive")? as u32),
        Some(Value::String(x)) => Change::Set(x.trim().parse().map_err(|_| format!("Not a number: {x}"))?),
        Some(_) => return Err("Numbers must be whole and positive".into()),
    })
}

fn apply_text(tag: &mut Tag, key: ItemKey, c: Change<String>) {
    match c {
        Change::Keep => {}
        Change::Remove => tag.remove_key(&key),
        Change::Set(v) => {
            tag.insert_text(key, v);
        }
    }
}

/// Apply an edit to a tag (pure: no file access), so it's unit-testable.
pub fn apply(tag: &mut Tag, e: &TagEdit) -> Result<(), String> {
    match text(&e.title) {
        Change::Keep => {}
        Change::Remove => tag.remove_title(),
        Change::Set(v) => tag.set_title(v),
    }
    match text(&e.artist) {
        Change::Keep => {}
        Change::Remove => tag.remove_artist(),
        Change::Set(v) => tag.set_artist(v),
    }
    match text(&e.album) {
        Change::Keep => {}
        Change::Remove => tag.remove_album(),
        Change::Set(v) => tag.set_album(v),
    }
    match text(&e.genre) {
        Change::Keep => {}
        Change::Remove => tag.remove_genre(),
        Change::Set(v) => tag.set_genre(v),
    }
    apply_text(tag, ItemKey::AlbumArtist, text(&e.album_artist));
    apply_text(tag, ItemKey::Composer, text(&e.composer));
    apply_text(tag, ItemKey::Lyrics, text(&e.lyrics));
    match number(&e.year)? {
        Change::Keep => {}
        Change::Remove => {
            tag.remove_year();
            tag.remove_key(&ItemKey::RecordingDate);
        }
        Change::Set(y) => {
            tag.remove_key(&ItemKey::RecordingDate);
            tag.set_year(y);
        }
    }
    match number(&e.track)? {
        Change::Keep => {}
        Change::Remove => tag.remove_track(),
        Change::Set(n) => tag.set_track(n),
    }
    match number(&e.track_total)? {
        Change::Keep => {}
        Change::Remove => tag.remove_track_total(),
        Change::Set(n) => tag.set_track_total(n),
    }
    match number(&e.disc)? {
        Change::Keep => {}
        Change::Remove => tag.remove_disk(),
        Change::Set(n) => tag.set_disk(n),
    }
    match number(&e.disc_total)? {
        Change::Keep => {}
        Change::Remove => tag.remove_disk_total(),
        Change::Set(n) => tag.set_disk_total(n),
    }
    match &e.explicit {
        None => {}
        Some(Value::Bool(b)) => set_advisory(tag, if *b { "1" } else { "2" }),
        Some(_) => {
            tag.remove_key(&ItemKey::ParentalAdvisory);
            tag.remove_key(&custom_advisory());
        }
    }
    match &e.cover {
        None => {}
        Some(Value::Null) => tag.remove_picture_type(PictureType::CoverFront),
        Some(Value::Object(o)) => {
            let data = o
                .get("data")
                .and_then(Value::as_str)
                .ok_or("Cover has no data")
                .and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).map_err(|_| "Cover data isn't valid base64"))?;
            let mime = match o.get("mime").and_then(Value::as_str).unwrap_or("") {
                "image/png" => MimeType::Png,
                "image/jpeg" | "image/jpg" => MimeType::Jpeg,
                "image/gif" => MimeType::Gif,
                "image/bmp" => MimeType::Bmp,
                _ if data.starts_with(&[0x89, b'P', b'N', b'G']) => MimeType::Png,
                _ => MimeType::Jpeg,
            };
            tag.remove_picture_type(PictureType::CoverFront);
            tag.push_picture(Picture::new_unchecked(PictureType::CoverFront, Some(mime), None, data));
        }
        Some(_) => return Err("Cover must be null or { mime, data }".into()),
    }
    Ok(())
}

/// Write an edit into the file's primary tag, creating the tag if the file has none.
pub fn write(path: &Path, e: &TagEdit) -> Result<(), String> {
    let mut tagged = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let ty = tagged.primary_tag_type();
    if tagged.tag(ty).is_none() {
        tagged.insert_tag(Tag::new(ty));
    }
    let tag = tagged.tag_mut(ty).ok_or("Couldn't create a tag in this file")?;
    apply(tag, e)?;
    tagged
        .save_to_path(path, WriteOptions::default())
        .map_err(|err| match err.kind() {
            lofty::error::ErrorKind::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
                "The file is read-only or in use".to_string()
            }
            _ => err.to_string(),
        })
}

#[tauri::command]
pub async fn read_tags(path: String, with_cover: Option<bool>) -> Result<TagData, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = resolve_existing_path(&path).ok_or_else(|| format!("File not found: {path}"))?;
        read(&p, with_cover.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn write_tags(path: String, edit: TagEdit) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = resolve_existing_path(&path).ok_or_else(|| format!("File not found: {path}"))?;
        write(&p, &edit)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Hosts a found cover may be downloaded from: Apple's and Deezer's image CDNs.
pub fn cover_host_allowed(raw: &str) -> bool {
    let Ok(u) = url::Url::parse(raw) else { return false };
    let host = u.host_str().unwrap_or("");
    u.scheme() == "https"
        && (host.ends_with(".mzstatic.com") || host.ends_with(".dzcdn.net"))
}

const COVER_MAX_BYTES: usize = 15 * 1024 * 1024;

/// Download a cover the auto-fetch found, as raw bytes (the webview can't: no
/// CORS on these CDNs). Only the two image hosts above, only images, 15 MB cap.
#[tauri::command]
pub async fn fetch_cover(url: String) -> Result<tauri::ipc::Response, String> {
    if !cover_host_allowed(&url) {
        return Err(format!("Host not allowed: {url}"));
    }
    let res = reqwest::Client::new()
        .get(&url)
        .header(reqwest::header::USER_AGENT, crate::net::http_get::USER_AGENT)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| "Couldn't download the cover".to_string())?;
    if !res.status().is_success() {
        return Err(format!("HTTP {}", res.status().as_u16()));
    }
    let is_image = res
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("image/"));
    if !is_image {
        return Err("Not an image".into());
    }
    let bytes = res.bytes().await.map_err(|_| "Couldn't download the cover".to_string())?;
    if bytes.len() > COVER_MAX_BYTES {
        return Err("Cover is too large".into());
    }
    Ok(tauri::ipc::Response::new(bytes.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lofty::tag::TagType;
    use serde_json::json;

    fn edit(v: Value) -> TagEdit {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn sets_keeps_and_removes() {
        let mut t = Tag::new(TagType::VorbisComments);
        t.set_title("Old".into());
        t.set_genre("Pop".into());
        apply(&mut t, &edit(json!({ "title": "New", "album": "LP", "year": 2017, "track": "3", "trackTotal": 12, "genre": null, "albumArtist": "Miguel" }))).unwrap();
        assert_eq!(t.title().as_deref(), Some("New"));
        assert_eq!(t.album().as_deref(), Some("LP"));
        assert_eq!(t.genre(), None);
        assert_eq!(year_of(&t), Some(2017));
        assert_eq!((t.track(), t.track_total()), (Some(3), Some(12)));
        assert_eq!(t.get_string(&ItemKey::AlbumArtist), Some("Miguel"));
        // Missing fields are left alone.
        apply(&mut t, &edit(json!({ "artist": "A" }))).unwrap();
        assert_eq!(t.title().as_deref(), Some("New"));
        // Empty string removes.
        apply(&mut t, &edit(json!({ "album": "  " }))).unwrap();
        assert_eq!(t.album(), None);
    }

    #[test]
    fn cover_and_advisory() {
        let mut t = Tag::new(TagType::Id3v2);
        let png = base64::engine::general_purpose::STANDARD.encode([0x89, b'P', b'N', b'G', 0, 0]);
        apply(&mut t, &edit(json!({ "cover": { "mime": "image/png", "data": png }, "explicit": true }))).unwrap();
        assert_eq!(t.pictures().len(), 1);
        assert_eq!(t.pictures()[0].mime_type(), Some(&MimeType::Png));
        assert_eq!(advisory(&t), Some("1"));
        apply(&mut t, &edit(json!({ "cover": null, "explicit": null }))).unwrap();
        assert!(t.pictures().is_empty());
        assert_eq!(advisory(&t), None);
        // FLAC/Ogg: no standard field, so the free-form name is used.
        let mut v = Tag::new(TagType::VorbisComments);
        apply(&mut v, &edit(json!({ "explicit": false }))).unwrap();
        assert_eq!(advisory(&v), Some("2"));
    }

    #[test]
    fn cover_hosts() {
        assert!(cover_host_allowed("https://is1-ssl.mzstatic.com/image/thumb/x/1000x1000bb.jpg"));
        assert!(cover_host_allowed("https://e-cdns-images.dzcdn.net/images/cover/x/1000x1000.jpg"));
        assert!(!cover_host_allowed("http://is1-ssl.mzstatic.com/x.jpg"));
        assert!(!cover_host_allowed("https://mzstatic.com.evil.example/x.jpg"));
        assert!(!cover_host_allowed("https://evil.example/?h=.dzcdn.net"));
    }

    #[test]
    fn bad_numbers_are_refused() {
        let mut t = Tag::new(TagType::VorbisComments);
        assert!(apply(&mut t, &edit(json!({ "year": "soon" }))).is_err());
        assert!(apply(&mut t, &edit(json!({ "track": -1 }))).is_err());
    }
}

/// Round-trip on a real file: `BRUTAL_TAG_TEST_FILE=<copy of a song> cargo test
/// --lib tags::real -- --ignored`. Never point it at a file you care about.
#[cfg(test)]
mod real {
    use super::*;
    use serde_json::json;

    #[test]
    #[ignore]
    fn round_trip_on_a_copy() {
        let Ok(p) = std::env::var("BRUTAL_TAG_TEST_FILE") else { return };
        let p = Path::new(&p);
        let before = lofty::read_from_path(p).unwrap().properties().duration();
        let png = base64::engine::general_purpose::STANDARD.encode([0x89, b'P', b'N', b'G', 1, 2, 3]);
        let e: TagEdit = serde_json::from_value(json!({
            "title": "Edited Title", "albumArtist": "AA", "year": 1999, "track": 4, "trackTotal": 9,
            "disc": 1, "composer": "Comp", "explicit": false, "cover": { "mime": "image/png", "data": png }
        }))
        .unwrap();
        write(p, &e).unwrap();
        let r = read(p, true).unwrap();
        assert_eq!(r.title.as_deref(), Some("Edited Title"));
        assert_eq!(r.album_artist.as_deref(), Some("AA"));
        assert_eq!((r.year, r.track, r.track_total, r.disc), (Some(1999), Some(4), Some(9), Some(1)));
        assert_eq!(r.composer.as_deref(), Some("Comp"));
        assert_eq!(r.explicit, Some(false));
        assert_eq!(r.cover.as_ref().map(|c| c.mime.as_str()), Some("image/png"));
        let after = lofty::read_from_path(p).unwrap().properties().duration();
        assert_eq!(before, after, "audio length changed");
        println!("tag type {} ok, duration {:?}", r.tag_type, after);
    }
}
