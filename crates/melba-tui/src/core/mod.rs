// Module wiring for melba-tui; tranche-2 subset of upstream core/mod.rs
// (command/event_loop/work land with the UI shell tranche; client,
// lyrics_watcher, socket are excluded scope).
pub mod backend_thread;
pub mod config_watcher;
pub mod event_loop;
pub mod image_worker;
pub mod input;
pub mod scheduler;
