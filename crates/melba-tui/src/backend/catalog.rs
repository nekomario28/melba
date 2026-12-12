// Melba-side file (no upstream counterpart): the Apple Music half of the
// `Backend` surface, shared by `Melbad` (player lane — catalog methods call
// it directly) and `CatalogLane` (the backend serving `Lane::Catalog`,
// which refuses player operations). Thin glue over `MusicKit` + `map`.
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use anyhow::{Result, bail};

use crate::{
    backend::Backend,
    model::{AlbumSummary, ArtistSummary, Delete, Lyrics, PlaylistSummary, Song},
    musickit::{MusicKit, map},
};

/// Endpoints melba-tui calls, all on `mk`: what the GUI's `catalog_answer`
/// answers plus the two library reads the web token accepts (library
/// search and a library artist's albums — verified live, see report).
#[derive(Clone)]
pub(crate) struct Catalog {
    pub(crate) mk: Arc<MusicKit>,
    /// Shared in-memory cache of hydrated Apple Music song metadata keyed by
    /// canonical URI (`stream:<catalog-id>`), shared between the player lane
    /// (`Melbad`) and `CatalogLane`.
    song_cache: Arc<Mutex<HashMap<String, Song>>>,
}

impl Catalog {
    pub(crate) fn new(mk: Arc<MusicKit>) -> Self {
        Self {
            mk,
            song_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub(crate) fn cache_songs(&self, songs: &[Song]) {
        if let Ok(mut cache) = self.song_cache.lock() {
            for s in songs {
                if !s.file.is_empty() {
                    cache.insert(s.file.clone(), s.clone());
                }
            }
        }
    }

    /// Overlay any cached Apple Music metadata onto a daemon queue row
    /// (preserving the row's `id`, `file`, and any already-known daemon fields
    /// such as a local `file://` cover cache URL).
    pub(crate) fn apply_cache(&self, song: &mut Song) {
        let cached = self
            .song_cache
            .lock()
            .ok()
            .and_then(|c| c.get(&song.file).cloned());
        if let Some(meta) = cached {
            merge_song_metadata(song, &meta);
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
            let cache = self.song_cache.lock().ok();
            for uri in uris {
                let Some(id) = catalog_song_id(uri) else {
                    continue;
                };
                let canonical = format!("stream:{id}");
                if let Some(found) = cache.as_ref().and_then(|c| c.get(&canonical).cloned()) {
                    out.insert(uri.clone(), found);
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
        if favorite {
            self.mk.save(uris)
        } else {
            self.mk.unsave(uris)
        }
    }

    pub(crate) fn library_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        Ok(self
            .mk
            .me_get_all("/library/playlists", &[("limit", "50")])?
            .iter()
            .map(map::playlist_summary)
            .collect())
    }

    pub(crate) fn playlist_songs(&self, playlist_id: &str) -> Result<Vec<Song>> {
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
        Ok(songs)
    }

    pub(crate) fn library_artists(&self) -> Result<Vec<ArtistSummary>> {
        let mut seen = std::collections::HashSet::new();
        Ok(self
            .mk
            .me_get_all(
                "/library/artists",
                &[("limit", "100"), ("include", "catalog")],
            )?
            .iter()
            .map(map::artist_summary)
            .filter(|a| !a.id.is_empty() && seen.insert(a.id.clone()))
            .collect())
    }

    pub(crate) fn library_albums(&self) -> Result<Vec<AlbumSummary>> {
        let mut seen = std::collections::HashSet::new();
        Ok(self
            .mk
            .me_get_all(
                "/library/albums",
                &[("limit", "100"), ("include", "catalog")],
            )?
            .iter()
            .map(map::album_summary)
            .filter(|a| !a.id.is_empty() && seen.insert(a.id.clone()))
            .collect())
    }

    /// A library artist's own albums (`r.` artist ids read their
    /// relationships; other ids fall back to filtering the library list).
    pub(crate) fn library_artist_albums(
        &self,
        artist: &ArtistSummary,
    ) -> Result<Vec<AlbumSummary>> {
        if artist.id.starts_with("r.") {
            return Ok(self
                .mk
                .me_get_all(
                    &format!("/library/artists/{}/albums", artist.id),
                    &[("limit", "100")],
                )?
                .iter()
                .map(map::album_summary)
                .collect());
        }
        Ok(self
            .library_albums()?
            .into_iter()
            .filter(|a| a.artist == artist.name)
            .collect())
    }

    /// `l.` album ids read their library tracks; catalog albums embed
    /// theirs (`extend=audioVariants`) and follow `relationships.tracks.next`.
    pub(crate) fn album_songs(&self, album_id: &str) -> Result<Vec<Song>> {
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
                // Only the kind the pane asked for (same shape as the
                // library scope below).
                let types = match kind {
                    SearchKind::Songs => "songs",
                    SearchKind::Albums => "albums",
                    SearchKind::Artists => "artists",
                    SearchKind::Playlists => "playlists",
                };
                let v = self.mk.get(
                    "/search",
                    &[
                        ("term", query),
                        ("types", types),
                        ("limit", "25"),
                        ("extend", "audioVariants"),
                    ],
                )?;
                let r = &v["results"];
                if matches!(kind, SearchKind::Songs) {
                    out.songs = map::songs(
                        r["songs"]["data"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default()
                            .as_slice(),
                    );
                }
                if matches!(kind, SearchKind::Albums) {
                    out.albums = r["albums"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::album_summary).collect())
                        .unwrap_or_default();
                }
                if matches!(kind, SearchKind::Artists) {
                    out.artists = r["artists"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::artist_summary).collect())
                        .unwrap_or_default();
                }
                if matches!(kind, SearchKind::Playlists) {
                    out.playlists = r["playlists"]["data"]
                        .as_array()
                        .map(|d| d.iter().map(map::playlist_summary).collect())
                        .unwrap_or_default();
                }
            }
            SearchScope::Library => {
                // Library search only serves the kind the pane asked for
                // (the same shape catalog answers).
                let (types, section) = match kind {
                    SearchKind::Songs => ("library-songs", "library-songs"),
                    SearchKind::Albums => ("library-albums", "library-albums"),
                    SearchKind::Artists => ("library-artists", "library-artists"),
                    SearchKind::Playlists => ("library-playlists", "library-playlists"),
                };
                let v = self.mk.me_get(
                    "/library/search",
                    &[("term", query), ("types", types), ("limit", "25")],
                )?;
                let data = v["results"][section]["data"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                match kind {
                    SearchKind::Songs => out.songs = map::songs(&data),
                    SearchKind::Albums => {
                        out.albums = data.iter().map(map::album_summary).collect();
                    }
                    SearchKind::Artists => {
                        out.artists = data.iter().map(map::artist_summary).collect();
                    }
                    SearchKind::Playlists => {
                        out.playlists = data.iter().map(map::playlist_summary).collect();
                    }
                }
            }
        }
        Ok(out)
    }

    pub(crate) fn recently_played(&self, limit: usize) -> Result<Vec<Song>> {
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
                v["data"].as_array().cloned().unwrap_or_default().as_slice(),
            ));
            next = v["next"]
                .as_str()
                .and_then(|s| s.strip_prefix("/v1/me").map(str::to_string));
            if next.is_none() {
                break;
            }
        }
        songs.truncate(limit);
        Ok(songs)
    }

    pub(crate) fn liked_songs(&self) -> Result<Vec<Song>> {
        Ok(map::songs(
            &self.mk.me_get_all("/library/songs", &[("limit", "100")])?,
        ))
    }

    pub(crate) fn made_for_you(&self) -> Result<Vec<PlaylistSummary>> {
        let v = self.mk.me_get("/recommendations", &[("limit", "10")])?;
        let mut seen = std::collections::HashSet::new();
        Ok(v["data"]
            .as_array()
            .map(|recs| {
                recs.iter()
                    .flat_map(|rec| {
                        rec["relationships"]["contents"]["data"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default()
                    })
                    .filter(|d| d["type"].as_str() == Some("playlists"))
                    .map(|d| map::playlist_summary(&d))
                    .filter(|p| !p.id.is_empty() && seen.insert(p.id.clone()))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// The play-history tail is the only personal song signal /v1/me
    /// exposes (`mk.top_tracks`): one page of 25, no `next` following.
    pub(crate) fn top_songs(&self) -> Result<Vec<Song>> {
        let v = self
            .mk
            .me_get("/recent/played/tracks", &[("limit", "25")])?;
        Ok(map::songs(
            v["data"].as_array().cloned().unwrap_or_default().as_slice(),
        ))
    }

    /// Personalized artist stations carry `ra.<artist-id>` ids; the numeric
    /// suffix is the catalog artist id (deduplicated and capped at 50).
    pub(crate) fn top_artists(&self) -> Result<Vec<ArtistSummary>> {
        let v = self.mk.me_get("/recommendations", &[])?;
        let mut seen = std::collections::HashSet::new();
        let ids: Vec<String> = v["data"]
            .as_array()
            .map(|groups| {
                groups
                    .iter()
                    .flat_map(|g| {
                        g["relationships"]["contents"]["data"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default()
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
        Ok(v["data"]
            .as_array()
            .map(|d| d.iter().map(map::artist_summary).collect())
            .unwrap_or_default())
    }

    /// Expand the first recommended playlist or album into tracks.
    pub(crate) fn recommendations(&self) -> Result<Vec<Song>> {
        let v = self.mk.me_get("/recommendations", &[])?;
        let groups = v["data"].as_array().cloned().unwrap_or_default();
        let mut pick = None;
        'outer: for g in &groups {
            for c in g["relationships"]["contents"]["data"]
                .as_array()
                .cloned()
                .unwrap_or_default()
            {
                let kind = c["type"].as_str().unwrap_or("");
                let id = c["id"].as_str().unwrap_or("");
                if !id.is_empty() && (kind == "playlists" || kind == "albums") {
                    pick = Some((kind.to_string(), id.to_string()));
                    break 'outer;
                }
            }
        }
        let Some((kind, id)) = pick else {
            return Ok(Vec::new());
        };
        let v = self
            .mk
            .get(&format!("/{kind}/{id}/tracks"), &[("limit", "25")])?;
        Ok(map::songs(
            v["data"].as_array().cloned().unwrap_or_default().as_slice(),
        ))
    }

    pub(crate) fn artist_top_songs(&self, artist_id: &str) -> Result<Vec<Song>> {
        let v = self
            .mk
            .get(&format!("/artists/{artist_id}"), &[("views", "top-songs")])?;
        Ok(map::songs(
            v["data"][0]["views"]["top-songs"]["data"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .as_slice(),
        ))
    }

    /// Full Apple Music artist discography across full albums, singles/EPs,
    /// live albums, and compilations, deduplicated by album id.
    pub(crate) fn artist_albums(&self, artist_id: &str) -> Result<Vec<AlbumSummary>> {
        let v = self.mk.get(
            &format!("/artists/{artist_id}"),
            &[(
                "views",
                "full-albums,singles,live-albums,compilation-albums",
            )],
        )?;
        let views = &v["data"][0]["views"];
        let mut seen = std::collections::HashSet::new();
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
        Ok(out)
    }

    /// Related artists on Apple Music (`/artists/{id}/view/similar-artists`).
    pub(crate) fn similar_artists(&self, artist_id: &str) -> Result<Vec<ArtistSummary>> {
        let v = self
            .mk
            .get(&format!("/artists/{artist_id}/view/similar-artists"), &[])?;
        let mut seen = std::collections::HashSet::new();
        Ok(v["data"]
            .as_array()
            .map(|d| {
                d.iter()
                    .map(map::artist_summary)
                    .filter(|a| !a.id.is_empty() && seen.insert(a.id.clone()))
                    .collect()
            })
            .unwrap_or_default())
    }

    pub(crate) fn lyrics(&self, song: &Song) -> Result<Option<Lyrics>> {
        let Some(id) = song.file.strip_prefix("stream:") else {
            return Ok(None);
        };
        self.mk.lyrics(id)
    }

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
        Ok(Some(self.mk.artwork_bytes(&url)?))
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
        self.catalog.mk.playlist_add(playlist_id, uris)
    }
    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        self.catalog.mk.playlist_create(name, "")
    }
    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>> {
        self.catalog.playlist_songs(playlist_id)
    }
    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.catalog.mk.playlist_remove(playlist_id, uris)
    }
    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()> {
        self.catalog.mk.playlist_delete(playlist_id)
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
    fn top_songs(&mut self) -> Result<Vec<Song>> {
        self.catalog.top_songs()
    }
    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.catalog.top_artists()
    }
    fn recommendations(&mut self) -> Result<Vec<Song>> {
        self.catalog.recommendations()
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
