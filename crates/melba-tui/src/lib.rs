// Module root for melba-tui. Only modules that compile in the current slice
// are declared; ported-but-unwired files return in later tranches
// (specs/melba-tui/plan.md).
pub mod backend;
pub mod config;
pub mod model;
pub mod shared;

#[allow(dead_code, unused_macros, unused_imports)] // ported ahead of album-art/hook consumers
mod tmux;

#[allow(unused_imports)] // consumed by panes/modals in the UI tranche
pub(crate) use crate::shared::macros::{
    status_error, status_info, status_warn, try_break, try_cont, try_skip,
};
