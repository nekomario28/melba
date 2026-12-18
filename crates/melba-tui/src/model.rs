// Melba playback model: field shapes carried from rmpc's rmpc-mpd types so the
// ported UI reads the same data. Sources folded in (upstream rmpc @
// 3f5bb1e5d47ad16caff0f43960a9319e0d209a58, BSD-3-Clause — licenses/LICENSE-rmpc.txt):
//   commands/{current_song,status,metadata_tag,volume}.rs, queue_position.rs,
//   filter.rs, mpd_client.rs (ValueChange, AlbumArtOrder), commands/idle.rs.
// MPD wire parsing (`FromMpd`), stickers and transport types are not carried.
use std::{borrow::Cow, collections::HashMap, str::FromStr, time::Duration};

use anyhow::anyhow;
use chrono::{DateTime, Utc};
use serde::Serialize;
use strum::Display;

#[derive(Debug, Serialize, PartialEq, Eq, Clone, Ord, PartialOrd)]
#[serde(untagged)]
/// Either a single or multiple tags. Extra care must be taken to never
/// construct the [`MetadataTag::Multiple`] variant with no items as that would
/// make [`MetadataTag::last`] and [`MetadataTag::last_mut`] panic.
pub enum MetadataTag {
    Single(String),
    Multiple(Vec<String>),
}

impl From<String> for MetadataTag {
    fn from(value: String) -> Self {
        MetadataTag::Single(value)
    }
}

impl From<Vec<String>> for MetadataTag {
    fn from(value: Vec<String>) -> Self {
        MetadataTag::Multiple(value)
    }
}

impl From<&str> for MetadataTag {
    fn from(value: &str) -> Self {
        MetadataTag::Single(value.to_owned())
    }
}

#[allow(unused)]
pub trait MetadataTagExt<'s> {
    fn last(&self) -> Option<&str>;
    fn join(&'s self, separator: &str) -> Option<Cow<'s, str>>;
}

impl MetadataTag {
    /// Returns the first tag. If this is a [`MetadataTag::Multiple`] variant.
    /// # Panics
    /// Panics if this is a [`MetadataTag::Multiple`] variant with no items.
    pub fn first(&self) -> &str {
        match self {
            MetadataTag::Single(v) => v.as_str(),
            MetadataTag::Multiple(items) => items
                .first()
                .map(|s| s.as_str())
                .expect("Multiple tags to contain at least one value"),
        }
    }

    /// Returns the last tag. If this is a [`MetadataTag::Multiple`] variant.
    /// # Panics
    /// Panics if this is a [`MetadataTag::Multiple`] variant with no items.
    pub fn last(&self) -> &str {
        match self {
            MetadataTag::Single(v) => v.as_str(),
            MetadataTag::Multiple(items) => items
                .last()
                .map(|s| s.as_str())
                .expect("Multiple tags to contain at least one value"),
        }
    }

    /// Returns the tag at the given index. If this is a
    /// [`MetadataTag::Multiple`] variant.
    /// # Panics
    /// Panics if this is a [`MetadataTag::Multiple`] variant with no items.
    pub fn nth(&self, idx: usize) -> &str {
        match self {
            MetadataTag::Single(v) => v.as_str(),
            MetadataTag::Multiple(items) => if idx >= items.len() {
                items.last()
            } else {
                items.get(idx)
            }
            .map(|s| s.as_str())
            .expect("Multiple tags to contain at least one value"),
        }
    }

    /// Returns the last tag as mutable reference. If this is a
    /// [`MetadataTag::Multiple`] variant.
    /// # Panics
    /// Panics if this is a [`MetadataTag::Multiple`] variant with no items.
    pub fn last_mut(&mut self) -> &mut String {
        match self {
            MetadataTag::Single(v) => v,
            MetadataTag::Multiple(items) => items
                .last_mut()
                .expect("Multiple tags to contain at least one value"),
        }
    }

    pub fn join<'s>(&'s self, separator: &str) -> Cow<'s, str> {
        match self {
            MetadataTag::Single(v) => Cow::Borrowed(v),
            MetadataTag::Multiple(items) => Cow::Owned(items.join(separator)),
        }
    }

    pub fn for_each(&self, mut cb: impl FnMut(&str)) {
        match self {
            MetadataTag::Single(item) => (cb)(item),
            MetadataTag::Multiple(items) => {
                for item in items {
                    (cb)(item);
                }
            }
        }
    }

    pub fn iter(&self) -> MetadataTagIterator<'_> {
        MetadataTagIterator {
            inner: self,
            current: 0,
        }
    }
}

impl<'a> IntoIterator for &'a MetadataTag {
    type IntoIter = MetadataTagIterator<'a>;
    type Item = &'a str;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

pub struct MetadataTagIterator<'a> {
    inner: &'a MetadataTag,
    current: usize,
}

impl<'a> Iterator for MetadataTagIterator<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        let res = match self.inner {
            MetadataTag::Single(item) if self.current == 0 => Some(item.as_str()),
            MetadataTag::Single(_item) => None,
            MetadataTag::Multiple(items) => items.get(self.current).map(|v| v.as_str()),
        };
        self.current += 1;
        res
    }
}

impl<'s> MetadataTagExt<'s> for Option<&'s MetadataTag> {
    fn last(&self) -> Option<&str> {
        self.map(|s| s.last())
    }

    fn join(&'s self, separator: &str) -> Option<Cow<'s, str>> {
        self.map(|s| s.join(separator))
    }
}

pub(crate) fn parse_audio_format(audio: &str) -> (Option<u32>, Option<u32>, Option<u32>) {
    let mut fields = audio.split(':');
    let first = fields.next();
    let second = fields.next();
    let third = fields.next();

    if let Some(multiple) = first.and_then(|v| v.strip_prefix("dsd")) {
        let samplerate = multiple
            .parse::<u32>()
            .ok()
            .and_then(|v| v.checked_mul(44100));
        return (
            samplerate,
            samplerate.map(|_| 1),
            second.and_then(|v| v.parse().ok()),
        );
    }

    let samplerate = first.and_then(|v| v.parse::<u32>().ok());
    let channels = third.and_then(|v| v.parse().ok());
    if second == Some("dsd") {
        return (samplerate.and_then(|v| v.checked_mul(8)), Some(1), channels);
    }

    (samplerate, second.and_then(|v| v.parse().ok()), channels)
}

/// Lyrics for a track; mirrors Melba's GUI type
/// (`crates/melba/src/lyrics.rs:36-49`) exactly. Slice 4 fills it from Apple
/// synced lyrics (`mk.lyrics`) with the LRCLIB fallback.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lyrics {
    pub lines: Vec<LyricLine>,
    /// Every line has a time, so the pane can follow the song.
    pub synced: bool,
    /// The track is known to have no words.
    pub instrumental: bool,
}

/// One lyrics row; `at_ms` is `None` in lyrics that carry no timing
/// (`crates/melba/src/lyrics.rs` `Line`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LyricLine {
    pub at_ms: Option<u32>,
    pub text: String,
}

impl Lyrics {
    /// The line being sung at `position_ms`, or `None` before the first one
    /// starts and for lyrics without timing. Same logic as Melba's
    /// `Lyrics::active_line`.
    pub fn active_line(&self, position_ms: u32) -> Option<usize> {
        if !self.synced {
            return None;
        }
        let started = self
            .lines
            .partition_point(|line| line.at_ms.is_some_and(|at| at <= position_ms));
        started.checked_sub(1)
    }
}

#[derive(Default, Serialize, PartialEq, Eq, Clone)]
pub struct Song {
    pub id: u32,
    pub file: String,
    pub duration: Option<Duration>,
    pub metadata: HashMap<String, MetadataTag>,
    pub last_modified: DateTime<Utc>,
    pub added: Option<DateTime<Utc>>,
}

impl Song {
    pub fn samplerate(&self) -> Option<u32> {
        self.metadata
            .get("format")
            .and_then(|audio| parse_audio_format(audio.first()).0)
    }

    pub fn bits(&self) -> Option<u32> {
        self.metadata
            .get("format")
            .and_then(|audio| parse_audio_format(audio.first()).1)
    }

    pub fn channels(&self) -> Option<u32> {
        self.metadata
            .get("format")
            .and_then(|audio| parse_audio_format(audio.first()).2)
    }
}

impl std::fmt::Debug for Song {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Song {{ file: {}, title: {:?}, artist: {:?}, id: {}, track: {:?} }}",
            self.file,
            self.metadata.get("title"),
            self.metadata.get("artist"),
            self.id,
            self.metadata.get("track")
        )
    }
}

#[derive(Debug, Serialize, Default, Clone)]
pub struct Status {
    /// Melba has no partitions; kept for shape parity, always empty.
    pub partition: String,
    pub volume: Volume,
    /// Melba `Cmd::SetLoop(0/1/2)`; replaces MPD's `repeat: bool` +
    /// `single`/`consume` options, which have no daemon equivalent.
    pub repeat: RepeatMode,
    pub random: bool,
    pub playlist: Option<u32>,
    pub playlistlength: u32,
    pub state: State,
    pub song: Option<usize>,
    pub songid: Option<u32>,
    pub nextsong: Option<u32>,
    pub nextsongid: Option<u32>,
    /// Upcoming playback order from `melbad` (`melba:nextIndices`), including
    /// active shuffle order and "Play next" insertions.
    pub next_indices: Vec<usize>,
    pub elapsed: Duration,
    pub duration: Duration,
    pub bitrate: Option<u32>,
    pub mixrampdb: Option<String>,
    pub mixrampdelay: Option<String>,
    pub audio: Option<String>,
    /// Opened-source format facts reported by the melbad backend
    /// (`melba:codec`/`sink`/`verdict`); `None` from the fixture.
    pub codec: Option<String>,
    pub sink: Option<String>,
    pub verdict: Option<String>,
    pub updating_db: Option<u32>,
    pub error: Option<String>,
    pub lastloadedplaylist: Option<String>,
}

impl Status {
    pub fn samplerate(&self) -> Option<u32> {
        self.audio
            .as_ref()
            .and_then(|audio| parse_audio_format(audio).0)
    }

    pub fn bits(&self) -> Option<u32> {
        self.audio
            .as_ref()
            .and_then(|audio| parse_audio_format(audio).1)
    }

    pub fn channels(&self) -> Option<u32> {
        self.audio
            .as_ref()
            .and_then(|audio| parse_audio_format(audio).2)
    }

    /// The GUI's stream-quality line (`crates/melba/src/player.rs`
    /// `StreamQuality::label`): codec word plus kHz, ALAC bit depth, then the
    /// daemon's sink and verdict; `None` when codec or rate do not label.
    pub fn quality_label(&self) -> Option<String> {
        let codec = match self.codec.as_deref() {
            Some("alac") => "ALAC · LOSSLESS",
            Some("mp4a") | Some("aac") => "AAC",
            _ => return None,
        };
        let rate = self.samplerate().filter(|&rate| rate != 0)? as f64 / 1000.0;
        // AAC is lossy: its decoder's PCM precision is not an encoded depth.
        let depth = if self.codec.as_deref() == Some("alac")
            && let Some(bits) = self.bits().filter(|&bits| bits > 0)
        {
            format!(" · {bits}-bit")
        } else {
            String::new()
        };
        let mut label = format!("{codec}{depth} · {rate} kHz");
        for extra in [&self.sink, &self.verdict] {
            if let Some(text) = extra.as_deref().filter(|text| !text.is_empty()) {
                label.push_str(" · ");
                label.push_str(text);
            }
        }
        Some(label)
    }
}

#[derive(Debug, Serialize, Default, PartialEq, Eq, Clone, Copy)]
pub enum State {
    Play,
    #[default]
    Stop,
    Pause,
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                State::Play => "Playing",
                State::Stop => "Stopped",
                State::Pause => "Paused",
            }
        )
    }
}

/// Melba loop/repeat modes (`Cmd::SetLoop(0/1/2)`); replaces MPD's
/// `repeat`/`single`/`consume` option booleans.
#[derive(
    Debug, Serialize, strum::EnumString, strum::Display, PartialEq, Eq, Default, Clone, Copy,
)]
pub enum RepeatMode {
    #[default]
    #[strum(serialize = "Off")]
    Off,
    #[strum(serialize = "All")]
    All,
    #[strum(serialize = "One")]
    One,
}

impl RepeatMode {
    /// Off -> All -> One -> Off, matching the Apple Music repeat control.
    pub fn cycle(self) -> Self {
        match self {
            RepeatMode::Off => RepeatMode::All,
            RepeatMode::All => RepeatMode::One,
            RepeatMode::One => RepeatMode::Off,
        }
    }
}

/// Summary of an Apple Music library playlist for pickers/modals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSummary {
    pub id: String,
    pub name: String,
    /// Whether Apple Music allows editing tracks in this playlist (`attributes.canEdit`).
    pub can_edit: bool,
    /// Optional curator / owner display name (`attributes.curatorName`).
    pub curator: Option<String>,
}

#[derive(Debug, Serialize, Default, PartialEq, derive_more::AsRef, Clone, Copy)]
pub struct Volume(u32);

impl Bound<u32> for Volume {
    fn value(&self) -> &u32 {
        &self.0
    }

    fn set_value(&mut self, value: u32) -> &Self {
        self.0 = value.clamp(0, 100);
        self
    }

    fn inc(&mut self) -> &Self {
        if self.0 < 100 {
            self.0 += 1;
        }
        self
    }

    fn inc_by(&mut self, step: u32) -> &Self {
        self.0 = self.0.saturating_add(step).min(100);
        self
    }

    fn dec(&mut self) -> &Self {
        if self.0 > 0 {
            self.0 -= 1;
        }
        self
    }

    fn dec_by(&mut self, step: u32) -> &Self {
        self.0 = self.0.saturating_sub(step);
        self
    }
}

impl Volume {
    pub fn new(value: u32) -> Self {
        Self(value.clamp(0, 100))
    }
}

pub trait Bound<T> {
    fn value(&self) -> &T;
    fn set_value(&mut self, value: T) -> &Self;
    fn inc(&mut self) -> &Self;
    fn inc_by(&mut self, step: T) -> &Self;
    fn dec(&mut self) -> &Self;
    fn dec_by(&mut self, step: T) -> &Self;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueuePosition {
    /// relative to the currently playing song; e.g. +0 moves to right after the
    /// current song
    RelativeAdd(usize),
    /// relative to the currently playing song; e.g. -0 moves to right before
    /// the current song
    RelativeSub(usize),
    Absolute(usize),
}

impl FromStr for QueuePosition {
    type Err = anyhow::Error;

    fn from_str(v: &str) -> anyhow::Result<Self> {
        let f = v
            .chars()
            .nth(0)
            .ok_or(anyhow!("Invalid (empty) position string: '{v}'"))?;
        Ok(match f {
            '+' => QueuePosition::RelativeAdd(parse_subsequent(v)?),
            '-' => QueuePosition::RelativeSub(parse_subsequent(v)?),
            _ => Self::Absolute(v.parse()?),
        })
    }
}

fn parse_subsequent(v: &str) -> anyhow::Result<usize> {
    Ok(v.get(1..)
        .ok_or(anyhow!(
            "Invalid position string: '{v}'. Please add a number."
        ))?
        .parse()?)
}

#[derive(Debug)]
pub enum ValueChange {
    Increase(u32),
    Decrease(u32),
    Set(u32),
}

impl FromStr for ValueChange {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            v if v.starts_with('-') => {
                Ok(ValueChange::Decrease(v.trim_start_matches('-').parse()?))
            }
            v if v.starts_with('+') => {
                Ok(ValueChange::Increase(v.trim_start_matches('+').parse()?))
            }
            v => Ok(ValueChange::Set(v.parse()?)),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Display)]
#[strum(serialize_all = "lowercase")]
#[allow(unused)]
pub enum Tag {
    Any,
    Artist,
    AlbumArtist,
    Album,
    Title,
    File,
    Genre,
    #[strum(serialize = "{0}")]
    Custom(String),
}

impl From<String> for Tag {
    fn from(value: String) -> Self {
        Self::Custom(value)
    }
}

/// Backend state-change event; same variant set as MPD's idle events the
/// ported panes match on. Melba maps D-Bus property signals onto these in the
/// `Melbad` backend; the fixture emits them synthetically.
#[derive(Debug, Clone, Copy, strum::Display, Eq, Hash, PartialEq, enum_map::Enum)]
#[strum(serialize_all = "snake_case")]
pub enum BackendEvent {
    Player,
    Mixer,
    Playlist,
    Options,
    Database,
    StoredPlaylist,
}

/// Item to enqueue; shape adapted from upstream `mpd_client_ext::Enqueue` to
/// Apple Music identifiers: a song uri, a library album id or a library
/// playlist id. Albums/playlists resolve to songs on the backend thread via
/// `album_songs`/`playlist_songs`. Upstream's `Directory`/`Find` (filesystem /
/// tag-filter enqueue) have no Apple Music equivalent.
#[derive(Debug, Clone)]
pub enum Enqueue {
    Song {
        uri: String,
    },
    Album {
        id: String,
    },
    Playlist {
        id: String,
    },
    /// A library artist: resolves to that artist's library albums and then
    /// their songs on the backend thread.
    Artist {
        id: String,
    },
}

/// Item to delete; counterpart of upstream `mpd_client_ext::MpdDelete`,
/// adapted to library playlists (songs leave a playlist by uri, not by MPD
/// position range).
#[derive(Debug, Clone)]
pub enum Delete {
    Playlist {
        id: String,
    },
    PlaylistItems {
        playlist_id: String,
        uris: Vec<String>,
    },
}

/// A library or catalog artist (`/me/library/artists` or catalog artist).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistSummary {
    pub id: String,
    pub name: String,
    /// Catalog artist id when known (resolved from `relationships.catalog` for `r.` library ids).
    pub catalog_id: Option<String>,
}

/// A library or catalog album (`/me/library/albums` or catalog album).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumSummary {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub year: Option<u16>,
    pub track_count: usize,
    /// Catalog album id when known (resolved from `relationships.catalog` for `l.` library ids).
    pub catalog_id: Option<String>,
    /// Optional discography kind badge (`"Single"`, `"Live"`, `"Compilation"`).
    pub release_kind: Option<String>,
}

/// Search scope: Apple Music catalog vs the user's library (worker `Search`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    Catalog,
    Library,
}

/// What kind of results a search returns (the Search pane's selector).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchKind {
    All,
    Songs,
    Albums,
    Artists,
    Playlists,
}

/// Search results grouped by kind (`Backend::search`, worker `Search`).
#[derive(Debug, Default)]
pub struct SearchResults {
    pub songs: Vec<Song>,
    pub albums: Vec<AlbumSummary>,
    pub artists: Vec<ArtistSummary>,
    pub playlists: Vec<PlaylistSummary>,
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use rstest::rstest;

    use super::{MetadataTag, QueuePosition, Song, Status};

    #[rstest]
    #[case("44100:16:2", Some(44100), Some(16), Some(2))]
    #[case("44100:f:2", Some(44100), None, Some(2))]
    #[case("dsd64:2", Some(2_822_400), Some(1), Some(2))]
    #[case("384000:dsd:2", Some(3_072_000), Some(1), Some(2))]
    #[case("*:*:*", None, None, None)]
    fn format_metadata_parses(
        #[case] format: &str,
        #[case] samplerate: Option<u32>,
        #[case] bits: Option<u32>,
        #[case] channels: Option<u32>,
    ) {
        let mut song = Song::default();
        song.metadata
            .insert("format".to_owned(), MetadataTag::Single(format.to_owned()));

        assert_eq!(song.samplerate(), samplerate);
        assert_eq!(song.bits(), bits);
        assert_eq!(song.channels(), channels);
    }

    #[rstest]
    #[case("44100:16:2", Some(44100), Some(16), Some(2))]
    #[case("96000:24:2", Some(96000), Some(24), Some(2))]
    #[case("44100:f:2", Some(44100), None, Some(2))]
    #[case("dsd128:2", Some(5_644_800), Some(1), Some(2))]
    #[case("384000:dsd:2", Some(3_072_000), Some(1), Some(2))]
    #[case("garbage", None, None, None)]
    fn audio_format_parses(
        #[case] audio: &str,
        #[case] samplerate: Option<u32>,
        #[case] bits: Option<u32>,
        #[case] channels: Option<u32>,
    ) {
        let status = Status {
            audio: Some(audio.to_owned()),
            ..Default::default()
        };

        assert_eq!(status.samplerate(), samplerate);
        assert_eq!(status.bits(), bits);
        assert_eq!(status.channels(), channels);
    }

    #[test]
    fn test_queue_position_fromstr() {
        assert_eq!(
            "+0".parse::<QueuePosition>().unwrap(),
            QueuePosition::RelativeAdd(0)
        );
        assert_eq!(
            "-0".parse::<QueuePosition>().unwrap(),
            QueuePosition::RelativeSub(0)
        );
        assert_eq!(
            "-15".parse::<QueuePosition>().unwrap(),
            QueuePosition::RelativeSub(15)
        );
        assert_eq!(
            "0".parse::<QueuePosition>().unwrap(),
            QueuePosition::Absolute(0)
        );
        assert_eq!(
            "15".parse::<QueuePosition>().unwrap(),
            QueuePosition::Absolute(15)
        );
    }
}
