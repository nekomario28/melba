// Melba-side (no upstream counterpart to port): worker thread that runs image
// decode/resize/encode off the UI thread. Replaces upstream `core/work.rs`,
// whose yt-dlp/lrc/MPD-command arms are excluded scope.
use crossbeam::channel::{Receiver, Sender};

use crate::{
    AppEvent,
    shared::{
        events::{WorkDone, WorkRequest},
        macros::try_skip,
    },
};

pub fn init(
    work_rx: Receiver<WorkRequest>,
    event_tx: Sender<AppEvent>,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("image-worker".to_owned())
        .spawn(move || {
            while let Ok(mut req) = work_rx.recv() {
                // Coalesce back-to-back resize requests (e.g. rapid skips or
                // window resizes) so only the newest image is decoded/encoded.
                while let Ok(newer) = work_rx.try_recv() {
                    req = newer;
                }
                let result = handle_work_request(req);
                try_skip!(
                    event_tx.send(AppEvent::WorkDone(Ok(result))),
                    "Failed to send work done notification"
                );
            }
        })
}

fn handle_work_request(request: WorkRequest) -> WorkDone {
    match request {
        WorkRequest::ResizeImage(fn_once) => WorkDone::ImageResized { data: fn_once() },
    }
}
