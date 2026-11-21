// Derived from rmpc rmpc/src/shared/tmux.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: trace strings say melba-tui.
use std::sync::LazyLock;

use anyhow::Result;

pub static IS_TMUX: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("TMUX").is_ok_and(|v| !v.is_empty())
        && std::env::var("TMUX_PANE").is_ok_and(|v| !v.is_empty())
});

pub fn is_inside_tmux() -> bool {
    *IS_TMUX
}

pub fn environment() -> Result<Vec<(String, String)>> {
    if !*IS_TMUX {
        return Ok(Vec::new());
    }

    let mut cmd = std::process::Command::new("tmux");
    let cmd = cmd.args(["show-environment", "-g"]);
    let stdout = cmd.output()?.stdout;
    let stdout = String::from_utf8_lossy(&stdout);

    Ok(stdout
        .lines()
        .filter_map(|line| {
            line.trim()
                .split_once('=')
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
        })
        .collect())
}

pub fn is_passthrough_enabled() -> anyhow::Result<bool> {
    if !*IS_TMUX {
        return Ok(false);
    }

    let mut cmd = std::process::Command::new("tmux");
    let cmd = cmd.args(["show", "-Ap", "allow-passthrough"]);
    let stdout = cmd.output()?.stdout;

    let val = String::from_utf8_lossy(&stdout).trim_end().to_lowercase();
    Ok(val.ends_with("on") || val.ends_with("all"))
}

pub fn enable_passthrough() -> anyhow::Result<()> {
    if !*IS_TMUX {
        return Ok(());
    }

    let mut cmd = std::process::Command::new("tmux");
    let cmd = cmd.args(["set", "-p", "allow-passthrough"]);
    match cmd.output() {
        Ok(_) => Ok(()),
        Err(e) => Err(anyhow::anyhow!("Failed to enable tmux passthrough, '{e}'")),
    }
}
