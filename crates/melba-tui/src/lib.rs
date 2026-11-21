// Module root for melba-tui. Only modules that compile in the current slice
// are declared; ported-but-unwired files return in later tranches
// (specs/melba-tui/plan.md).
pub mod backend;
pub mod config;
pub mod core;
mod ctx;
pub mod model;
pub mod shared;
pub mod ui;

#[allow(dead_code, unused_macros, unused_imports)] // ported ahead of album-art/hook consumers
mod tmux;

#[allow(unused_imports)] // consumed by panes/modals in the UI tranche
pub(crate) use crate::shared::macros::{
    status_error, status_info, status_warn, try_break, try_cont, try_skip,
};

// Root re-exports mirroring upstream main.rs (`crate::AppEvent` etc. paths
// in ported code resolve unchanged).
#[allow(unused_imports)]
pub(crate) use crate::backend::{BackendCommand, BackendQuery, BackendQuerySync, QueryResult};
#[allow(unused_imports)]
pub(crate) use crate::ctx::Ctx;
#[allow(unused_imports)]
pub(crate) use crate::shared::events::{AppEvent, WorkDone, WorkRequest};

#[cfg(test)]
mod tests;
