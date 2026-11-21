// Module wiring for melba-tui; subset of upstream shared/mod.rs (excluded:
// args, ipc, lrc, mpd_client_ext, mpd_query (re-created as crate::backend
// types), ytdlp; added: env, paths, version, events reimplementation).
pub mod args;
pub mod clipboard;
pub mod cmp;
pub mod config_read;
pub mod duration_format;
pub mod env;
pub mod events;
pub mod exit_code;
pub mod ext;
pub mod geometry;
pub mod id;
pub mod image;
pub mod keys;
pub mod logging;
#[allow(unused_macros, unused_imports)] // consumers land with the UI tranche
pub mod macros;
pub mod mouse_event;
pub mod paths;
pub mod percent;
pub mod ring_vec;
pub mod song_ext;
pub mod terminal;
pub mod version;
