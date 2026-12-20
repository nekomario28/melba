// Melba-side file: lane routing — the catalog lane serves Apple Music calls
// while the player lane is blocked, and refuses player operations itself.
#![allow(clippy::unwrap_used)]

use std::{
    sync::{Arc, Barrier},
    time::Duration,
};

use crossbeam::channel::unbounded;

use anyhow::Result;

use crate::{
    AppEvent, QueryResult,
    backend::{Backend, BackendCommand, Fixture},
    model::{
        AlbumSummary, ArtistSummary, PlaylistSummary, QueuePosition, RepeatMode, SearchKind,
        SearchResults, SearchScope, Song, Status, ValueChange, Volume,
    },
    shared::{events::ClientRequest, version::Version},
};

#[rstest::fixture]
fn _t() {}

/// A backend whose `play` blocks until released; its catalog lane shares
/// that gate so the test can hold the player lane and query catalog. All
/// other behavior delegates to a shared [`Fixture`].
struct Gated {
    fixture: Fixture,
    release: Arc<Barrier>,
    lane: bool,
}

impl Backend for Gated {
    fn catalog_lane(&mut self) -> Option<Box<dyn Backend + Send>> {
        Some(Box::new(Self {
            fixture: self.fixture.clone(),
            release: self.release.clone(),
            lane: true,
        }))
    }

    fn version(&self) -> Version {
        self.fixture.version()
    }

    fn get_status(&mut self) -> Result<Status> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.get_status()
    }

    fn get_current_song(&mut self) -> Result<Option<Song>> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.get_current_song()
    }

    fn playlist_info(&mut self) -> Result<Option<Vec<Song>>> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.playlist_info()
    }

    fn search(
        &mut self,
        query: &str,
        scope: SearchScope,
        kind: SearchKind,
    ) -> Result<SearchResults> {
        self.fixture.search(query, scope, kind)
    }

    fn take_events(&mut self) -> Vec<crate::model::BackendEvent> {
        if self.lane {
            return Vec::new();
        }
        self.fixture.take_events()
    }

    fn lyrics(&mut self, song: &Song) -> Result<Option<crate::model::Lyrics>> {
        self.fixture.lyrics(song)
    }

    fn album_art(&mut self, song: &Song) -> Result<Option<Vec<u8>>> {
        self.fixture.album_art(song)
    }

    fn play(&mut self) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.release.wait();
        self.fixture.play()
    }

    fn play_pos(&mut self, pos: usize) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.play_pos(pos)
    }

    fn play_id(&mut self, id: u32) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.play_id(id)
    }

    fn pause(&mut self, pause: bool) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.pause(pause)
    }

    fn toggle_pause(&mut self) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.toggle_pause()
    }

    fn stop(&mut self) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.stop()
    }

    fn next(&mut self) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.next()
    }

    fn prev(&mut self) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.prev()
    }

    fn seek_current(&mut self, value: ValueChange) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.seek_current(value)
    }

    fn seek_current_ms(&mut self, position_ms: u64) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.seek_current_ms(position_ms)
    }

    fn volume(&mut self, change: ValueChange) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.volume(change)
    }

    fn set_volume(&mut self, volume: Volume) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.set_volume(volume)
    }

    fn set_repeat(&mut self, mode: RepeatMode) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.set_repeat(mode)
    }

    fn random(&mut self, enabled: bool) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.random(enabled)
    }

    fn is_favorite(&mut self, uris: &[String]) -> Result<Vec<bool>> {
        self.fixture.is_favorite(uris)
    }

    fn set_favorite(&mut self, uris: &[String], favorite: bool) -> Result<()> {
        self.fixture.set_favorite(uris, favorite)
    }

    fn library_playlists(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.fixture.library_playlists()
    }

    fn add_to_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.fixture.add_to_playlist(playlist_id, uris)
    }

    fn create_playlist(&mut self, name: &str) -> Result<PlaylistSummary> {
        self.fixture.create_playlist(name)
    }

    fn delete_from_queue(&mut self, songs: Vec<u32>) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.delete_from_queue(songs)
    }

    fn move_in_queue(&mut self, from: usize, to: usize) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.move_in_queue(from, to)
    }

    fn swap_in_queue(&mut self, a: usize, b: usize) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.swap_in_queue(a, b)
    }

    fn add_to_queue(&mut self, file: &str, position: Option<QueuePosition>) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.add_to_queue(file, position)
    }

    fn play_next(&mut self, file: &str) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.play_next(file)
    }

    fn clear_queue(&mut self) -> Result<()> {
        if self.lane {
            anyhow::bail!("internal: player operation on the catalog lane");
        }
        self.fixture.clear_queue()
    }

    fn playlist_songs(&mut self, playlist_id: &str) -> Result<Vec<Song>> {
        self.fixture.playlist_songs(playlist_id)
    }

    fn remove_from_playlist(&mut self, playlist_id: &str, uris: &[String]) -> Result<()> {
        self.fixture.remove_from_playlist(playlist_id, uris)
    }

    fn delete_playlist(&mut self, playlist_id: &str) -> Result<()> {
        self.fixture.delete_playlist(playlist_id)
    }

    fn library_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.fixture.library_artists()
    }

    fn library_albums(&mut self) -> Result<Vec<AlbumSummary>> {
        self.fixture.library_albums()
    }

    fn library_artist_albums(&mut self, artist: &ArtistSummary) -> Result<Vec<AlbumSummary>> {
        self.fixture.library_artist_albums(artist)
    }

    fn album_songs(&mut self, album_id: &str) -> Result<Vec<Song>> {
        self.fixture.album_songs(album_id)
    }

    fn recently_played(&mut self, limit: usize) -> Result<Vec<Song>> {
        self.fixture.recently_played(limit)
    }

    fn liked_songs(&mut self) -> Result<Vec<Song>> {
        self.fixture.liked_songs()
    }

    fn made_for_you(&mut self) -> Result<Vec<PlaylistSummary>> {
        self.fixture.made_for_you()
    }

    fn top_artists(&mut self) -> Result<Vec<ArtistSummary>> {
        self.fixture.top_artists()
    }

    fn artist_top_songs(&mut self, artist_id: &str) -> Result<Vec<Song>> {
        self.fixture.artist_top_songs(artist_id)
    }

    fn artist_albums(&mut self, artist_id: &str) -> Result<Vec<AlbumSummary>> {
        self.fixture.artist_albums(artist_id)
    }

    fn playlist_duplicates(&mut self, playlist_id: &str, uris: &[String]) -> Result<Vec<String>> {
        self.fixture.playlist_duplicates(playlist_id, uris)
    }
}
#[test]
fn catalog_lane_refuses_player_operations() {
    let mut fixture = Fixture::default();
    let mut lane = fixture.catalog_lane().unwrap();
    let err = lane.play().unwrap_err();
    assert!(err.to_string().contains("catalog lane"), "{err}");
    // …while catalog methods answer from the same shared fixture state.
    assert_ne!(lane.library_artists().unwrap(), Vec::new());
    // The fixture lane emits no player events.
    assert_eq!(lane.take_events().len(), 0_usize);
}

#[test]
fn catalog_query_runs_while_player_lane_is_blocked() {
    let barrier = Arc::new(Barrier::new(2));
    let mut backend: Box<dyn Backend + Send> = Box::new(Gated {
        fixture: Fixture::default(),
        release: barrier.clone(),
        lane: false,
    });
    let lane_backend = backend.catalog_lane().unwrap();

    let (player_tx, player_rx) = unbounded::<ClientRequest>();
    let (catalog_tx, catalog_rx) = unbounded::<ClientRequest>();
    let (event_tx, event_rx) = unbounded::<AppEvent>();
    let _player = crate::core::backend_thread::init(backend, player_rx, event_tx.clone()).unwrap();
    let _catalog =
        crate::core::backend_thread::init(lane_backend, catalog_rx, event_tx.clone()).unwrap();

    // Block the player lane inside `play`.
    player_tx
        .send(ClientRequest::Command(BackendCommand {
            callback: Box::new(|client| client.play()),
        }))
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));

    // A catalog-lane query is answered while the player command still waits.
    catalog_tx
        .send(ClientRequest::Query(crate::backend::BackendQuery {
            id: "albums",
            target: None,
            replace_id: None,
            lane: crate::backend::Lane::Catalog,
            callback: Box::new(|client| Ok(QueryResult::Any(Box::new(client.library_albums()?)))),
        }))
        .unwrap();
    let got = event_rx
        .iter()
        .find(|ev| matches!(ev, AppEvent::WorkDone(_)));
    let Some(AppEvent::WorkDone(Ok(done))) = got else {
        panic!("catalog lane answered nothing while the player lane blocked");
    };
    let _ = done;

    // Release the blocked player command so the test exits cleanly.
    barrier.wait();
    std::thread::sleep(Duration::from_millis(50));
}

/// `catalog_then`: the fetch runs on the catalog lane, the follow-up is
/// delivered as `AppEvent::RunOnUi` and runs on the UI thread with its value.
#[test]
fn catalog_then_delivers_via_run_on_ui() {
    let (client_tx, client_rx) = unbounded::<ClientRequest>();
    let (catalog_tx, catalog_rx) = unbounded::<ClientRequest>();
    let (event_tx, event_rx) = unbounded::<AppEvent>();
    let (work_tx, work_rx) = unbounded::<crate::WorkRequest>();
    let mut fixture = Fixture::default();
    let lane = fixture.catalog_lane().unwrap();
    let _player =
        crate::core::backend_thread::init(Box::new(fixture), client_rx, event_tx.clone()).unwrap();
    let _catalog = crate::core::backend_thread::init(lane, catalog_rx, event_tx.clone()).unwrap();

    // Dummy client channel — the test only exercises the catalog path.
    let (_dummy_tx, dummy_rx) = unbounded::<ClientRequest>();
    let ctx = crate::tests::fixtures::ctx(
        (event_tx.clone(), event_rx.clone()),
        (work_tx, work_rx),
        (client_tx, dummy_rx),
    );
    // Point the ctx's catalog channel at the real catalog thread.
    let ctx = crate::Ctx {
        catalog_request_sender: catalog_tx,
        ..ctx
    };

    let flag = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let flag2 = flag.clone();
    ctx.catalog_then(
        |client| client.library_playlists().map(|p| p.len()),
        move |_ctx, count| {
            flag2.store(count, std::sync::atomic::Ordering::Relaxed);
            Ok(())
        },
    );

    let ev = event_rx
        .iter()
        .find(|e| matches!(e, AppEvent::RunOnUi(_)))
        .expect("no RunOnUi event");
    let AppEvent::RunOnUi(cb) = ev else {
        return;
    };
    cb.0(&ctx).unwrap();
    assert!(flag.load(std::sync::atomic::Ordering::Relaxed) > 0);
}

#[test]
fn catalog_pool_drains_stored_playlist_events_after_command() {
    let (catalog_tx, catalog_rx) = unbounded::<ClientRequest>();
    let (event_tx, event_rx) = unbounded::<AppEvent>();
    let mut fixture = Fixture::default();
    let lane = fixture.catalog_lane().unwrap();
    let _pool =
        crate::core::backend_thread::init_catalog_pool(vec![lane], &catalog_rx, &event_tx).unwrap();

    catalog_tx
        .send(ClientRequest::Command(crate::backend::BackendCommand {
            callback: Box::new(|client| {
                let _ = client.create_playlist("Synced Playlist")?;
                Ok(())
            }),
        }))
        .unwrap();

    let got = event_rx.recv_timeout(Duration::from_secs(2)).expect(
        "catalog pool worker must emit BackendEvent::StoredPlaylist after playlist mutation",
    );
    assert!(
        matches!(
            got,
            AppEvent::BackendEvent(crate::model::BackendEvent::StoredPlaylist)
        ),
        "expected StoredPlaylist event from catalog pool, got {got:?}"
    );
}
