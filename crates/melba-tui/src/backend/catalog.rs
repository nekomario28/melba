// Melba-side file (no upstream counterpart): the Apple Music half of the
// `Backend` surface, shared by `Melbad` (player lane — catalog methods call
// it directly) and `CatalogLane` (the backend serving `Lane::Catalog`,
// which refuses player operations). Thin glue over `MusicKit` + `map`, with
// thread-safe in-memory TTL caching and shared Melba disk artwork/account
// caches (`~/.cache/melba/art/` and `~/.cache/melba/accounts/`).
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use parking_lot::{Mutex, RwLock};

use crate::{
    backend::Backend,
    model::{AlbumSummary, ArtistSummary, BackendEvent, Delete, Lyrics, PlaylistSummary, Song},
    musickit::{MusicKit, map},
};

/// How long cached library/catalog lists stay fresh in memory before re-reading.
const LIST_TTL: Duration = Duration::from_secs(300);
/// Cap on in-memory artwork byte entries (disk cache holds everything else).
const ARTWORK_RAM_CAP: usize = 32;
/// Cap on in-memory song metadata entries cached across queue hydration & browsing.
const SONGS_RAM_CAP: usize = 4096;
/// Cap on per-id list cache maps (`playlist_songs`, `album_songs`, artist discographies).
const LIST_MAP_RAM_CAP: usize = 128;
/// Cap on in-memory lyrics entries.
const LYRICS_RAM_CAP: usize = 256;

static ATOMIC_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct CatalogCache {
    songs: HashMap<String, (Instant, Song)>,
    library_playlists: Option<(Instant, Vec<PlaylistSummary>)>,
    library_artists: Option<(Instant, Vec<ArtistSummary>)>,
    library_albums: Option<(Instant, Vec<AlbumSummary>)>,
    liked_songs: Option<(Instant, Vec<Song>)>,
    made_for_you: Option<(Instant, Vec<PlaylistSummary>)>,
    recently_played: Option<(Instant, usize, Vec<Song>)>,
    top_artists: Option<(Instant, Vec<ArtistSummary>)>,
    playlist_songs: HashMap<String, (Instant, Vec<Song>)>,
    album_songs: HashMap<String, (Instant, Vec<Song>)>,
    library_artist_albums: HashMap<String, (Instant, Vec<AlbumSummary>)>,
    artist_top_songs: HashMap<String, (Instant, Vec<Song>)>,
    artist_albums: HashMap<String, (Instant, Vec<AlbumSummary>)>,
    similar_artists: HashMap<String, (Instant, Vec<ArtistSummary>)>,
    lyrics: HashMap<String, (Instant, Option<Lyrics>)>,
    artwork: HashMap<String, (Instant, Vec<u8>)>,
}

fn insert_bounded_timed<V>(
    map: &mut HashMap<String, (Instant, V)>,
    key: String,
    value: V,
    cap: usize,
    ttl: Option<Duration>,
) {
    let now = Instant::now();
    if map.len() >= cap && !map.contains_key(&key) {
        if let Some(ttl) = ttl {
            map.retain(|_, (ts, _)| ts.elapsed() < ttl);
        }
        if map.len() >= cap {
            let evict_count = (cap / 2).max(1);
            let mut ages: Vec<(Instant, String)> =
                map.iter().map(|(k, (ts, _))| (*ts, k.clone())).collect();
            ages.sort_by_key(|(ts, _)| *ts);
            for (_, victim) in ages.into_iter().take(evict_count) {
                map.remove(&victim);
            }
        }
    }
    map.insert(key, (now, value));
}

/// Endpoints melba-tui calls, all on `mk`: what the GUI's `catalog_answer`
/// answers plus the two library reads the web token accepts (library
/// search and a library artist's albums — verified live, see report).
#[derive(Clone)]
pub(crate) struct Catalog {
    pub(crate) mk: Arc<MusicKit>,
    cache: Arc<RwLock<CatalogCache>>,
    events: Arc<Mutex<Vec<BackendEvent>>>,
    /// Serializes Apple Music write operations (favorites, playlist mutations)
    /// across the parallel catalog worker pool so concurrent requests cannot
    /// reorder or race on read-modify-write sequences.
    write_lock: Arc<Mutex<()>>,
}

impl Catalog {
    pub(crate) fn new(mk: Arc<MusicKit>) -> Self {
        let mut cache = CatalogCache::default();
        if mk.is_apple_hosts() {
            seed_from_melba_disk_cache(&mut cache);
        }
        Self {
            mk,
            cache: Arc::new(RwLock::new(cache)),
            events: Arc::new(Mutex::new(Vec::new())),
            write_lock: Arc::new(Mutex::new(())),
        }
    }

    fn push_event(&self, event: BackendEvent) {
        let mut events = self.events.lock();
        if !events.contains(&event) {
            events.push(event);
        }
    }

    pub(crate) fn take_events(&self) -> Vec<BackendEvent> {
        std::mem::take(&mut *self.events.lock())
    }

    pub(crate) fn cache_songs(&self, songs: &[Song]) {
        let mut cache = self.cache.write();
        for s in songs {
            if !s.file.is_empty() {
                insert_bounded_timed(
                    &mut cache.songs,
                    s.file.clone(),
                    s.clone(),
                    SONGS_RAM_CAP,
                    None,
                );
            }
        }
    }

    /// Overlay any cached Apple Music metadata onto a daemon queue row
    /// (preserving the row's `id`, `file`, and any already-known daemon fields
    /// such as a local `file://` cover cache URL).
    pub(crate) fn apply_cache(&self, song: &mut Song) {
        let cache = self.cache.read();
        if let Some((_, meta)) = cache.songs.get(&song.file) {
            merge_song_metadata(song, meta);
        }
    }

    /// Overlay cached metadata onto every song in a slice under a single read lock.
    pub(crate) fn apply_cache_batch(&self, songs: &mut [Song]) {
        let cache = self.cache.read();
        for song in songs {
            if let Some((_, meta)) = cache.songs.get(&song.file) {
                merge_song_metadata(song, meta);
            }
        }
    }

    /// Batch-hydrate full Apple Music metadata (title, artist, album, duration,
    /// artwork) for any `stream:<numeric>` / `preview:<numeric>` URIs not yet
    /// present in the shared cache.
    pub(crate) fn hydrate_songs(&self, uris: &[String]) -> Result<HashMap<String, Song>> {
        let mut out = HashMap::new();
        let mut missing_ids = Vec::new();
        let mut seen_ids = HashSet::new();
        {
            let cache = self.cache.read();
            for uri in uris {
                let Some(id) = catalog_song_id(uri) else {
                    continue;
                };
                let canonical = format!("stream:{id}");
                if let Some((_, found)) = cache.songs.get(&canonical) {
                    out.insert(uri.clone(), found.clone());
                } else if seen_ids.insert(id.to_owned()) {
                    missing_ids.push(id.to_owned());
                }
            }
        }
        if !missing_ids.is_empty() {
            let fetched = self.mk.songs_by_ids(&missing_ids)?;
            self.cache_songs(&fetched);
            let by_file: HashMap<String, Song> =
                fetched.into_iter().map(|s| (s.file.clone(), s)).collect();
            for uri in uris {
                if out.contains_key(uri) {
                    continue;
                }
                if let Some(id) = catalog_song_id(uri)
                    && let Some(found) = by_file.get(&format!("stream:{id}"))
                {
                    out.insert(uri.clone(), found.clone());
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn is_favorite(&self, uris: &[String]) -> Result<Vec<bool>> {
        self.mk.contains(uris)
    }

    pub(crate) fn set_favorite(&self, uris: &[String], favorite: bool) -> Result<()> {
        let _guard = self.write_lock.lock();
        let res = if favorite {
            self.mk.save(uris)
        } else {
            self.mk.unsave(uris)
        };
        if res.is_ok() {
            self.cache.write().liked_songs = None;
        }
        res
    }

    pub(crate) fn add_to_playlist(&self, playlist_id: &str, uris: &[String]) -> Result<()> {
        let _guard = self.write_lock.lock();
        self.mk.playlist_add(playlist_id, uris)?;
        self.cache.write().playlist_songs.remove(playlist_id);
        self.push_event(BackendEvent::StoredPlaylist);
        Ok(())
    }

    pub(crate) fn create_playlist(&self, name: &str) -> Result<PlaylistSummary> {
        let _guard = self.write_lock.lock();
        let created = self.mk.playlist_create(name, "")?;
        self.cache.write().library_playlists = None;
        self.push_event(BackendEvent::StoredPlaylist);
        Ok(created)
    }

    pub(crate) fn remove_from_playlist(&self, playlist_id: &str, uris: &[String]) -> Result<()> {
        let _guard = self.write_lock.lock();
        self.mk.playlist_remove(playlist_id, uris)?;
        self.cache.write().playlist_songs.remove(playlist_id);
        self.push_event(BackendEvent::StoredPlaylist);
        Ok(())
    }

    pub(crate) fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        let _guard = self.write_lock.lock();
        self.mk.playlist_delete(playlist_id)?;
        let mut c = self.cache.write();
        c.library_playlists = None;
        c.playlist_songs.remove(playlist_id);
        drop(c);
        self.push_event(BackendEvent::StoredPlaylist);
        Ok(())
    }

    pub(crate) fn library_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        if let Some((at, list)) = &self.cache.read().library_playlists
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let list: Vec<PlaylistSummary> = self
            .mk
            .me_get_all("/library/playlists", &[("limit", "50")])?
            .iter()
            .map(map::playlist_summary)
            .collect();
        self.cache.write().library_playlists = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    pub(crate) fn playlist_songs(&self, playlist_id: &str) -> Result<Vec<Song>> {
        if let Some((at, songs)) = self.cache.read().playlist_songs.get(playlist_id)
            && at.elapsed() < LIST_TTL
        {
            return Ok(songs.clone());
        }
        let songs = if playlist_id.starts_with("p.") {
            map::songs(&self.mk.me_get_all(
                &format!("/library/playlists/{playlist_id}/tracks"),
                &[("limit", "100")],
            )?)
        } else {
            let mut v = self.mk.get(
                &format!("/playlists/{playlist_id}"),
                &[("extend", "audioVariants")],
            )?;
            let mut tracks = Vec::new();
            for _ in 0..crate::musickit::MAX_PAGES {
                tracks.extend(
                    v["data"][0]["relationships"]["tracks"]["data"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default(),
                );
                let Some(next) = v["data"][0]["relationships"]["tracks"]["next"]
                    .as_str()
                    .filter(|s| s.starts_with("/v1/"))
                else {
                    break;
                };
                v = self.mk.get_abs(next)?;
            }
            map::songs(&tracks)
        };
        self.cache_songs(&songs);
        insert_bounded_timed(
            &mut self.cache.write().playlist_songs,
            playlist_id.to_owned(),
            songs.clone(),
            LIST_MAP_RAM_CAP,
            Some(LIST_TTL),
        );
        Ok(songs)
    }

    pub(crate) fn library_artists(&self) -> Result<Vec<ArtistSummary>> {
        if let Some((at, list)) = &self.cache.read().library_artists
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let mut seen = HashSet::new();
        let list: Vec<ArtistSummary> = self
            .mk
            .me_get_all(
                "/library/artists",
                &[("limit", "100"), ("include", "catalog")],
            )?
            .iter()
            .map(map::artist_summary)
            .filter(|a| !a.id.is_empty() && seen.insert(a.id.clone()))
            .collect();
        self.cache.write().library_artists = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    pub(crate) fn library_albums(&self) -> Result<Vec<AlbumSummary>> {
        if let Some((at, list)) = &self.cache.read().library_albums
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let mut seen = HashSet::new();
        let list: Vec<AlbumSummary> = self
            .mk
            .me_get_all(
                "/library/albums",
                &[("limit", "100"), ("include", "catalog")],
            )?
            .iter()
            .map(map::album_summary)
            .filter(|a| !a.id.is_empty() && seen.insert(a.id.clone()))
            .collect();
        self.cache.write().library_albums = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    /// A library artist's own albums (`r.` artist ids read their
    /// relationships; other ids fall back to filtering the library list).
    pub(crate) fn library_artist_albums(
        &self,
        artist: &ArtistSummary,
    ) -> Result<Vec<AlbumSummary>> {
        if let Some((at, list)) = self.cache.read().library_artist_albums.get(&artist.id)
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let list: Vec<AlbumSummary> = if artist.id.starts_with("r.") {
            self.mk
                .me_get_all(
                    &format!("/library/artists/{}/albums", artist.id),
                    &[("limit", "100")],
                )?
                .iter()
                .map(map::album_summary)
                .collect()
        } else {
            self.library_albums()?
                .into_iter()
                .filter(|a| a.artist == artist.name)
                .collect()
        };
        insert_bounded_timed(
            &mut self.cache.write().library_artist_albums,
            artist.id.clone(),
            list.clone(),
            LIST_MAP_RAM_CAP,
            Some(LIST_TTL),
        );
        Ok(list)
    }

    /// `l.` album ids read their library tracks; catalog albums embed
    /// theirs (`extend=audioVariants`) and follow `relationships.tracks.next`.
    pub(crate) fn album_songs(&self, album_id: &str) -> Result<Vec<Song>> {
        if let Some((at, songs)) = self.cache.read().album_songs.get(album_id)
            && at.elapsed() < LIST_TTL
        {
            return Ok(songs.clone());
        }
        let songs = if album_id.starts_with("l.") {
            map::songs(&self.mk.me_get_all(
                &format!("/library/albums/{album_id}/tracks"),
                &[("limit", "100")],
            )?)
        } else {
            let v = self.mk.get(
                &format!("/albums/{album_id}"),
                &[("extend", "audioVariants")],
            )?;
            let mut tracks = v["data"][0]["relationships"]["tracks"]["data"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let mut next = v["data"][0]["relationships"]["tracks"]["next"]
                .as_str()
                .filter(|s| s.starts_with("/v1/"))
                .map(str::to_string);
            for _ in 1..crate::musickit::MAX_PAGES {
                let Some(path) = next.take() else {
                    break;
                };
                let page = self.mk.get_abs(&path)?;
                tracks.extend(page["data"].as_array().cloned().unwrap_or_default());
                next = page["next"]
                    .as_str()
                    .filter(|s| s.starts_with("/v1/"))
                    .map(str::to_string);
            }
            map::songs(&tracks)
        };
        self.cache_songs(&songs);
        insert_bounded_timed(
            &mut self.cache.write().album_songs,
            album_id.to_owned(),
            songs.clone(),
            LIST_MAP_RAM_CAP,
            Some(LIST_TTL),
        );
        Ok(songs)
    }

    pub(crate) fn search(
        &self,
        query: &str,
        scope: crate::model::SearchScope,
        kind: crate::model::SearchKind,
    ) -> Result<crate::model::SearchResults> {
        use crate::model::{SearchKind, SearchResults, SearchScope};
        let mut out = SearchResults::default();
        match scope {
            SearchScope::Catalog => {
                let (types, limit) = match kind {
                    SearchKind::All => ("songs,albums,artists,playlists", "10"),
                    SearchKind::Songs => ("songs", "25"),
                    SearchKind::Albums => ("albums", "25"),
                    SearchKind::Artists => ("artists", "25"),
                    SearchKind::Playlists => ("playlists", "25"),
                };
                let v = self.mk.get(
                    "/search",
                    &[
                        ("term", query),
                        ("types", types),
                        ("limit", limit),
                        ("extend", "audioVariants"),
                    ],
                )?;
                let r = &v["results"];
                if matches!(kind, SearchKind::All | SearchKind::Songs) {
                    out.songs =
                        map::songs(r["songs"]["data"].as_array().map_or(&[][..], Vec::as_slice));
                    self.cache_songs(&out.songs);
                }
                if matches!(kind, SearchKind::All | SearchKind::Albums) {
                    out.albums = r["albums"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::album_summary).collect())
                        .unwrap_or_default();
                }
                if matches!(kind, SearchKind::All | SearchKind::Artists) {
                    out.artists = r["artists"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::artist_summary).collect())
                        .unwrap_or_default();
                }
                if matches!(kind, SearchKind::All | SearchKind::Playlists) {
                    out.playlists = r["playlists"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::playlist_summary).collect())
                        .unwrap_or_default();
                }
            }
            SearchScope::Library => {
                let (types, limit) = match kind {
                    SearchKind::All => (
                        "library-songs,library-albums,library-artists,library-playlists",
                        "10",
                    ),
                    SearchKind::Songs => ("library-songs", "25"),
                    SearchKind::Albums => ("library-albums", "25"),
                    SearchKind::Artists => ("library-artists", "25"),
                    SearchKind::Playlists => ("library-playlists", "25"),
                };
                let v = self.mk.me_get(
                    "/library/search",
                    &[("term", query), ("types", types), ("limit", limit)],
                )?;
                let r = &v["results"];
                if matches!(kind, SearchKind::All | SearchKind::Songs) {
                    out.songs = map::songs(
                        r["library-songs"]["data"]
                            .as_array()
                            .map_or(&[][..], Vec::as_slice),
                    );
                    self.cache_songs(&out.songs);
                }
                if matches!(kind, SearchKind::All | SearchKind::Albums) {
                    out.albums = r["library-albums"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::album_summary).collect())
                        .unwrap_or_default();
                }
                if matches!(kind, SearchKind::All | SearchKind::Artists) {
                    out.artists = r["library-artists"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::artist_summary).collect())
                        .unwrap_or_default();
                }
                if matches!(kind, SearchKind::All | SearchKind::Playlists) {
                    out.playlists = r["library-playlists"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::playlist_summary).collect())
                        .unwrap_or_default();
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn recently_played(&self, limit: usize) -> Result<Vec<Song>> {
        if let Some((at, cached_limit, songs)) = &self.cache.read().recently_played
            && at.elapsed() < Duration::from_secs(15)
            && *cached_limit >= limit
        {
            return Ok(songs.iter().take(limit).cloned().collect());
        }
        // 25 per page; follow `next` only until `limit` songs are collected.
        let mut songs = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..crate::musickit::MAX_PAGES {
            let remaining = limit.saturating_sub(songs.len());
            if remaining == 0 {
                break;
            }
            let l = remaining.min(25).to_string();
            let v = match &next {
                Some(p) => self.mk.me_get(p, &[])?,
                None => self
                    .mk
                    .me_get("/recent/played/tracks", &[("limit", l.as_str())])?,
            };
            songs.extend(map::songs(
                v["data"].as_array().map_or(&[][..], Vec::as_slice),
            ));
            next = v["next"]
                .as_str()
                .and_then(|s| s.strip_prefix("/v1/me").map(str::to_string));
            if next.is_none() {
                break;
            }
        }
        songs.truncate(limit);
        self.cache_songs(&songs);
        self.cache.write().recently_played = Some((Instant::now(), limit, songs.clone()));
        Ok(songs)
    }

    pub(crate) fn liked_songs(&self) -> Result<Vec<Song>> {
        if let Some((at, songs)) = &self.cache.read().liked_songs
            && at.elapsed() < LIST_TTL
        {
            return Ok(songs.clone());
        }
        let songs = map::songs(&self.mk.me_get_all("/library/songs", &[("limit", "100")])?);
        self.cache_songs(&songs);
        self.cache.write().liked_songs = Some((Instant::now(), songs.clone()));
        Ok(songs)
    }

    pub(crate) fn made_for_you(&self) -> Result<Vec<PlaylistSummary>> {
        if let Some((at, list)) = &self.cache.read().made_for_you
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let v = self.mk.me_get("/recommendations", &[("limit", "10")])?;
        let mut seen = HashSet::new();
        let list: Vec<PlaylistSummary> = v["data"]
            .as_array()
            .map(|recs| {
                recs.iter()
                    .flat_map(|rec| {
                        rec["relationships"]["contents"]["data"]
                            .as_array()
                            .into_iter()
                            .flatten()
                    })
                    .filter(|d| d["type"].as_str() == Some("playlists"))
                    .map(map::playlist_summary)
                    .filter(|p| !p.id.is_empty() && seen.insert(p.id.clone()))
                    .collect()
            })
            .unwrap_or_default();
        self.cache.write().made_for_you = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    /// Personalized artist stations carry `ra.<artist-id>` ids; the numeric
    /// suffix is the catalog artist id (deduplicated and capped at 50).
    pub(crate) fn top_artists(&self) -> Result<Vec<ArtistSummary>> {
        if let Some((at, list)) = &self.cache.read().top_artists
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let v = self.mk.me_get("/recommendations", &[])?;
        let mut seen = HashSet::new();
        let ids: Vec<String> = v["data"]
            .as_array()
            .map(|groups| {
                groups
                    .iter()
                    .flat_map(|g| {
                        g["relationships"]["contents"]["data"]
                            .as_array()
                            .into_iter()
                            .flatten()
                    })
                    .filter(|c| c["type"] == "stations")
                    .filter_map(|c| c["id"].as_str()?.strip_prefix("ra.").map(str::to_string))
                    .filter(|id| id.chars().all(|c| c.is_ascii_digit()))
                    .filter(|id| seen.insert(id.clone()))
                    .take(50)
                    .collect()
            })
            .unwrap_or_default();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids = ids.join(",");
        let v = self.mk.get("/artists", &[("ids", ids.as_str())])?;
        let list: Vec<ArtistSummary> = v["data"]
            .as_array()
            .map(|d| d.iter().map(map::artist_summary).collect())
            .unwrap_or_default();
        self.cache.write().top_artists = Some((Instant::now(), list.clone()));
        Ok(list)
    }

    pub(crate) fn artist_top_songs(&self, artist_id: &str) -> Result<Vec<Song>> {
        if let Some((at, songs)) = self.cache.read().artist_top_songs.get(artist_id)
            && at.elapsed() < LIST_TTL
        {
            return Ok(songs.clone());
        }
        let v = self
            .mk
            .get(&format!("/artists/{artist_id}"), &[("views", "top-songs")])?;
        let songs = map::songs(
            v["data"][0]["views"]["top-songs"]["data"]
                .as_array()
                .map_or(&[][..], Vec::as_slice),
        );
        self.cache_songs(&songs);
        insert_bounded_timed(
            &mut self.cache.write().artist_top_songs,
            artist_id.to_owned(),
            songs.clone(),
            LIST_MAP_RAM_CAP,
            Some(LIST_TTL),
        );
        Ok(songs)
    }

    /// Full Apple Music artist discography across full albums, singles/EPs,
    /// live albums, and compilations, deduplicated by album id.
    pub(crate) fn artist_albums(&self, artist_id: &str) -> Result<Vec<AlbumSummary>> {
        if let Some((at, list)) = self.cache.read().artist_albums.get(artist_id)
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let v = self.mk.get(
            &format!("/artists/{artist_id}"),
            &[(
                "views",
                "full-albums,singles,live-albums,compilation-albums",
            )],
        )?;
        let views = &v["data"][0]["views"];
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for (view_key, kind) in [
            ("full-albums", None),
            ("singles", Some("Single")),
            ("live-albums", Some("Live")),
            ("compilation-albums", Some("Compilation")),
        ] {
            for d in views[view_key]["data"].as_array().into_iter().flatten() {
                let album = map::album_summary_with_kind(d, kind);
                if !album.id.is_empty() && seen.insert(album.id.clone()) {
                    out.push(album);
                }
            }
        }
        insert_bounded_timed(
            &mut self.cache.write().artist_albums,
            artist_id.to_owned(),
            out.clone(),
            LIST_MAP_RAM_CAP,
            Some(LIST_TTL),
        );
        Ok(out)
    }

    /// Related artists on Apple Music (`/artists/{id}/view/similar-artists`).
    pub(crate) fn similar_artists(&self, artist_id: &str) -> Result<Vec<ArtistSummary>> {
        if let Some((at, list)) = self.cache.read().similar_artists.get(artist_id)
            && at.elapsed() < LIST_TTL
        {
            return Ok(list.clone());
        }
        let v = self
            .mk
            .get(&format!("/artists/{artist_id}/view/similar-artists"), &[])?;
        let mut seen = HashSet::new();
        let list: Vec<ArtistSummary> = v["data"]
            .as_array()
            .map(|d| {
                d.iter()
                    .map(map::artist_summary)
                    .filter(|a| !a.id.is_empty() && seen.insert(a.id.clone()))
                    .collect()
            })
            .unwrap_or_default();
        insert_bounded_timed(
            &mut self.cache.write().similar_artists,
            artist_id.to_owned(),
            list.clone(),
            LIST_MAP_RAM_CAP,
            Some(LIST_TTL),
        );
        Ok(list)
    }

    pub(crate) fn lyrics(&self, song: &Song) -> Result<Option<Lyrics>> {
        let Some(id) = song.file.strip_prefix("stream:") else {
            return Ok(None);
        };
        if let Some((_, cached)) = self.cache.read().lyrics.get(id) {
            return Ok(cached.clone());
        }
        let fetched = self.mk.lyrics(id)?;
        insert_bounded_timed(
            &mut self.cache.write().lyrics,
            id.to_owned(),
            fetched.clone(),
            LYRICS_RAM_CAP,
            None,
        );
        Ok(fetched)
    }

    /// Resolve album artwork:
    /// 1. Local `file://` daemon cover cache
    /// 2. In-memory artwork cache
    /// 3. Shared Melba disk artwork cache (`~/.cache/melba/art/<sha1(url)>`)
    /// 4. Unauthenticated HTTPS CDN fetch (written back atomically to the shared disk cache)
    pub(crate) fn album_art(&self, song: &Song) -> Result<Option<Vec<u8>>> {
        let Some(url) = song
            .metadata
            .get("art_url")
            .map(|t| t.first().to_owned())
            .filter(|u| !u.is_empty())
        else {
            return Ok(None);
        };
        if let Some(path) = url.strip_prefix("file://") {
            return Ok(std::fs::read(path).ok());
        }
        if let Some((_, bytes)) = self.cache.read().artwork.get(&url) {
            return Ok(Some(bytes.clone()));
        }
        let disk_path = self
            .mk
            .is_apple_hosts()
            .then(melba_core::art_cache_dir)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(melba_core::art_cache_filename(&url)));
        if let Some(path) = &disk_path
            && let Ok(bytes) = std::fs::read(path)
            && !bytes.is_empty()
        {
            self.store_artwork_ram(&url, &bytes);
            return Ok(Some(bytes));
        }
        let bytes = self.mk.artwork_bytes(&url)?;
        if let Some(path) = &disk_path {
            write_atomic_cache(path, &bytes);
        }
        self.store_artwork_ram(&url, &bytes);
        Ok(Some(bytes))
    }

    fn store_artwork_ram(&self, url: &str, bytes: &[u8]) {
        insert_bounded_timed(
            &mut self.cache.write().artwork,
            url.to_owned(),
            bytes.to_vec(),
            ARTWORK_RAM_CAP,
            None,
        );
    }
}

fn write_atomic_cache(path: &std::path::Path, bytes: &[u8]) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let seq = ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        "{}.part.{}.{}",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("art"),
        std::process::id(),
        seq
    );
    let tmp = path.with_file_name(tmp_name);
    if std::fs::write(&tmp, bytes).is_ok() {
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Warm-load playlists from Melba GUI's existing on-disk account cache
/// (`~/.cache/melba/accounts/<id>/library.json`) when present so switching to
/// the Playlists tab on cold start is 0ms instant while live refreshes catch up.
fn seed_from_melba_disk_cache(cache: &mut CatalogCache) {
    let root = melba_core::accounts_cache_dir();
    if !root.is_absolute() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    let latest_dir = entries
        .filter_map(std::result::Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    let Some(dir) = latest_dir else {
        return;
    };
    if let Ok(bytes) = std::fs::read(dir.join("library.json"))
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && let Some(arr) = v["data"].as_array()
    {
        let playlists: Vec<PlaylistSummary> = arr
            .iter()
            .filter_map(|p| {
                let id = p["id"].as_str().filter(|s| !s.is_empty())?.to_owned();
                let name = p["name"].as_str().unwrap_or_default().to_owned();
                let can_edit = p["can_edit"]
                    .as_bool()
                    .unwrap_or_else(|| id.starts_with("p."));
                let curator = p["owner"]["display_name"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                Some(PlaylistSummary {
                    id,
                    name,
                    can_edit,
                    curator,
                })
            })
            .collect();
        if !playlists.is_empty() {
            // Seed with a short effective TTL (60s left) so cold start is 0ms
            // while background refreshes stay timely.
            let warm_at = Instant::now()
                .checked_sub(LIST_TTL.saturating_sub(Duration::from_secs(60)))
                .unwrap_or_else(Instant::now);
            cache.library_playlists = Some((warm_at, playlists));
        }
    }
}

/// The [`Lane::Catalog`](crate::backend::Lane) backend: same Apple Music
/// surface, and every player/queue method refuses — reaching one is a
/// routing bug, not a user state.
pub(crate) struct CatalogLane {
    catalog: Catalog,
}

impl CatalogLane {
    pub(crate) fn new(catalog: Catalog) -> Self {
        Self { catalog }
    }
}

fn player_op<T>() -> Result<T> {
    log::error!("player operation reached the catalog lane");
    bail!("internal: player operation on the catalog lane")
}

impl Backend for CatalogLane {
    fn version(&self) -> crate::shared::version::Version {
        crate::shared::version::Version::new(0, 0, 0)
    }

    fn get_status(&mut self) -> Result<crate::model::Status> {
        player_op()
    }
    fn get_current_song(&mut self) -> Result<Option<Song>> {
        player_op()
    }
    fn playlist_info(&mut self) -> Result<Option<Vec<Song>>> {
        player_op()
    }
    fn take_events(&mut self) -> Vec<BackendEvent> {
        self.catalog.take_events()
    }

    fn lyrics(&mut self, song: &Song) -> Result<Option<Lyrics>> {
        self.catalog.lyrics(song)
    }
    fn album_art(&mut self, song: &Song) -> Result<Option<Vec<u8>>> {
        self.catalog.album_art(song)
    }

    fn play(&mut self) -> Result<()> {
        player_op()
    }
    fn play_pos(&mut self, _: usize) -> Result<()> {
        player_op()
    }
    fn play_id(&mut self, _: u32) -> Result<()> {
        player_op()
    }
    fn pause(&mut self, _: bool) -> Result<()> {
        player_op()
    }
    fn toggle_pause(&mut self) -> Result<()> {
        player_op()
    }
    fn stop(&mut self) -> Result<()> {
        player_op()
    }
    fn next(&mut self) -> Result<()> {
        player_op()
    }
    fn prev(&mut self) -> Result<()> {
        player_op()
    }
    fn seek_current(&mut self, _: crate::model::ValueChange) -> Result<()> {
        player_op()
    }
    fn seek_current_ms(&mut self, _: u64) -> Result<()> {
        player_op()
    }
    fn volume(&mut self, _: crate::model::ValueChange) -> Result<()> {
        player_op()
    }
    fn set_volume(&mut self, _: crate::model::Volume) -> Result<()> {
        player_op()
    }
    fn set_repeat(&mut self, _: crate::model::RepeatMode) -> Result<()> {
        player_op()
    }
    fn random(&mut self, _: bool) -> Result<()> {
        player_op()
    }

    fn is_favorite(&mut self, uris: &[String]) -> Result<Vec<bool>> {
        self.catalog.is_favorite(uris)
    }
    fn set_favorite(&mut self, uris: &[String], favorite: bool) -> Result<()> {
        self.catalog.set_favorite(uris, favorite)
    }
    fn library_playlists(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.catalog.library_playlists()
    }
    fn add_to_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.catalog.add_to_playlist(playlist_id, uris)
    }
    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        self.catalog.create_playlist(name)
    }
    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>> {
        self.catalog.playlist_songs(playlist_id)
    }
    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.catalog.remove_from_playlist(playlist_id, uris)
    }
    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()> {
        self.catalog.delete_playlist(playlist_id)
    }
    fn playlist_duplicates(&mut self, playlist_id: &str, uris: &[String]) -> Result<Vec<String>> {
        self.catalog.mk.playlist_duplicates(playlist_id, uris)
    }

    fn library_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.catalog.library_artists()
    }
    fn library_albums(&mut self) -> Result<Vec<AlbumSummary>> {
        self.catalog.library_albums()
    }
    fn library_artist_albums(&mut self, artist: &ArtistSummary) -> Result<Vec<AlbumSummary>> {
        self.catalog.library_artist_albums(artist)
    }
    fn album_songs(&mut self, album_id: &str) -> Result<Vec<Song>> {
        self.catalog.album_songs(album_id)
    }
    fn search(
        &mut self,
        query: &str,
        scope: crate::model::SearchScope,
        kind: crate::model::SearchKind,
    ) -> Result<crate::model::SearchResults> {
        self.catalog.search(query, scope, kind)
    }
    fn recently_played(&mut self, limit: usize) -> Result<Vec<Song>> {
        self.catalog.recently_played(limit)
    }
    fn liked_songs(&mut self) -> Result<Vec<Song>> {
        self.catalog.liked_songs()
    }
    fn made_for_you(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.catalog.made_for_you()
    }
    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.catalog.top_artists()
    }
    fn artist_top_songs(&mut self, artist_id: &str) -> Result<Vec<Song>> {
        self.catalog.artist_top_songs(artist_id)
    }
    fn artist_albums(&mut self, artist_id: &str) -> Result<Vec<AlbumSummary>> {
        self.catalog.artist_albums(artist_id)
    }
    fn similar_artists(&mut self, artist_id: &str) -> Result<Vec<ArtistSummary>> {
        self.catalog.similar_artists(artist_id)
    }
    fn hydrate_songs(&mut self, uris: &[String]) -> Result<HashMap<String, Song>> {
        self.catalog.hydrate_songs(uris)
    }

    fn delete_from_queue(&mut self, _: Vec<u32>) -> Result<()> {
        player_op()
    }
    fn move_in_queue(&mut self, _: usize, _: usize) -> Result<()> {
        player_op()
    }
    fn swap_in_queue(&mut self, _: usize, _: usize) -> Result<()> {
        player_op()
    }
    fn add_to_queue(&mut self, _: &str, _: Option<crate::model::QueuePosition>) -> Result<()> {
        player_op()
    }
    fn play_next(&mut self, _: &str) -> Result<()> {
        player_op()
    }
    fn append_to_queue(&mut self, _: &[String]) -> Result<()> {
        player_op()
    }
    fn replace_queue(&mut self, _: &[String], _: Option<usize>) -> Result<()> {
        player_op()
    }
    fn clear_queue(&mut self) -> Result<()> {
        player_op()
    }
    /// Resolving catalog items is a catalog-lane read, but the queue edits
    /// themselves belong to the player lane — refuse the whole operation.
    fn enqueue_multiple(
        &mut self,
        _: Vec<crate::model::Enqueue>,
        _: Option<usize>,
        _: Option<crate::model::QueuePosition>,
        _: bool,
    ) -> Result<()> {
        player_op()
    }
    fn delete_multiple(&mut self, items: Vec<Delete>) -> Result<()> {
        for item in items {
            match item {
                Delete::Playlist { id } => self.delete_playlist(&id)?,
                Delete::PlaylistItems { playlist_id, uris } => {
                    self.remove_from_playlist(&playlist_id, &uris)?;
                }
            }
        }
        Ok(())
    }

    fn catalog_lane(&mut self) -> Option<Box<dyn Backend + Send>> {
        None
    }
}

/// Extract a numeric Apple Music catalog song id from `stream:<id>` or
/// `preview:<id>`. Library ids (`i.*`) and local file URIs return `None`.
pub(crate) fn catalog_song_id(uri: &str) -> Option<&str> {
    let id = uri
        .strip_prefix("stream:")
        .or_else(|| uri.strip_prefix("preview:"))?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// Merge richer Apple Music catalog metadata onto a queue/current `Song`,
/// keeping its queue `id`, `file`, and any local `file://` artwork already set.
pub(crate) fn merge_song_metadata(dst: &mut Song, src: &Song) {
    if dst.duration.is_none()
        && let Some(d) = src.duration
    {
        dst.duration = Some(d);
    }
    for (key, val) in &src.metadata {
        match key.as_str() {
            // Catalog title/artist/album supersede daemon queue placeholders
            // (which often concatenate "Artist – Title" or omit album/artist).
            "title" | "artist" | "album" => {
                dst.metadata.insert(key.clone(), val.clone());
            }
            "art_url" => {
                let keep_local = dst
                    .metadata
                    .get("art_url")
                    .is_some_and(|v| v.first().starts_with("file://"));
                if !keep_local {
                    dst.metadata.insert(key.clone(), val.clone());
                }
            }
            _ => {
                dst.metadata
                    .entry(key.clone())
                    .or_insert_with(|| val.clone());
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn bounded_timed_cache_evicts_oldest_entries_when_full() {
        let mut map: HashMap<String, (Instant, usize)> = HashMap::new();
        for i in 0..8 {
            insert_bounded_timed(&mut map, format!("k{i}"), i, 4, None);
        }
        assert!(map.len() <= 4);
        assert!(map.contains_key("k7"), "newest insert must stay cached");
    }

    #[test]
    fn write_atomic_cache_survives_concurrent_writers_without_corruption() {
        let base = std::env::temp_dir().join(format!(
            "melba-tui-atomic-cache-{}-{}",
            std::process::id(),
            ATOMIC_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let target = base.join("cover.bin");
        let payload_a = vec![0xAAu8; 4096];
        let payload_b = vec![0xBBu8; 4096];
        std::thread::scope(|s| {
            for i in 0..8 {
                let p = target.clone();
                let data = if i % 2 == 0 {
                    payload_a.clone()
                } else {
                    payload_b.clone()
                };
                s.spawn(move || {
                    for _ in 0..10 {
                        write_atomic_cache(&p, &data);
                    }
                });
            }
        });
        let final_bytes = std::fs::read(&target).unwrap();
        assert!(
            final_bytes == payload_a || final_bytes == payload_b,
            "atomic cache file must contain an intact payload, never mixed bytes"
        );
        // No leftover .part.* temp files remain in the cache directory.
        let leftover = std::fs::read_dir(&base)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".part."))
            .count();
        assert_eq!(leftover, 0);
        let _ = std::fs::remove_dir_all(&base);
    }
}
