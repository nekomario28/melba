// Derived from rmpc rmpc/src/tests/fixtures/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: ipc_stream fixture, stickers/lrc/ytdlp/outputs fields removed.
use std::{
    cell::Cell,
    collections::HashSet,
    time::{Duration, Instant},
};

use crossbeam::channel::{Receiver, Sender, unbounded};
use ratatui::{Terminal, backend::TestBackend};
use rstest::fixture;

use crate::{
    config::{Config, tabs::TabName},
    core::scheduler::Scheduler,
    ctx::Ctx,
    model::Status,
    shared::{
        events::{AppEvent, ClientRequest, WorkRequest},
        keys::KeyResolver,
        ring_vec::RingVec,
        version::Version,
    },
    ui::input::InputManager,
};

#[fixture]
pub fn status() -> Status {
    Status::default()
}

#[fixture]
pub fn work_request_channel() -> (Sender<WorkRequest>, Receiver<WorkRequest>) {
    unbounded()
}

#[fixture]
pub fn client_request_channel() -> (Sender<ClientRequest>, Receiver<ClientRequest>) {
    unbounded()
}

#[fixture]
pub fn app_event_channel() -> (Sender<AppEvent>, Receiver<AppEvent>) {
    unbounded()
}

#[fixture]
pub fn ctx(
    app_event_channel: (Sender<AppEvent>, Receiver<AppEvent>),
    work_request_channel: (Sender<WorkRequest>, Receiver<WorkRequest>),
    client_request_channel: (Sender<ClientRequest>, Receiver<ClientRequest>),
) -> Ctx {
    let config = Config::default();

    let scheduler = Scheduler::new((app_event_channel.0.clone(), unbounded().0));
    let key_resolver = KeyResolver::new(&config);
    Box::leak(Box::new(app_event_channel.1.clone()));
    Ctx {
        backend_version: Version::new(1, 0, 0),
        status: Status::default(),
        config: std::sync::Arc::new(config),
        queue: Vec::default(),
        active_tab: TabName::from("test_tab"),
        app_event_sender: app_event_channel.0.clone(),
        work_sender: work_request_channel.0.clone(),
        client_request_sender: client_request_channel.0.clone(),
        // Fixture Ctx has no separate catalog thread: same sender.
        catalog_request_sender: client_request_channel.0.clone(),
        supported_commands: HashSet::new(),
        needs_render: Cell::new(false),
        rendered_frames: 0,
        scheduler,
        db_update_start: None,
        messages: RingVec::default(),
        last_status_update: Instant::now(),
        song_played: None,
        input: InputManager::default(),
        key_resolver,
        cached_queue_time_total: Duration::default(),
        current_song: None,
        favorites: std::cell::RefCell::new(std::collections::HashMap::new()),
        favorites_generation: Cell::new(0),
        pending_seek: Cell::new(None),
    }
}

#[fixture]
pub fn config() -> Config {
    Config::default()
}

#[fixture]
#[allow(clippy::unwrap_used)]
pub fn terminal() -> Terminal<TestBackend> {
    Terminal::new(TestBackend::new(100, 100)).unwrap()
}
