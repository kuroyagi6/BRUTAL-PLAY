//! lofty for the formats music-metadata read but this port doesn't (AIFF,
//! APE, WavPack, Musepack, ...). Only reachable through "Add Music Files"
//! with the All Files filter: folder imports collect the eight ported
//! extensions only. Values here follow lofty, not music-metadata (no codec
//! string, lofty's tag precedence).

use std::path::Path;

use lofty::prelude::*;
use lofty::probe::Probe;

use super::collector::{Collector, Picture, TagType, TagVal, Val};

pub fn read(path: &Path) -> Result<Collector, String> {
    let probe = Probe::open(path).map_err(|e| e.to_string())?;
    let probe = probe.guess_file_type().map_err(|e| e.to_string())?;
    let file = probe.read().map_err(|e| e.to_string())?;
    let mut c = Collector::default();
    let props = file.properties();
    let secs = props.duration().as_secs_f64();
    if secs > 0.0 {
        c.format.duration = Some(secs);
    }
    if let Some(kbps) = props.audio_bitrate() {
        c.format.bitrate = Some(kbps as f64 * 1000.0);
    }
    if let Some(sr) = props.sample_rate() {
        c.format.sample_rate = Some(sr as f64);
    }
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        // Artificial priority keeps these as plain values (no artist joining).
        let add = |c: &mut Collector, id: &str, v: TagVal| c.add_tag(TagType::Vorbis, id, v);
        if let Some(t) = tag.title() {
            add(&mut c, "TITLE", TagVal::V(Val::s(t.into_owned())));
        }
        if let Some(a) = tag.artist() {
            add(&mut c, "ARTIST", TagVal::V(Val::s(a.into_owned())));
        }
        if let Some(a) = tag.album() {
            add(&mut c, "ALBUM", TagVal::V(Val::s(a.into_owned())));
        }
        for g in tag.get_strings(&ItemKey::Genre) {
            add(&mut c, "GENRE", TagVal::V(Val::s(g)));
        }
        if let Some(l) = tag.get_string(&ItemKey::Lyrics) {
            add(&mut c, "LYRICS", TagVal::V(Val::s(l)));
        }
        if let Some(p) = tag.pictures().first() {
            let format = p.mime_type().map(|m| m.as_str().to_string());
            add(&mut c, "METADATA_BLOCK_PICTURE", TagVal::Pic(Picture { format, data: p.data().to_vec() }));
        }
    }
    Ok(c)
}
