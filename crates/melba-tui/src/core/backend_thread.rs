// Melba-side file (no upstream counterpart): replaces upstream
// `core/client.rs`. Drives a `Backend` on its own thread: executes queries,
// sync queries and commands, drops stale `replace_id` queries the way
// upstream `client.rs` does, and drains `Backend::take_events()` into
// `AppEvent`s after every request and every poll timeout.
use std::{collections::VecDeque, thread::JoinHandle, time::Duration};

use crossbeam::channel::{Receiver, RecvTimeoutError, Sender};

use crate::{
    AppEvent,
    backend::{Backend, BackendQuery, BackendRequest},
    shared::events::{ClientRequest, WorkDone},
};

pub fn init(
    backend: Box<dyn Backend + Send>,
    rx: Receiver<ClientRequest>,
    app_tx: Sender<AppEvent>,
) -> std::io::Result<JoinHandle<()>> {
    spawn_worker("backend".to_owned(), backend, rx, app_tx, true)
}

/// Spawn a pool of concurrent catalog-lane workers reading from the same
/// channel so album art, lyrics, search, favorites, and library browsing run
/// in parallel instead of queuing behind one slow paginated fetch.
pub fn init_catalog_pool(
    backends: Vec<Box<dyn Backend + Send>>,
    rx: &Receiver<ClientRequest>,
    app_tx: &Sender<AppEvent>,
) -> std::io::Result<Vec<JoinHandle<()>>> {
    let mut handles = Vec::with_capacity(backends.len());
    for (i, backend) in backends.into_iter().enumerate() {
        handles.push(spawn_worker(
            format!("catalog-{i}"),
            backend,
            rx.clone(),
            app_tx.clone(),
            false,
        )?);
    }
    Ok(handles)
}

fn spawn_worker(
    name: String,
    mut backend: Box<dyn Backend + Send>,
    rx: Receiver<ClientRequest>,
    app_tx: Sender<AppEvent>,
    poll_events: bool,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name(name).spawn(move || {
        let mut buffer: VecDeque<BackendRequest> = VecDeque::new();

        loop {
            let next_req = if poll_events {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(request) => Some(request),
                    Err(RecvTimeoutError::Timeout) => {
                        drain_events(&mut *backend, &app_tx);
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => None,
                }
            } else {
                rx.recv().ok()
            };
            match next_req {
                Some(request) => buffer.push_back(request),
                None => {
                    if buffer.is_empty() {
                        return;
                    }
                }
            }

            while let Some(request) = buffer.pop_front() {
                // Only coalesce queued requests on the single-threaded player
                // lane; catalog pool workers leave other queued items on the
                // shared channel so peer workers pick them up in parallel.
                if poll_events {
                    buffer.extend(rx.try_iter());

                    if should_skip_request(&buffer, &request) {
                        log::trace!("Skipping duplicated backend request");
                        continue;
                    }
                }

                let is_command = matches!(request, BackendRequest::Command(_));
                match request {
                    BackendRequest::Query(BackendQuery {
                        id,
                        target,
                        callback,
                        ..
                    }) => match callback(&mut *backend) {
                        Ok(data) => {
                            if let Err(err) =
                                app_tx.send(AppEvent::WorkDone(Ok(WorkDone::CommandFinished {
                                    id,
                                    target,
                                    data,
                                })))
                            {
                                log::error!(error:? = err; "Failed to send query result");
                            }
                        }
                        Err(err) => {
                            if let Err(err) = app_tx.send(AppEvent::WorkDone(Err(err))) {
                                log::error!(error:? = err; "Failed to send query error");
                            }
                        }
                    },
                    BackendRequest::QuerySync(query) => {
                        let data = match (query.callback)(&mut *backend) {
                            Ok(data) => data,
                            Err(err) => crate::backend::QueryResult::Any(Box::new(err)),
                        };
                        if let Err(err) = query.tx.send(data) {
                            log::error!(error:? = err; "Failed to send sync query result");
                        }
                    }
                    BackendRequest::Command(command) => {
                        if let Err(err) = (command.callback)(&mut *backend) {
                            match crate::backend::surface_error(&err) {
                                crate::backend::ErrorSurface::Warn(message) => {
                                    crate::status_warn!("{message}");
                                }
                                crate::backend::ErrorSurface::Debug => {
                                    log::debug!(error:? = err;
                                        "Repeated unavailable-capability error");
                                }
                                crate::backend::ErrorSurface::Error => {
                                    crate::status_error!("Backend command failed: {err}");
                                }
                            }
                        }
                    }
                }

                if poll_events || is_command {
                    drain_events(&mut *backend, &app_tx);
                }
            }
        }
    })
}

/// Mirrors upstream `should_skip_request`/`should_be_skipped`: a Query is
/// dropped when a later queued Query carries the same `replace_id`.
fn should_skip_request(buffer: &VecDeque<BackendRequest>, request: &BackendRequest) -> bool {
    buffer.iter().any(|later| {
        if let (BackendRequest::Query(q1), BackendRequest::Query(q2)) = (request, later) {
            q1.id == q2.id
                && q1.target == q2.target
                && q1.replace_id.is_some()
                && q1.replace_id == q2.replace_id
        } else {
            false
        }
    })
}

fn drain_events(backend: &mut dyn Backend, app_tx: &Sender<AppEvent>) {
    for event in backend.take_events() {
        if let Err(err) = app_tx.send(AppEvent::BackendEvent(event)) {
            log::error!(error:? = err; "Failed to send backend event");
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use crossbeam::channel::{Receiver, Sender, bounded, unbounded};

    use super::*;
    use crate::{
        backend::{BackendCommand, BackendQuery, BackendQuerySync, QueryResult},
        model::BackendEvent,
    };

    fn spawn() -> (Sender<BackendRequest>, Receiver<AppEvent>, JoinHandle<()>) {
        let (tx, rx) = unbounded::<BackendRequest>();
        let (app_tx, app_rx) = unbounded::<AppEvent>();
        let handle = init(Box::<crate::backend::Fixture>::default(), rx, app_tx).unwrap();
        (tx, app_rx, handle)
    }

    #[test]
    fn command_emits_matching_backend_event() {
        let (tx, app_rx, _handle) = spawn();
        tx.send(BackendRequest::Command(BackendCommand {
            callback: Box::new(|client| client.set_volume(crate::model::Volume::new(30))),
        }))
        .unwrap();

        let event = std::iter::from_fn(|| app_rx.recv_timeout(Duration::from_secs(2)).ok())
            .find_map(|ev| match ev {
                AppEvent::BackendEvent(e) => Some(e),
                _ => None,
            })
            .expect("expected a BackendEvent");
        assert_eq!(event, BackendEvent::Mixer);
    }

    #[test]
    fn replace_id_drops_superseded_query() {
        let (tx, app_rx, _handle) = spawn();
        let mk = |n: usize| {
            BackendRequest::Query(BackendQuery {
                id: "status",
                target: None,
                replace_id: Some("status"),
                lane: crate::backend::Lane::Player,
                callback: Box::new(move |_| Ok(QueryResult::Any(Box::new(n)))),
            })
        };
        // Push both before the thread can service the first one.
        tx.send(mk(1)).unwrap();
        tx.send(mk(2)).unwrap();

        let ids: Vec<usize> =
            std::iter::from_fn(|| app_rx.recv_timeout(Duration::from_secs(2)).ok())
                .take(1)
                .filter_map(|ev| match ev {
                    AppEvent::WorkDone(Ok(WorkDone::CommandFinished {
                        data: QueryResult::Any(any),
                        ..
                    })) => any.downcast::<usize>().ok().map(|b| *b),
                    _ => None,
                })
                .collect();

        // Give the thread a moment in case a second (stale) result arrives.
        std::thread::sleep(Duration::from_millis(400));
        let extra: Vec<_> = app_rx
            .try_iter()
            .filter(|ev| matches!(ev, AppEvent::WorkDone(Ok(WorkDone::CommandFinished { .. }))))
            .collect();

        assert_eq!(ids, vec![2]);
        assert!(extra.is_empty());
    }

    #[test]
    fn query_sync_roundtrip() {
        let (tx, _app_rx, _handle) = spawn();
        let (sync_tx, sync_rx) = bounded(1);
        tx.send(BackendRequest::QuerySync(BackendQuerySync {
            callback: Box::new(|client| {
                let queue = client.playlist_info()?.unwrap_or_default();
                Ok(QueryResult::Any(Box::new(queue.len())))
            }),
            tx: sync_tx,
        }))
        .unwrap();

        let QueryResult::Any(any) = sync_rx.recv_timeout(Duration::from_secs(2)).unwrap() else {
            panic!("expected QueryResult::Any");
        };
        let n = *any.downcast::<usize>().unwrap();
        let expected = crate::backend::Fixture::default()
            .playlist_info()
            .unwrap()
            .unwrap_or_default()
            .len();
        assert_eq!(n, expected);
    }

    #[test]
    fn query_sync_propagates_callback_error() {
        use crate::tests::fixtures::{app_event_channel, ctx, work_request_channel};

        let (tx, _app_rx, _handle) = spawn();
        let ctx = ctx(
            app_event_channel(),
            work_request_channel(),
            (tx, unbounded().1),
        );

        let err = ctx
            .query_sync(|_client| -> anyhow::Result<()> { anyhow::bail!("sync query exploded") })
            .unwrap_err();
        let messages: Vec<String> = err.chain().map(std::string::ToString::to_string).collect();
        assert!(
            messages.iter().any(|m| m.contains("sync query exploded")),
            "error chain should contain the callback error, got {messages:?}"
        );
    }

    #[test]
    fn thread_exits_when_sender_dropped() {
        let (tx, _app_rx, handle) = spawn();
        drop(tx);
        handle.join().expect("backend thread to exit");
    }
}
