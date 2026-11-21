//! Melba-side config-compat sink: rmpc config/theme files may still name
//! actions, status properties or panes that have no Apple Music equivalent.
//! Conversion code records each removed name here instead of failing the
//! whole file; the loader drains the list and emits one `status_warn!` per
//! name at load.
use std::cell::RefCell;

thread_local! {
    static REMOVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Record a removed item. `kind` is one of `action`, `status property` or
/// `pane`; duplicate names are recorded once.
pub(crate) fn removed(kind: &'static str, name: &str) {
    let message =
        format!("Ignoring unsupported {kind} '{name}' (no Apple Music equivalent in melba-tui)");
    REMOVED.with(|w| {
        let mut w = w.borrow_mut();
        if !w.contains(&message) {
            w.push(message);
        }
    });
}

/// Drain every recorded warning, logging each to the log and the status bar.
/// Called by the config/theme loader after file-to-runtime conversion.
pub(crate) fn log_all() {
    for message in take() {
        crate::status_warn!("{message}");
    }
}

/// Drain the recorded warnings without logging. Used by `log_all` and by
/// tests, which assert on the returned names instead of capturing log output.
pub(crate) fn take() -> Vec<String> {
    REMOVED.with(|w| std::mem::take(&mut *w.borrow_mut()))
}
