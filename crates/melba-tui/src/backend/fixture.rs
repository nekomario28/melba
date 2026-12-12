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
        AlbumSummary, ArtistSummary, Bound, PlaylistSummary, QueuePosition, RepeatMode, SearchKind,
        SearchResults, SearchScope, Song, State, Status, ValueChange, Volume,
    },
    shared::version::Version,
};

static PLAY_STARTED: AtomicU64 = AtomicU64::new(0);

#[allow(clippy::too_many_arguments)] // invented catalog rows read like a table
fn demo_song(
    id: u32,
    file: &str,
    title: &str,
    artist: &str,
    album: &str,
    year: u16,
    secs: u64,
    track: u32,
) -> Song {
    let mut meta = metadata(&[
        ("title", title),
        ("artist", artist),
        ("album", album),
        ("albumartist", artist),
        ("track", &track.to_string()),
        ("date", &year.to_string()),
        ("genre", "Ambient Pop"),
        ("format", "44100:16:2"),
    ]);
    meta.insert("disc".to_owned(), "1".into());
    Song {
        id,
        file: file.to_owned(),
        duration: Some(Duration::from_secs(secs)),
        metadata: meta,
        last_modified: chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap_or_else(Utc::now),
        added: None,
    }
}

/// One coherent invented library: 4 artists, 6 albums (Cassia Vale and The
/// Quiet Array have two each), 25 songs, plus a handful of catalog-only items
/// that exist for search but are not in the user's library. No real artist,
/// album or song names.
struct LibraryData {
    artists: Vec<ArtistSummary>,
    /// (summary, artist id, song uris in track order)
    albums: Vec<(AlbumSummary, String, Vec<String>)>,
    /// every song the fixture knows, library and catalog extras
    catalog: Vec<Song>,
    /// uris that are in the user's library
    library_uris: std::collections::HashSet<String>,
    /// catalog-only artists; `extra_albums` carries (summary, artist id,
    /// song uris) so the catalog artist page resolves like library albums.
    extra_artists: Vec<ArtistSummary>,
    extra_albums: Vec<(AlbumSummary, String, Vec<String>)>,
    recently: Vec<String>,
    /// Home sections: uris resolved through `catalog`.
    top_songs: Vec<String>,
    recommended: Vec<String>,
    top_artists: Vec<ArtistSummary>,
}

fn library_data() -> LibraryData {
    let mut artists = Vec::new();
    let mut albums = Vec::new();
    let mut catalog = Vec::new();
    let mut library_uris = std::collections::HashSet::new();

    let push_album = |artist: &ArtistSummary,
                      id: &str,
                      name: &str,
                      year: u16,
                      songs: Vec<Song>,
                      artists: &mut Vec<ArtistSummary>,
                      albums: &mut Vec<(AlbumSummary, String, Vec<String>)>,
                      catalog: &mut Vec<Song>| {
        if !artists.contains(artist) {
            artists.push(artist.clone());
        }
        let uris: Vec<String> = songs.iter().map(|s| s.file.clone()).collect();
        albums.push((
            AlbumSummary {
                id: id.to_owned(),
                name: name.to_owned(),
                artist: artist.name.clone(),
                year: Some(year),
                track_count: uris.len(),
                catalog_id: Some(id.to_owned()),
                release_kind: None,
            },
            artist.id.clone(),
            uris,
        ));
        catalog.extend(songs);
    };

    let cassia = ArtistSummary {
        id: "ar-1".into(),
        name: "Cassia Vale".into(),
        catalog_id: Some("ar-1".into()),
    };
    push_album(
        &cassia,
        "al-1",
        "Northern Fields",
        2021,
        vec![
            demo_song(
                0,
                "stream:1001",
                "Aurora Lines",
                "Cassia Vale",
                "Northern Fields",
                2021,
                510,
                1,
            ),
            demo_song(
                0,
                "stream:1002",
                "Meadow Static",
                "Cassia Vale",
                "Northern Fields",
                2021,
                540,
                2,
            ),
            demo_song(
                0,
                "stream:1003",
                "Paper Field",
                "Cassia Vale",
                "Northern Fields",
                2021,
                480,
                3,
            ),
            demo_song(
                0,
                "stream:1004",
                "Tide Pool",
                "Cassia Vale",
                "Northern Fields",
                2021,
                465,
                4,
            ),
            demo_song(
                0,
                "stream:1005",
                "Winter Lattice",
                "Cassia Vale",
                "Northern Fields",
                2021,
                570,
                5,
            ),
        ],
        &mut artists,
        &mut albums,
        &mut catalog,
    );
    push_album(
        &cassia,
        "al-2",
        "Paper Satellites",
        2023,
        vec![
            demo_song(
                0,
                "stream:1006",
                "Orbit Fold",
                "Cassia Vale",
                "Paper Satellites",
                2023,
                495,
                1,
            ),
            demo_song(
                0,
                "stream:1007",
                "Static Bloom",
                "Cassia Vale",
                "Paper Satellites",
                2023,
                450,
                2,
            ),
            demo_song(
                0,
                "stream:1008",
                "Late Meridian",
                "Cassia Vale",
                "Paper Satellites",
                2023,
                525,
                3,
            ),
        ],
        &mut artists,
        &mut albums,
        &mut catalog,
    );

    let quiet = ArtistSummary {
        id: "ar-2".into(),
        name: "The Quiet Array".into(),
        catalog_id: Some("ar-2".into()),
    };
    push_album(
        &quiet,
        "al-3",
        "Low Tide",
        2020,
        vec![
            demo_song(
                0,
                "stream:1009",
                "Copper Veins",
                "The Quiet Array",
                "Low Tide",
                2020,
                570,
                1,
            ),
            demo_song(
                0,
                "stream:1010",
                "Glass Meridian",
                "The Quiet Array",
                "Low Tide",
                2020,
                600,
                2,
            ),
            demo_song(
                0,
                "stream:1011",
                "Salt Lines",
                "The Quiet Array",
                "Low Tide",
                2020,
                465,
                3,
            ),
            demo_song(
                0,
                "stream:1012",
                "Drift Mark",
                "The Quiet Array",
                "Low Tide",
                2020,
                435,
                4,
            ),
        ],
        &mut artists,
        &mut albums,
        &mut catalog,
    );
    push_album(
        &quiet,
        "al-4",
        "Second Weather",
        2022,
        vec![
            demo_song(
                0,
                "stream:1013",
                "Quiet Front",
                "The Quiet Array",
                "Second Weather",
                2022,
                480,
                1,
            ),
            demo_song(
                0,
                "stream:1014",
                "Hollow Rain",
                "The Quiet Array",
                "Second Weather",
                2022,
                510,
                2,
            ),
            demo_song(
                0,
                "stream:1015",
                "Mist Count",
                "The Quiet Array",
                "Second Weather",
                2022,
                420,
                3,
            ),
        ],
        &mut artists,
        &mut albums,
        &mut catalog,
    );

    let vesper = ArtistSummary {
        id: "ar-3".into(),
        name: "Vesper Line".into(),
        catalog_id: Some("ar-3".into()),
    };
    push_album(
        &vesper,
        "al-5",
        "Late Arrivals",
        2024,
        vec![
            demo_song(
                0,
                "stream:1016",
                "Paper Signal",
                "Vesper Line",
                "Late Arrivals",
                2024,
                480,
                1,
            ),
            demo_song(
                0,
                "stream:1017",
                "Night Ledger",
                "Vesper Line",
                "Late Arrivals",
                2024,
                540,
                2,
            ),
            demo_song(
                0,
                "stream:1018",
                "Vesper Bell",
                "Vesper Line",
                "Late Arrivals",
                2024,
                465,
                3,
            ),
            demo_song(
                0,
                "stream:1019",
                "Arrival Gate",
                "Vesper Line",
                "Late Arrivals",
                2024,
                510,
                4,
            ),
            demo_song(
                0,
                "stream:1020",
                "Last Platform",
                "Vesper Line",
                "Late Arrivals",
                2024,
                555,
                5,
            ),
        ],
        &mut artists,
        &mut albums,
        &mut catalog,
    );

    let maren = ArtistSummary {
        id: "ar-4".into(),
        name: "Maren Hollow".into(),
        catalog_id: Some("ar-4".into()),
    };
    push_album(
        &maren,
        "al-6",
        "Blue Interval",
        2019,
        vec![
            demo_song(
                0,
                "stream:1021",
                "Blue Interval",
                "Maren Hollow",
                "Blue Interval",
                2019,
                600,
                1,
            ),
            demo_song(
                0,
                "stream:1022",
                "Hollow Light",
                "Maren Hollow",
                "Blue Interval",
                2019,
                450,
                2,
            ),
            demo_song(
                0,
                "stream:1023",
                "Second Stair",
                "Maren Hollow",
                "Blue Interval",
                2019,
                480,
                3,
            ),
            demo_song(
                0,
                "stream:1024",
                "Window Seat",
                "Maren Hollow",
                "Blue Interval",
                2019,
                510,
                4,
            ),
            demo_song(
                0,
                "stream:1025",
                "Evening Plot",
                "Maren Hollow",
                "Blue Interval",
                2019,
                420,
                5,
            ),
        ],
        &mut artists,
        &mut albums,
        &mut catalog,
    );

    library_uris.extend(catalog.iter().map(|s| s.file.clone()));

    // Catalog-only extras: searchable in Catalog scope, absent from Library.
    let extra_artists = vec![ArtistSummary {
        id: "ar-9".to_owned(),
        name: "Static Choir".to_owned(),
        catalog_id: Some("ar-9".to_owned()),
    }];
    let extra_albums = vec![(
        AlbumSummary {
            id: "al-9".to_owned(),
            name: "Noise Garden".to_owned(),
            artist: "Static Choir".to_owned(),
            year: Some(2025),
            track_count: 2,
            catalog_id: Some("al-9".to_owned()),
            release_kind: None,
        },
        "ar-9".to_owned(),
        vec!["stream:2001".to_owned(), "stream:2002".to_owned()],
    )];
    catalog.push(demo_song(
        0,
        "stream:2001",
        "Noise Garden",
        "Static Choir",
        "Noise Garden",
        2025,
        390,
        1,
    ));
    catalog.push(demo_song(
        0,
        "stream:2002",
        "Choir Static",
        "Static Choir",
        "Noise Garden",
        2025,
        405,
        2,
    ));

    let recently = vec![
        "stream:1016".to_owned(),
        "stream:1001".to_owned(),
        "stream:1009".to_owned(),
        "stream:1021".to_owned(),
        "stream:1013".to_owned(),
        "stream:1006".to_owned(),
    ];

    // Home sections: invented picks from the same catalog. `recommended`
    // includes a catalog-only song; `top_artists` mixes a library artist
    // with the catalog-only Static Choir.
    let top_songs = vec![
        "stream:1003".to_owned(),
        "stream:1011".to_owned(),
        "stream:1017".to_owned(),
        "stream:1024".to_owned(),
    ];
    let recommended = vec![
        "stream:1005".to_owned(),
        "stream:1015".to_owned(),
        "stream:2001".to_owned(),
    ];
    let top_artists = vec![
        artists[0].clone(),
        artists[1].clone(),
        extra_artists[0].clone(),
    ];

    LibraryData {
        artists,
        albums,
        catalog,
        library_uris,
        extra_artists,
        extra_albums,
        recently,
        top_songs,
        recommended,
        top_artists,
    }
}

/// Shared fixture state behind one mutex: the player-lane [`Fixture`] and
/// its catalog lane operate on the same queues, playlists and favorites so
/// UI tests exercise real lane routing. Position is clock-driven so the
/// progress bar animates like a real player.
struct FixtureState {
    queue: Vec<Song>,
    library: LibraryData,
    current: Option<usize>,
    state: State,
    volume: Volume,
    repeat: RepeatMode,
    random: bool,
    favorites: std::collections::HashSet<String>,
    playlists: Vec<(PlaylistSummary, Vec<String>)>,
    /// Catalog "Made for you" playlists (`MadeForYou`); read-only, their ids
    /// resolve through `playlist_songs` like library playlists.
    made_for_you: Vec<(PlaylistSummary, Vec<String>)>,
    next_playlist_id: u64,
    version: u32,
    started_at: Option<Instant>,
    paused_elapsed: Duration,
    events: Vec<crate::model::BackendEvent>,
    /// Count of `search` calls made on the backend thread; lets tests prove
    /// the pane does not query for an empty query.
    pub(crate) search_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Default for FixtureState {
    fn default() -> Self {
        let library = library_data();
        // The queue is built from library songs.
        let queue: Vec<Song> = library
            .catalog
            .iter()
            .filter(|s| library.library_uris.contains(&s.file))
            .take(5)
            .cloned()
            .enumerate()
            .map(|(i, mut s)| {
                s.id = i as u32 + 1;
                s
            })
            .collect();
        Self {
            queue,
            library,
            current: Some(0),
            state: State::Play,
            volume: Volume::new(65),
            repeat: RepeatMode::Off,
            random: false,
            // Two pre-favorited library songs so "Liked Songs" and the
            // Favorite column have content out of the box.
            favorites: ["stream:1001".to_owned(), "stream:1010".to_owned()]
                .into_iter()
                .collect(),
            playlists: vec![
                (
                    PlaylistSummary {
                        id: "pl-1".to_owned(),
                        name: "Evening Rotation".to_owned(),
                        can_edit: true,
                        curator: None,
                    },
                    Vec::new(),
                ),
                (
                    PlaylistSummary {
                        id: "pl-2".to_owned(),
                        name: "Quiet Focus".to_owned(),
                        can_edit: true,
                        curator: None,
                    },
                    vec!["stream:1014".to_owned(), "stream:1015".to_owned()],
                ),
                (
                    PlaylistSummary {
                        id: "pl-3".to_owned(),
                        name: "Weekend Circuit".to_owned(),
                        can_edit: true,
                        curator: None,
                    },
                    vec!["stream:1016".to_owned(), "stream:1018".to_owned()],
                ),
            ],
            made_for_you: vec![
                (
                    PlaylistSummary {
                        id: "mfy-1".to_owned(),
                        name: "Morning Blend".to_owned(),
                        can_edit: false,
                        curator: Some("Apple Music".to_owned()),
                    },
                    vec![
                        "stream:1002".to_owned(),
                        "stream:1012".to_owned(),
                        "stream:1022".to_owned(),
                    ],
                ),
                (
                    PlaylistSummary {
                        id: "mfy-2".to_owned(),
                        name: "Deep Focus Mix".to_owned(),
                        can_edit: false,
                        curator: Some("Apple Music".to_owned()),
                    },
                    vec![
                        "stream:1007".to_owned(),
                        "stream:1019".to_owned(),
                        "stream:2002".to_owned(),
                    ],
                ),
            ],
            next_playlist_id: 4,
            version: 1,
            started_at: Some(
                Instant::now()
                    .checked_sub(Duration::from_secs(42))
                    .unwrap_or_else(Instant::now),
            ),
            paused_elapsed: Duration::ZERO,
            events: Vec::new(),
            search_calls: std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }
}

impl FixtureState {
    #[cfg(test)]
    pub(crate) fn playlist_items(&self, id: &str) -> Vec<String> {
        self.playlists
            .iter()
            .find(|(p, _)| p.id == id)
            .map(|(_, items)| items.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    fn with_queue(queue: Vec<Song>) -> Self {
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

impl Backend for FixtureState {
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
            next_indices: self
                .current
                .map(|i| ((i + 1)..self.queue.len()).collect())
                .unwrap_or_default(),
            elapsed: self.elapsed(),
            duration,
            bitrate: Some(256),
            mixrampdb: None,
            mixrampdelay: None,
            audio: Some("44100:16:2".to_owned()),
            codec: None,
            sink: None,
            verdict: None,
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

    /// Invented fixture lyrics (no real lyric content): one synced song, one
    /// unsynced, one instrumental; everything else returns `None`.
    fn lyrics(&mut self, song: &Song) -> Result<Option<crate::model::Lyrics>> {
        use crate::model::{LyricLine, Lyrics};
        let line = |at_ms: Option<u32>, text: &str| LyricLine {
            at_ms,
            text: text.to_owned(),
        };
        Ok(match song.file.as_str() {
            "stream:1001" => Some(Lyrics {
                synced: true,
                instrumental: false,
                lines: vec![
                    line(Some(0), "morning wires hum below the frost"),
                    line(Some(5_000), "copper static settles on the coast"),
                    line(Some(10_000), "a quiet signal threads the grey"),
                    line(Some(15_000), "and every window fades away"),
                ],
            }),
            "stream:1002" => Some(Lyrics {
                synced: false,
                instrumental: false,
                lines: vec![
                    line(None, "paper lanterns on a wire"),
                    line(None, "counting down the old desire"),
                    line(None, "nothing real was ever sung"),
                    line(None, "these are words a fixture spun"),
                ],
            }),
            "stream:1003" => Some(Lyrics {
                synced: false,
                instrumental: true,
                lines: Vec::new(),
            }),
            _ => None,
        })
    }

    /// Deterministic generated art: one colour-banded 64x64 PNG per library
    /// album; songs outside the library albums (catalog-only) return `None`.
    fn album_art(&mut self, song: &Song) -> Result<Option<Vec<u8>>> {
        let Some(idx) = self
            .library
            .albums
            .iter()
            .position(|(_, _, uris)| uris.contains(&song.file))
        else {
            return Ok(None);
        };
        let [r, g, b] = [
            [90u8, 60, 130],
            [40, 110, 80],
            [150, 80, 50],
            [60, 80, 140],
            [120, 100, 40],
            [80, 50, 90],
        ][idx % 6];
        let mut img = image::RgbaImage::new(64, 64);
        for y in 0..64u32 {
            for x in 0..64u32 {
                let px = if (x + y) % 16 < 4 {
                    [200, 200, 200, 255]
                } else {
                    [r, g, b, 255]
                };
                img.put_pixel(x, y, image::Rgba(px));
            }
        }
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img).write_to(&mut buf, image::ImageFormat::Png)?;
        Ok(Some(buf.into_inner()))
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
        self.emit(crate::model::BackendEvent::Database);
        Ok(())
    }

    fn library_playlists(&mut self) -> Result<Vec<PlaylistSummary>> {
        Ok(self.playlists.iter().map(|(p, _)| p.clone()).collect())
    }

    fn add_to_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        if let Some((_, items)) = self.playlists.iter_mut().find(|(p, _)| p.id == playlist_id) {
            items.extend(uris.iter().cloned());
        }
        self.emit(crate::model::BackendEvent::StoredPlaylist);
        Ok(())
    }

    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        let summary = PlaylistSummary {
            id: format!("pl-{}", self.next_playlist_id),
            name: name.to_owned(),
            can_edit: true,
            curator: None,
        };
        self.next_playlist_id += 1;
        self.playlists.push((summary.clone(), Vec::new()));
        self.emit(crate::model::BackendEvent::StoredPlaylist);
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
        let mut song = self
            .library
            .catalog
            .iter()
            .find(|s| s.file == file)
            .cloned()
            .unwrap_or_else(|| {
                demo_song(
                    id,
                    file,
                    "Fixture track",
                    "Fixture artist",
                    "Fixture album",
                    2026,
                    200,
                    id,
                )
            });
        song.id = id;
        self.queue.push(song);
        self.emit(crate::model::BackendEvent::Playlist);
        self.bump();
        Ok(())
    }

    fn play_next(&mut self, file: &str) -> Result<()> {
        let id = self.queue.iter().map(|s| s.id).max().unwrap_or(0) + 1;
        let at = self.current.map_or(self.queue.len(), |i| i + 1);
        let mut song = self
            .library
            .catalog
            .iter()
            .find(|s| s.file == file)
            .cloned()
            .unwrap_or_else(|| {
                demo_song(
                    id,
                    file,
                    "Fixture track",
                    "Fixture artist",
                    "Fixture album",
                    2026,
                    200,
                    id,
                )
            });
        song.id = id;
        self.queue.insert(at, song);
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

    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>> {
        let uris = self
            .playlists
            .iter()
            .chain(&self.made_for_you)
            .find(|(p, _)| p.id == playlist_id)
            .map(|(_, items)| items.clone())
            .unwrap_or_default();
        Ok(uris
            .iter()
            .filter_map(|uri| {
                self.library
                    .catalog
                    .iter()
                    .find(|s| &s.file == uri)
                    .cloned()
            })
            .collect())
    }

    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        if let Some((_, items)) = self.playlists.iter_mut().find(|(p, _)| p.id == playlist_id) {
            items.retain(|u| !uris.contains(u));
        }
        self.emit(crate::model::BackendEvent::StoredPlaylist);
        Ok(())
    }

    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()> {
        self.playlists.retain(|(p, _)| p.id != playlist_id);
        self.emit(crate::model::BackendEvent::StoredPlaylist);
        Ok(())
    }

    fn library_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        Ok(self.library.artists.clone())
    }

    fn library_albums(&mut self) -> Result<Vec<AlbumSummary>> {
        Ok(self
            .library
            .albums
            .iter()
            .map(|(a, _, _)| a.clone())
            .collect())
    }

    fn library_artist_albums(&mut self, artist: &ArtistSummary) -> Result<Vec<AlbumSummary>> {
        // Derived from library albums filtered by artist id (no dedicated
        // Melba read exists).
        Ok(self
            .library
            .albums
            .iter()
            .filter(|(a, artist_id, _)| artist_id == &artist.id || a.artist == artist.name)
            .map(|(a, _, _)| a.clone())
            .collect())
    }

    fn album_songs(&mut self, album_id: &str) -> Result<Vec<Song>> {
        let uris = self
            .library
            .albums
            .iter()
            .chain(&self.library.extra_albums)
            .find(|(a, _, _)| a.id == album_id)
            .map(|(_, _, uris)| uris.clone())
            .unwrap_or_default();
        Ok(uris
            .iter()
            .filter_map(|uri| {
                self.library
                    .catalog
                    .iter()
                    .find(|s| &s.file == uri)
                    .cloned()
            })
            .collect())
    }

    fn search(
        &mut self,
        query: &str,
        scope: SearchScope,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        self.search_calls.fetch_add(1, Ordering::Relaxed);
        let needle = query.to_lowercase();
        let meta = |s: &Song, key: &str| {
            s.metadata
                .get(key)
                .map(|v| v.first().to_lowercase())
                .unwrap_or_default()
        };
        let in_library = |s: &&Song| self.library.library_uris.contains(&s.file);

        let mut result = SearchResults::default();
        let catalog: Vec<&Song> = match scope {
            SearchScope::Library => self.library.catalog.iter().filter(in_library).collect(),
            SearchScope::Catalog => self.library.catalog.iter().collect(),
        };
        let want_songs = matches!(kind, SearchKind::All | SearchKind::Songs);
        let want_albums = matches!(kind, SearchKind::All | SearchKind::Albums);
        let want_artists = matches!(kind, SearchKind::All | SearchKind::Artists);
        let want_playlists = matches!(kind, SearchKind::All | SearchKind::Playlists);
        if want_songs {
            result.songs = catalog
                .into_iter()
                .filter(|s| {
                    meta(s, "title").contains(&needle)
                        || meta(s, "artist").contains(&needle)
                        || meta(s, "album").contains(&needle)
                })
                .cloned()
                .collect();
        }
        if want_albums {
            let mut albums = self.library_albums().unwrap_or_default();
            if scope == SearchScope::Catalog {
                albums.extend(self.library.extra_albums.iter().map(|(a, _, _)| a.clone()));
            }
            result.albums = albums
                .into_iter()
                .filter(|a| {
                    a.name.to_lowercase().contains(&needle)
                        || a.artist.to_lowercase().contains(&needle)
                })
                .collect();
        }
        if want_artists {
            let mut artists = self.library.artists.clone();
            if scope == SearchScope::Catalog {
                artists.extend(self.library.extra_artists.iter().cloned());
            }
            result.artists = artists
                .into_iter()
                .filter(|a| a.name.to_lowercase().contains(&needle))
                .collect();
        }
        if want_playlists {
            result.playlists = self
                .playlists
                .iter()
                .map(|(p, _)| p.clone())
                .filter(|p| p.name.to_lowercase().contains(&needle))
                .collect();
        }
        Ok(result)
    }

    fn recently_played(&mut self, limit: usize) -> Result<Vec<Song>> {
        Ok(self
            .library
            .recently
            .iter()
            .take(limit)
            .filter_map(|uri| {
                self.library
                    .catalog
                    .iter()
                    .find(|s| &s.file == uri)
                    .cloned()
            })
            .collect())
    }

    fn liked_songs(&mut self) -> Result<Vec<Song>> {
        Ok(self
            .library
            .catalog
            .iter()
            .filter(|s| self.favorites.contains(&s.file))
            .cloned()
            .collect())
    }

    fn made_for_you(&mut self) -> Result<Vec<PlaylistSummary>> {
        Ok(self.made_for_you.iter().map(|(p, _)| p.clone()).collect())
    }

    fn top_songs(&mut self) -> Result<Vec<Song>> {
        Ok(self
            .library
            .top_songs
            .iter()
            .filter_map(|uri| {
                self.library
                    .catalog
                    .iter()
                    .find(|s| &s.file == uri)
                    .cloned()
            })
            .collect())
    }

    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        Ok(self.library.top_artists.clone())
    }

    fn recommendations(&mut self) -> Result<Vec<Song>> {
        Ok(self
            .library
            .recommended
            .iter()
            .filter_map(|uri| {
                self.library
                    .catalog
                    .iter()
                    .find(|s| &s.file == uri)
                    .cloned()
            })
            .collect())
    }

    fn artist_top_songs(&mut self, artist_id: &str) -> Result<Vec<Song>> {
        let artist_name = self
            .library
            .artists
            .iter()
            .chain(&self.library.extra_artists)
            .find(|a| a.id == artist_id)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        Ok(self
            .library
            .catalog
            .iter()
            .filter(|s| {
                s.metadata
                    .get("artist")
                    .is_some_and(|v| v.first() == artist_name)
            })
            .take(3)
            .cloned()
            .collect())
    }

    fn artist_albums(&mut self, artist_id: &str) -> Result<Vec<AlbumSummary>> {
        Ok(self
            .library
            .albums
            .iter()
            .chain(&self.library.extra_albums)
            .filter(|(_, aid, _)| aid == artist_id)
            .map(|(a, _, _)| a.clone())
            .collect())
    }

    fn similar_artists(&mut self, artist_id: &str) -> Result<Vec<ArtistSummary>> {
        Ok(self
            .library
            .artists
            .iter()
            .chain(&self.library.extra_artists)
            .filter(|a| a.id != artist_id)
            .take(2)
            .cloned()
            .collect())
    }

    fn playlist_duplicates(&mut self, playlist_id: &str, uris: &[String]) -> Result<Vec<String>> {
        let existing: std::collections::HashSet<&String> = self
            .playlists
            .iter()
            .find(|(p, _)| p.id == playlist_id)
            .map(|(_, items)| items.iter().collect())
            .unwrap_or_default();
        Ok(uris
            .iter()
            .filter(|u| existing.contains(u))
            .cloned()
            .collect())
    }
}

/// The fixture `Backend` handed to the player thread: a shared
/// [`FixtureState`] plus a lane marker. `catalog_lane()` returns a sibling
/// with `lane_only` set — same playlists/favorites/queue — whose player
/// operations refuse like `CatalogLane`'s.
pub struct Fixture {
    inner: std::sync::Arc<std::sync::Mutex<FixtureState>>,
    lane_only: bool,
    /// Shared with the inner state; kept on the wrapper so tests observe it
    /// without locking.
    pub(crate) search_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Fixture {
    fn lock(&self) -> std::sync::MutexGuard<'_, FixtureState> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn player_op(&self) -> Result<()> {
        if self.lane_only {
            log::error!("player operation reached the catalog lane");
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn with_queue(queue: Vec<Song>) -> Self {
        Self::from_state(FixtureState::with_queue(queue))
    }

    fn from_state(state: FixtureState) -> Self {
        let search_calls = state.search_calls.clone();
        Self {
            inner: std::sync::Arc::new(std::sync::Mutex::new(state)),
            lane_only: false,
            search_calls,
        }
    }

    #[cfg(test)]
    pub(crate) fn playlist_items(&self, id: &str) -> Vec<String> {
        self.lock().playlist_items(id)
    }
}

impl Default for Fixture {
    fn default() -> Self {
        Self::from_state(FixtureState::default())
    }
}

impl Clone for Fixture {
    fn clone(&self) -> Self {
        Self {
            inner: self.inner.clone(),
            lane_only: self.lane_only,
            search_calls: self.search_calls.clone(),
        }
    }
}

impl Backend for Fixture {
    /// The fixture's catalog lane: same shared state, player ops refused —
    /// so UI/snapshot/PTY tests exercise the real routing.
    fn catalog_lane(&mut self) -> Option<Box<dyn Backend + Send>> {
        let mut lane = self.clone();
        lane.lane_only = true;
        Some(Box::new(lane))
    }

    fn version(&self) -> Version {
        self.lock().version()
    }

    fn search(
        &mut self,
        query: &str,
        scope: SearchScope,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        self.lock().search(query, scope, kind)
    }

    fn get_status(&mut self) -> Result<Status> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_status()
    }

    fn get_current_song(&mut self) -> Result<Option<Song>> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_current_song()
    }

    fn playlist_info(&mut self) -> Result<Option<Vec<Song>>> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .playlist_info()
    }

    fn take_events(&mut self) -> Vec<crate::model::BackendEvent> {
        if self.lane_only {
            return Vec::new();
        }
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take_events()
    }

    fn lyrics(&mut self, song: &Song) -> Result<Option<crate::model::Lyrics>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lyrics(song)
    }

    fn album_art(&mut self, song: &Song) -> Result<Option<Vec<u8>>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .album_art(song)
    }

    fn play(&mut self) -> Result<()> {
        self.player_op()?;
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).play()
    }

    fn play_pos(&mut self, pos: usize) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .play_pos(pos)
    }

    fn play_id(&mut self, id: u32) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .play_id(id)
    }

    fn pause(&mut self, pause: bool) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pause(pause)
    }

    fn toggle_pause(&mut self) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .toggle_pause()
    }

    fn stop(&mut self) -> Result<()> {
        self.player_op()?;
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).stop()
    }

    fn next(&mut self) -> Result<()> {
        self.player_op()?;
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).next()
    }

    fn prev(&mut self) -> Result<()> {
        self.player_op()?;
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).prev()
    }

    fn seek_current(&mut self, value: ValueChange) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .seek_current(value)
    }

    fn volume(&mut self, change: ValueChange) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .volume(change)
    }

    fn set_volume(&mut self, volume: Volume) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_volume(volume)
    }

    fn set_repeat(&mut self, mode: RepeatMode) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_repeat(mode)
    }

    fn random(&mut self, enabled: bool) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .random(enabled)
    }

    fn is_favorite(&mut self, uris: &[String]) -> Result<Vec<bool>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_favorite(uris)
    }

    fn set_favorite(&mut self, uris: &[String], favorite: bool) -> Result<()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_favorite(uris, favorite)
    }

    fn library_playlists(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .library_playlists()
    }

    fn add_to_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .add_to_playlist(playlist_id, uris)
    }

    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .create_playlist(name)
    }

    fn delete_from_queue(&mut self, songs: Vec<u32>) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .delete_from_queue(songs)
    }

    fn move_in_queue(&mut self, from: usize, to: usize) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .move_in_queue(from, to)
    }

    fn swap_in_queue(&mut self, a: usize, b: usize) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .swap_in_queue(a, b)
    }

    fn add_to_queue(&mut self, file: &str, position: Option<QueuePosition>) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .add_to_queue(file, position)
    }

    fn play_next(&mut self, file: &str) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .play_next(file)
    }

    fn clear_queue(&mut self) -> Result<()> {
        self.player_op()?;
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear_queue()
    }

    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .playlist_songs(playlist_id)
    }

    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove_from_playlist(playlist_id, uris)
    }

    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .delete_playlist(playlist_id)
    }

    fn library_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .library_artists()
    }

    fn library_albums(&mut self) -> Result<Vec<AlbumSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .library_albums()
    }

    fn library_artist_albums(&mut self, artist: &ArtistSummary) -> Result<Vec<AlbumSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .library_artist_albums(artist)
    }

    fn album_songs(&mut self, album_id: &str) -> Result<Vec<Song>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .album_songs(album_id)
    }

    fn recently_played(&mut self, limit: usize) -> Result<Vec<Song>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recently_played(limit)
    }

    fn liked_songs(&mut self) -> Result<Vec<Song>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .liked_songs()
    }

    fn made_for_you(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .made_for_you()
    }

    fn top_songs(&mut self) -> Result<Vec<Song>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .top_songs()
    }

    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .top_artists()
    }

    fn recommendations(&mut self) -> Result<Vec<Song>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recommendations()
    }

    fn artist_top_songs(&mut self, artist_id: &str) -> Result<Vec<Song>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .artist_top_songs(artist_id)
    }

    fn artist_albums(&mut self, artist_id: &str) -> Result<Vec<AlbumSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .artist_albums(artist_id)
    }

    fn similar_artists(&mut self, artist_id: &str) -> Result<Vec<ArtistSummary>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .similar_artists(artist_id)
    }

    fn playlist_duplicates(&mut self, playlist_id: &str, uris: &[String]) -> Result<Vec<String>> {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .playlist_duplicates(playlist_id, uris)
    }
}
