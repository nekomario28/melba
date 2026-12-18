// Derived from rmpc rmpc/src/ui/input/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
mod buffer;
mod buffer_id;
mod events;
mod manager;
pub use buffer_id::BufferId;
pub use events::{InputEvent, InputResultEvent};
pub use manager::{InputManager, InputMode, InputModeDiscriminants};
