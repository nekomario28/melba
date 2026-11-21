// Ported test support: fixtures only. Upstream also had cli_integration and
// remote_ipc modules (remote verbs + IPC are excluded scope).
pub mod fixtures;
pub mod no_network;
pub mod provenance;
pub mod render_smoke;
pub mod snapshots;
pub mod unsupported_actions;
