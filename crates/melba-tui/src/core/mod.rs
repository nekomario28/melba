// Module wiring for melba-tui; tranche-2 subset of upstream core/mod.rs
// (command/event_loop/work land with the UI shell tranche; client,
// lyrics_watcher, socket are excluded scope).
pub mod config_watcher;
pub mod input;
pub mod scheduler;
