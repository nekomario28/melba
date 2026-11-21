//! Synthetic fixture backend for slice 2: deterministic Apple-Music-shaped
//! demo data, no network, no daemon. All state lives in-process so every pane
//! can render and every key works without credentials or a real account.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use anyhow::Result;
use chrono::Utc;

use crate::{
    backend::{Backend, metadata},
    model::{
        Bound, PlaylistSummary, QueuePosition, RepeatMode, Song, State, Status, ValueChange, Volume,
    },
    shared::version::Version,
};

static PLAY_STARTED: AtomicU64 = AtomicU64::new(0);

fn demo_song(
    id: u32,
    file: &str,
    title: &str,
    artist: &str,
    album: &str,
    secs: u64,
    track: u32,
) -> Song {
    let mut meta = metadata(&[
        ("title", title),
        ("artist", artist),
        ("album", album),
        ("albumartist", artist),
        ("track", &track.to_string()),
        ("date", "2026"),
        ("genre", "J-Pop"),
        ("format", "44100:16:2"),
    ]);
    meta.insert("disc".to_owned(), "1".into());
    Song {
        id,
        file: file.to_owned(),
        duration: Some(Duration::from_secs(secs)),
        metadata: meta,
        last_modified: Utc::now(),
        added: None,
    }
}

fn demo_queue() -> Vec<Song> {
    vec![
        demo_song(
            1,
            "stream:1679278167",
            "アイドル",
            "YOASOBI",
            "アイドル",
            213,
            1,
        ),
        demo_song(
            2,
            "stream:1789988130",
            "夜に駆ける",
            "YOASOBI",
            "THE BOOK",
            260,
            2,
        ),
        demo_song(
            3,
            "stream:1540031343",
            "怪獣の花唄",
            "Vaundy",
            "replica",
            227,
            3,
        ),
        demo_song(
            4,
            "stream:1613835530",
            "ドライフラワー",
            "優里",
            "壱",
            280,
            4,
        ),
        demo_song(5, "stream:1804813663", "唱", "Ado", "唱", 195, 5),
        demo_song(
            6,
            "stream:1696826782",
            "Subtitle",
            "Official髭男dism",
            "Subtitle",
            305,
            6,
        ),
        demo_song(
            7,
            "stream:1771554857",
            "新時代",
            "Ado",
            "ONE PIECE FILM RED",
            230,
            7,
        ),
        demo_song(
            8,
            "stream:1661407794",
            "KICK BACK",
            "米津玄師",
            "KICK BACK",
            195,
            8,
        ),
        demo_song(
            9,
            "stream:1617414240",
            "残響散歌",
            "Aimer",
            "残響散歌",
            190,
            9,
        ),
        demo_song(
            10,
            "stream:1727121366",
            "ミックスナッツ",
            "Official髭男dism",
            "ミックスナッツ",
            213,
            10,
        ),
        demo_song(
            11,
            "stream:1700414219",
            "逆光",
            "Ado",
            "ウタの歌 ONE PIECE FILM RED",
            241,
            11,
        ),
        demo_song(
            12,
            "stream:1661639767",
            "W/X/Y",
            "Tani Yuuki",
            "W/X/Y",
            231,
            12,
        ),
    ]
}

/// Fully self-contained backend used by `--fixture`. Position is clock-driven
/// so the progress bar animates like a real player.
pub struct Fixture {
    queue: Vec<Song>,
    current: Option<usize>,
    state: State,
    volume: Volume,
    repeat: RepeatMode,
    random: bool,
    favorites: std::collections::HashSet<String>,
    playlists: Vec<(PlaylistSummary, Vec<String>)>,
    next_playlist_id: u64,
    version: u32,
    started_at: Option<Instant>,
    paused_elapsed: Duration,
    events: Vec<crate::model::BackendEvent>,
}

impl Default for Fixture {
    fn default() -> Self {
        let queue = demo_queue();
        Self {
            queue,
            current: Some(0),
            state: State::Play,
            volume: Volume::new(65),
            repeat: RepeatMode::Off,
            random: false,
            favorites: std::collections::HashSet::new(),
            playlists: vec![
                (
                    PlaylistSummary {
                        id: "pl-1".to_owned(),
                        name: "Evening Rotation".to_owned(),
                    },
                    Vec::new(),
                ),
                (
                    PlaylistSummary {
                        id: "pl-2".to_owned(),
                        name: "Quiet Focus".to_owned(),
                    },
                    Vec::new(),
                ),
            ],
            next_playlist_id: 3,
            version: 1,
            started_at: Some(
                Instant::now()
                    .checked_sub(Duration::from_secs(42))
                    .unwrap_or_else(Instant::now),
            ),
            paused_elapsed: Duration::ZERO,
            events: Vec::new(),
        }
    }
}

impl Fixture {
    #[cfg(test)]
    pub(crate) fn playlist_items(&self, id: &str) -> Vec<String> {
        self.playlists
            .iter()
            .find(|(p, _)| p.id == id)
            .map(|(_, items)| items.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn with_queue(queue: Vec<Song>) -> Self {
        Self {
            queue,
            ..Default::default()
        }
    }

    fn elapsed(&self) -> Duration {
        match self.state {
            State::Play => self.started_at.map_or(self.paused_elapsed, |t| t.elapsed()),
            State::Pause | State::Stop => self.paused_elapsed,
        }
    }

    fn bump(&mut self) {
        self.version += 1;
        PLAY_STARTED.fetch_add(1, Ordering::Relaxed);
    }

    fn emit(&mut self, event: crate::model::BackendEvent) {
        if !self.events.contains(&event) {
            self.events.push(event);
        }
    }
}

impl Backend for Fixture {
    fn version(&self) -> Version {
        Version::new(0, 1, 0)
    }

    fn get_status(&mut self) -> Result<Status> {
        let duration = self
            .current
            .and_then(|i| self.queue.get(i))
            .and_then(|s| s.duration)
            .unwrap_or_default();
        Ok(Status {
            partition: String::new(),
            volume: self.volume,
            repeat: self.repeat,
            random: self.random,
            playlist: Some(self.version),
            playlistlength: self.queue.len() as u32,
            state: self.state,
            song: self.current,
            songid: self.current.and_then(|i| self.queue.get(i)).map(|s| s.id),
            nextsong: self
                .current
                .and_then(|i| self.queue.get(i + 1).map(|_| (i + 1) as u32)),
            nextsongid: self
                .current
                .and_then(|i| self.queue.get(i + 1))
                .map(|s| s.id),
            elapsed: self.elapsed(),
            duration,
            bitrate: Some(256),
            mixrampdb: None,
            mixrampdelay: None,
            audio: Some("44100:16:2".to_owned()),
            updating_db: None,
            error: None,
            lastloadedplaylist: None,
        })
    }

    fn get_current_song(&mut self) -> Result<Option<Song>> {
        if self.state == State::Stop {
            return Ok(None);
        }
        Ok(self.current.and_then(|i| self.queue.get(i)).cloned())
    }

    fn playlist_info(&mut self) -> Result<Option<Vec<Song>>> {
        Ok(Some(self.queue.clone()))
    }

    fn take_events(&mut self) -> Vec<crate::model::BackendEvent> {
        std::mem::take(&mut self.events)
    }

    fn lyrics(&mut self, _song: &Song) -> Result<Option<String>> {
        Ok(Some(
            "[00:00.00] (synthetic fixture lyrics)\n[00:02.00] This is generated demo text\n[00:04.00] for the melba-tui lyrics pane\n[00:06.00] no real lyric content\n".to_owned(),
        ))
    }

    fn play(&mut self) -> Result<()> {
        self.state = State::Play;
        self.started_at = Some(
            Instant::now()
                .checked_sub(self.paused_elapsed)
                .unwrap_or_else(Instant::now),
        );
        self.emit(crate::model::BackendEvent::Player);
        self.bump();
        Ok(())
    }

    fn play_pos(&mut self, pos: usize) -> Result<()> {
        if pos < self.queue.len() {
            self.current = Some(pos);
            self.paused_elapsed = Duration::ZERO;
            self.started_at = Some(Instant::now());
            self.state = State::Play;
            self.emit(crate::model::BackendEvent::Player);
            self.bump();
        }
        Ok(())
    }

    fn play_id(&mut self, id: u32) -> Result<()> {
        if let Some(pos) = self.queue.iter().position(|s| s.id == id) {
            self.play_pos(pos)?;
        }
        Ok(())
    }

    fn pause(&mut self, pause: bool) -> Result<()> {
        if pause {
            self.paused_elapsed = self.elapsed();
            self.state = State::Pause;
        } else {
            self.started_at = Some(
                Instant::now()
                    .checked_sub(self.paused_elapsed)
                    .unwrap_or_else(Instant::now),
            );
            self.state = State::Play;
        }
        self.emit(crate::model::BackendEvent::Player);
        self.emit(crate::model::BackendEvent::Player);
        self.bump();
        Ok(())
    }

    fn toggle_pause(&mut self) -> Result<()> {
        match self.state {
            State::Play => self.pause(true),
            _ => self.pause(false),
        }
    }

    fn stop(&mut self) -> Result<()> {
        self.paused_elapsed = Duration::ZERO;
        self.state = State::Stop;
        self.emit(crate::model::BackendEvent::Player);
        self.emit(crate::model::BackendEvent::Player);
        self.bump();
        Ok(())
    }

    fn next(&mut self) -> Result<()> {
        if let Some(i) = self.current {
            if i + 1 < self.queue.len() {
                self.current = Some(i + 1);
            } else if self.repeat == RepeatMode::All {
                self.current = Some(0);
            }
            self.paused_elapsed = Duration::ZERO;
            self.started_at = Some(Instant::now());
            self.state = State::Play;
            self.emit(crate::model::BackendEvent::Player);
            self.bump();
        }
        Ok(())
    }

    fn prev(&mut self) -> Result<()> {
        if self.elapsed() > Duration::from_secs(5) || self.current == Some(0) {
            self.paused_elapsed = Duration::ZERO;
            self.started_at = Some(Instant::now());
        } else if let Some(i) = self.current {
            self.current = Some(i - 1);
            self.paused_elapsed = Duration::ZERO;
            self.started_at = Some(Instant::now());
        }
        self.emit(crate::model::BackendEvent::Player);
        self.bump();
        Ok(())
    }

    fn seek_current(&mut self, value: ValueChange) -> Result<()> {
        let elapsed = self.elapsed().as_secs().cast_signed();
        let target = match value {
            ValueChange::Increase(v) => elapsed.saturating_add(v as i64),
            ValueChange::Decrease(v) => elapsed.saturating_sub(v as i64),
            ValueChange::Set(v) => v as i64,
        }
        .max(0) as u64;
        self.paused_elapsed = Duration::from_secs(target);
        if self.state == State::Play {
            self.started_at = Some(
                Instant::now()
                    .checked_sub(self.paused_elapsed)
                    .unwrap_or_else(Instant::now),
            );
        }
        self.emit(crate::model::BackendEvent::Player);
        self.bump();
        Ok(())
    }

    fn volume(&mut self, change: ValueChange) -> Result<()> {
        match change {
            ValueChange::Increase(v) => self.volume.inc_by(v),
            ValueChange::Decrease(v) => self.volume.dec_by(v),
            ValueChange::Set(v) => self.volume.set_value(v),
        };
        self.emit(crate::model::BackendEvent::Mixer);
        self.bump();
        Ok(())
    }

    fn set_volume(&mut self, volume: Volume) -> Result<()> {
        self.volume = volume;
        self.emit(crate::model::BackendEvent::Mixer);
        self.bump();
        Ok(())
    }

    fn set_repeat(&mut self, mode: RepeatMode) -> Result<()> {
        self.repeat = mode;
        self.emit(crate::model::BackendEvent::Options);
        self.bump();
        Ok(())
    }

    fn random(&mut self, enabled: bool) -> Result<()> {
        self.random = enabled;
        self.emit(crate::model::BackendEvent::Options);
        self.bump();
        Ok(())
    }

    fn is_favorite(&mut self, uris: &[String]) -> Result<Vec<bool>> {
        Ok(uris.iter().map(|u| self.favorites.contains(u)).collect())
    }

    fn set_favorite(&mut self, uris: &[String], favorite: bool) -> Result<()> {
        for uri in uris {
            if favorite {
                self.favorites.insert(uri.clone());
            } else {
                self.favorites.remove(uri);
            }
        }
        Ok(())
    }

    fn library_playlists(&mut self) -> Result<Vec<PlaylistSummary>> {
        Ok(self.playlists.iter().map(|(p, _)| p.clone()).collect())
    }

    fn add_to_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        if let Some((_, items)) = self.playlists.iter_mut().find(|(p, _)| p.id == playlist_id) {
            items.extend(uris.iter().cloned());
        }
        Ok(())
    }

    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        let summary = PlaylistSummary {
            id: format!("pl-{}", self.next_playlist_id),
            name: name.to_owned(),
        };
        self.next_playlist_id += 1;
        self.playlists.push((summary.clone(), Vec::new()));
        Ok(summary)
    }

    fn delete_from_queue(&mut self, songs: Vec<u32>) -> Result<()> {
        self.queue.retain(|s| !songs.contains(&s.id));
        if let Some(i) = self.current
            && i >= self.queue.len()
        {
            self.current = if self.queue.is_empty() {
                None
            } else {
                Some(self.queue.len() - 1)
            };
        }
        self.emit(crate::model::BackendEvent::Playlist);
        self.bump();
        Ok(())
    }

    fn move_in_queue(&mut self, from: usize, to: usize) -> Result<()> {
        if from < self.queue.len() && to < self.queue.len() {
            let song = self.queue.remove(from);
            self.queue.insert(to, song);
            self.emit(crate::model::BackendEvent::Playlist);
            self.bump();
        }
        Ok(())
    }

    fn swap_in_queue(&mut self, a: usize, b: usize) -> Result<()> {
        if a < self.queue.len() && b < self.queue.len() {
            self.queue.swap(a, b);
            self.emit(crate::model::BackendEvent::Playlist);
            self.bump();
        }
        Ok(())
    }

    fn add_to_queue(&mut self, file: &str, _position: Option<QueuePosition>) -> Result<()> {
        let id = self.queue.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        self.queue.push(demo_song(
            id,
            file,
            "Fixture track",
            "Fixture artist",
            "Fixture album",
            200,
            id,
        ));
        self.emit(crate::model::BackendEvent::Playlist);
        self.bump();
        Ok(())
    }

    fn play_next(&mut self, file: &str) -> Result<()> {
        let id = self.queue.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let at = self.current.map_or(self.queue.len(), |i| i + 1);
        self.queue.insert(
            at,
            demo_song(
                id,
                file,
                "Fixture track",
                "Fixture artist",
                "Fixture album",
                200,
                id,
            ),
        );
        self.emit(crate::model::BackendEvent::Playlist);
        self.bump();
        Ok(())
    }

    fn clear_queue(&mut self) -> Result<()> {
        self.queue.clear();
        self.current = None;
        self.state = State::Stop;
        self.emit(crate::model::BackendEvent::Playlist);
        self.bump();
        Ok(())
    }

    fn shuffle_queue(&mut self) -> Result<()> {
        // Deterministic fixture: rotate by one instead of real randomness.
        self.queue.rotate_left(1);
        self.emit(crate::model::BackendEvent::Playlist);
        self.bump();
        Ok(())
    }
}
