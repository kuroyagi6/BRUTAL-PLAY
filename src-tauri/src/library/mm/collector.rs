//! Port of music-metadata's MetadataCollector, reduced to the common tags
//! `extract()` reads (title, artist(s), album, genre, picture, lyrics) but with
//! the same tag priorities, singleton/list rules and the artist ⇄ artists
//! fallback, so multi-value tags resolve exactly as they did in Electron.

use std::collections::HashMap;

use super::util;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TagType {
    Ape,
    Vorbis,
    Id3v24,
    Id3v23,
    Id3v22,
    Exif,
    Asf,
    ITunes,
    Id3v1,
    Artificial,
}

impl TagType {
    /// MetadataCollector's TagPriority (lower wins); 'artificial' is 500.
    fn prio(self) -> u32 {
        match self {
            TagType::Ape => 2,
            TagType::Vorbis => 3,
            TagType::Id3v24 => 4,
            TagType::Id3v23 => 5,
            TagType::Id3v22 => 6,
            TagType::Exif => 7,
            TagType::Asf => 8,
            TagType::ITunes => 9,
            TagType::Id3v1 => 11,
            TagType::Artificial => 500,
        }
    }

    pub fn id3v2(major: u8) -> Option<TagType> {
        match major {
            2 => Some(TagType::Id3v22),
            3 => Some(TagType::Id3v23),
            4 => Some(TagType::Id3v24),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Common {
    Title,
    Artist,
    Artists,
    Album,
    Genre,
    Picture,
    Lyrics,
}

impl Common {
    fn singleton(self) -> bool {
        matches!(self, Common::Title | Common::Artist | Common::Album)
    }
    fn unique(self) -> bool {
        // Pictures are "unique" too, but compared by object identity, so a
        // picture is never a duplicate.
        matches!(self, Common::Title | Common::Artist | Common::Album | Common::Artists | Common::Genre)
    }
}

#[derive(Clone, Debug)]
pub struct Picture {
    pub format: Option<String>,
    pub data: Vec<u8>,
}

/// A native tag value as far as our common fields care.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    /// A JS string.
    Str(String),
    /// A JS number (MP4/ASF integer atoms, ...).
    Num(f64),
    Bool(bool),
    /// `undefined` (a failed decode, an out-of-range genre index, ...).
    Undef,
    /// Anything else (objects, buffers): present but not a string.
    Other,
}

impl Val {
    pub fn s(s: impl Into<String>) -> Val {
        Val::Str(s.into())
    }
    /// JS truthiness.
    pub fn truthy(&self) -> bool {
        match self {
            Val::Str(s) => !s.is_empty(),
            Val::Num(n) => *n != 0.0 && !n.is_nan(),
            Val::Bool(b) => *b,
            Val::Undef => false,
            Val::Other => true,
        }
    }
    /// `===` as Array#indexOf uses it: NaN and objects never match.
    fn strict_eq(&self, other: &Val) -> bool {
        match (self, other) {
            (Val::Other, _) | (_, Val::Other) => false,
            (a, b) => a == b,
        }
    }
    /// String(v) as Array#join renders it (undefined → "").
    fn join_str(&self) -> String {
        match self {
            Val::Str(s) => s.clone(),
            Val::Num(n) => util::js_number_string(*n),
            Val::Bool(b) => b.to_string(),
            Val::Undef => String::new(),
            Val::Other => "[object Object]".into(),
        }
    }
    /// `'' + v` (string concatenation renders undefined as "undefined").
    fn concat_str(&self) -> String {
        match self {
            Val::Undef => "undefined".into(),
            v => v.join_str(),
        }
    }
}

/// What a native tag carried: a plain value or a picture.
#[derive(Clone, Debug)]
pub enum TagVal {
    V(Val),
    Pic(Picture),
}

impl From<Val> for TagVal {
    fn from(v: Val) -> Self {
        TagVal::V(v)
    }
}

#[derive(Default, Debug)]
pub struct Format {
    pub codec: Option<String>,
    pub bitrate: Option<f64>,
    pub sample_rate: Option<f64>,
    pub duration: Option<f64>,
    pub codec_profile: Option<String>,
}

#[derive(Default)]
pub struct Collector {
    pub title: Option<Val>,
    pub artist: Option<Val>,
    pub album: Option<Val>,
    pub artists: Option<Vec<Val>>,
    pub genre: Option<Vec<Val>>,
    pub picture: Option<Vec<Picture>>,
    pub lyrics: Option<Vec<Val>>,
    origin: HashMap<Common, u32>,
    pub format: Format,
    /// `native.hasOwnProperty('ID3v1')`
    pub has_id3v1: bool,
}

fn eq_ci(a: &str, b: &str) -> bool {
    a.to_uppercase() == b
}

/// The tag mappers, restricted to native ids that land in our fields.
/// ID3v2, iTunes and APEv2 mappers are case-insensitive; the rest are not.
pub fn map_common(tt: TagType, id: &str) -> Option<Common> {
    use Common::*;
    let ci = |keys: &[(&str, Common)]| keys.iter().find(|(k, _)| eq_ci(id, k)).map(|(_, c)| *c);
    let cs = |keys: &[(&str, Common)]| keys.iter().find(|(k, _)| id == *k).map(|(_, c)| *c);
    match tt {
        TagType::Id3v24 | TagType::Id3v23 => ci(&[
            ("TIT2", Title),
            ("TPE1", Artist),
            ("TXXX:ARTISTS", Artists),
            ("TALB", Album),
            ("TCON", Genre),
            ("APIC", Picture),
            ("USLT:DESCRIPTION", Lyrics),
            ("SYLT", Lyrics),
            ("TXXX:DISCOGS_ARTISTS", Artists),
            ("TXXX:DISCOGS_ARTIST_NAME", Artists),
            ("TXXX:STYLE", Genre),
        ]),
        TagType::Id3v22 => ci(&[("TT2", Title), ("TP1", Artist), ("TAL", Album), ("TCO", Genre), ("PIC", Picture)]),
        TagType::ITunes => ci(&[
            ("©NAM", Title),
            ("©ART", Artist),
            ("©ALB", Album),
            ("©GEN", Genre),
            ("COVR", Picture),
            ("©LYR", Lyrics),
            ("GNRE", Genre),
            ("----:COM.APPLE.ITUNES:ARTISTS", Artists),
        ]),
        TagType::Vorbis => cs(&[
            ("TITLE", Title),
            ("ARTIST", Artist),
            ("ARTISTS", Artists),
            ("ALBUM", Album),
            ("GENRE", Genre),
            ("METADATA_BLOCK_PICTURE", Picture),
            ("LYRICS", Lyrics),
            ("DISCOGS_ARTISTS", Artists),
            ("DISCOGS_ARTIST_NAME", Artists),
            ("STYLE", Genre),
        ]),
        TagType::Ape => ci(&[
            ("TITLE", Title),
            ("ARTIST", Artist),
            ("ARTISTS", Artists),
            ("ALBUM", Album),
            ("GENRE", Genre),
            ("COVER ART (FRONT)", Picture),
            ("COVER ART (BACK)", Picture),
            ("LYRICS", Lyrics),
        ]),
        TagType::Asf => cs(&[
            ("Title", Title),
            ("Author", Artist),
            ("WM/AlbumTitle", Album),
            ("WM/Genre", Genre),
            ("WM/Lyrics", Lyrics),
            ("WM/ARTISTS", Artists),
            ("WM/Picture", Picture),
        ]),
        TagType::Exif => cs(&[
            ("IART", Artist),
            ("INAM", Title),
            ("TITL", Title),
            ("IPRD", Album),
            ("GNRE", Genre),
            ("IGNR", Genre),
            ("IRPD", Album),
        ]),
        TagType::Id3v1 => cs(&[("title", Title), ("artist", Artist), ("album", Album), ("genre", Genre)]),
        TagType::Artificial => None,
    }
}

/// joinArtists from MetadataCollector.
fn join_artists(a: &[Val]) -> String {
    if a.len() > 2 {
        let head: Vec<String> = a[..a.len() - 1].iter().map(Val::join_str).collect();
        format!("{} & {}", head.join(", "), a[a.len() - 1].concat_str())
    } else {
        a.iter().map(Val::join_str).collect::<Vec<_>>().join(" & ")
    }
}

impl Collector {
    /// `genre && genre.length > 0 ? genre.join(', ') : undefined`
    pub fn genre_joined(&self) -> Option<String> {
        let g = self.genre.as_ref().filter(|g| !g.is_empty())?;
        Some(g.iter().map(Val::join_str).collect::<Vec<_>>().join(", "))
    }

    pub fn set_format_codec(&mut self, c: impl Into<String>) {
        self.format.codec = Some(c.into());
    }

    /// metadata.addTag(tagType, id, value).
    pub fn add_tag(&mut self, tt: TagType, id: &str, value: TagVal) {
        if tt == TagType::Id3v1 {
            self.has_id3v1 = true;
        }
        if let Some(c) = map_common(tt, id) {
            self.post_map(tt, c, value);
        }
    }

    fn post_map(&mut self, tt: TagType, id: Common, value: TagVal) {
        match id {
            Common::Artist => {
                if self.origin.get(&Common::Artist) == Some(&tt.prio()) {
                    // A second artist value from the same tag: treat as artists.
                    return self.post_map(TagType::Artificial, Common::Artists, value);
                }
                if self.artists.is_none() {
                    self.set_generic(TagType::Artificial, Common::Artists, value.clone());
                }
            }
            Common::Artists => {
                let artist_truthy = self.artist.as_ref().is_some_and(Val::truthy);
                if !artist_truthy || self.origin.get(&Common::Artist) == Some(&TagType::Artificial.prio()) {
                    if let TagVal::V(v) = &value {
                        let known = self.artists.as_ref().is_some_and(|a| a.iter().any(|x| x.strict_eq(v)));
                        if self.artists.is_none() || !known {
                            let mut list = self.artists.clone().unwrap_or_default();
                            list.push(v.clone());
                            let joined = join_artists(&list);
                            self.set_generic(TagType::Artificial, Common::Artist, TagVal::V(Val::Str(joined)));
                        }
                    }
                }
            }
            Common::Picture => {
                if let TagVal::Pic(p) = value {
                    if let Some(p) = post_fix_picture(p) {
                        self.set_generic(tt, Common::Picture, TagVal::Pic(p));
                    }
                }
                return;
            }
            _ => {}
        }
        self.set_generic(tt, id, value);
    }

    fn set_generic(&mut self, tt: TagType, id: Common, value: TagVal) {
        let prio0 = self.origin.get(&id).copied().unwrap_or(1000);
        let prio1 = tt.prio();
        if id.singleton() {
            if prio1 > prio0 {
                return;
            }
            let v = match value {
                TagVal::V(v) => v,
                TagVal::Pic(_) => Val::Other,
            };
            match id {
                Common::Title => self.title = Some(v),
                Common::Artist => self.artist = Some(v),
                _ => self.album = Some(v),
            }
            self.origin.insert(id, prio1);
            return;
        }
        if prio1 > prio0 {
            return;
        }
        let replace = prio1 < prio0;
        if replace {
            self.origin.insert(id, prio1);
        }
        match (id, value) {
            (Common::Picture, TagVal::Pic(p)) => {
                if replace || self.picture.is_none() {
                    self.picture = Some(vec![p]);
                } else if let Some(l) = self.picture.as_mut() {
                    l.push(p);
                }
            }
            (Common::Picture, TagVal::V(_)) => {}
            (_, value) => {
                let v = match value {
                    TagVal::V(v) => v,
                    TagVal::Pic(_) => Val::Other,
                };
                let list = match id {
                    Common::Artists => &mut self.artists,
                    Common::Genre => &mut self.genre,
                    _ => &mut self.lyrics,
                };
                match list {
                    Some(l) if !replace => {
                        if !id.unique() || !l.iter().any(|x| x.strict_eq(&v)) {
                            l.push(v);
                        }
                    }
                    _ => *list = Some(vec![v]),
                }
            }
        }
    }
}

/// MetadataCollector.postFixPicture.
fn post_fix_picture(mut p: Picture) -> Option<Picture> {
    if p.data.is_empty() {
        return None;
    }
    let fmt = match p.format.take().filter(|f| !f.is_empty()) {
        Some(f) => f,
        None => util::sniff_image(&p.data)?.to_string(),
    };
    let fmt = fmt.to_lowercase();
    p.format = Some(if fmt == "image/jpg" { "image/jpeg".to_string() } else { fmt });
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> TagVal {
        TagVal::V(Val::s(x))
    }

    #[test]
    fn second_artist_from_same_tag_becomes_artists() {
        let mut c = Collector::default();
        c.add_tag(TagType::Id3v23, "TPE1", s("AC"));
        c.add_tag(TagType::Id3v23, "TPE1", s("DC"));
        assert_eq!(c.artist, Some(Val::s("AC")));
        assert_eq!(c.artists, Some(vec![Val::s("AC"), Val::s("DC")]));
    }

    #[test]
    fn artists_only_are_joined() {
        let mut c = Collector::default();
        for a in ["A", "B", "C"] {
            c.add_tag(TagType::Vorbis, "ARTISTS", s(a));
        }
        assert_eq!(c.artist, Some(Val::s("A, B & C")));
        // A later real ARTIST wins over the artificial join.
        c.add_tag(TagType::Vorbis, "ARTIST", s("Real"));
        assert_eq!(c.artist, Some(Val::s("Real")));
    }

    #[test]
    fn priority_and_lists() {
        let mut c = Collector::default();
        c.add_tag(TagType::Id3v1, "title", s("v1"));
        c.add_tag(TagType::Id3v23, "TIT2", s("v2"));
        c.add_tag(TagType::Id3v1, "title", s("late v1"));
        assert_eq!(c.title, Some(Val::s("v2")));
        c.add_tag(TagType::Vorbis, "GENRE", s("Dup"));
        c.add_tag(TagType::Vorbis, "GENRE", s("Dup"));
        c.add_tag(TagType::Vorbis, "STYLE", s("Sub"));
        assert_eq!(c.genre, Some(vec![Val::s("Dup"), Val::s("Sub")]));
        c.add_tag(TagType::Ape, "Genre", s("Ape"));
        assert_eq!(c.genre, Some(vec![Val::s("Ape")]));
    }

    #[test]
    fn picture_fix_ups() {
        let mut c = Collector::default();
        let png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0];
        c.add_tag(TagType::Id3v24, "APIC", TagVal::Pic(Picture { format: None, data: png }));
        c.add_tag(TagType::Id3v24, "APIC", TagVal::Pic(Picture { format: Some("IMAGE/JPG".into()), data: vec![1] }));
        c.add_tag(TagType::Id3v24, "APIC", TagVal::Pic(Picture { format: Some("x".into()), data: vec![] }));
        let p = c.picture.unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].format.as_deref(), Some("image/png"));
        assert_eq!(p[1].format.as_deref(), Some("image/jpeg"));
    }
}
