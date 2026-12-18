// Derived from rmpc rmpc/src/shared/tmux.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: trace strings say melba-tui.
use std::sync::LazyLock;

use anyhow::{Result, bail};

pub static IS_TMUX: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("TMUX").is_ok_and(|v| !v.is_empty())
        && std::env::var("TMUX_PANE").is_ok_and(|v| !v.is_empty())
});

pub static INPUT_BUFFER_LIMIT: LazyLock<usize> = LazyLock::new(|| {
    if !*IS_TMUX {
        return 0;
    }

    match input_buffer_limit() {
        Ok(val) => val,
        Err(err) => {
            log::warn!(err:?; "Failed to get tmux input buffer limit, defaulting to 1mb");
            1_048_576
        }
    }
});

static TMUX_PANE: LazyLock<String> = LazyLock::new(|| {
    std::env::var("TMUX_PANE")
        .expect("TMUX_PANE environment variable to be defined when ran inside tmux")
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

pub fn input_buffer_limit() -> anyhow::Result<usize> {
    if !*IS_TMUX {
        bail!("Cannot get tmux input buffer limit outside of tmux");
    }

    let mut cmd = std::process::Command::new("tmux");
    let cmd = cmd.args(["display", "-p", "#{buffer_limit}"]);
    let output = cmd.output()?;
    let str = String::from_utf8_lossy(&output.stdout);
    Ok(str.trim().parse()?)
}

#[derive(Debug)]
pub enum StatusBarPosition {
    Top,
    Bottom,
}

/// Returns the (x, y) position of the top-left corner of the current tmux pane,
/// adjusted for the status bar if it's enabled.
pub fn pane_position() -> Result<(u16, u16)> {
    if !*IS_TMUX {
        bail!("Cannot get tmux pane position outside of tmux");
    }

    let mut cmd = std::process::Command::new("tmux");
    let cmd = cmd.args([
        "display-message",
        "-p",
        "-t",
        &TMUX_PANE,
        "-F",
        "#{pane_left} #{pane_top} #{status} #{status-position}",
    ]);

    let output = cmd.output()?;
    let output_str = String::from_utf8_lossy(&output.stdout);
    let parts: Vec<&str> = output_str.split_whitespace().collect();

    if parts.len() < 4 {
        bail!("Unexpected tmux output: {output_str}");
    }

    let x: u16 = parts[0].parse()?;
    let y: u16 = parts[1].parse()?;
    let enabled = parts[2] != "off";
    let position = match parts[3] {
        "top" => StatusBarPosition::Top,
        "bottom" => StatusBarPosition::Bottom,
        _ => bail!("Invalid tmux status position: {}", parts[3]),
    };

    let result = if enabled && matches!(position, StatusBarPosition::Top) {
        (x, y + 1)
    } else {
        (x, y)
    };

    Ok(result)
}

/// [write!] except it wraps the given sequence in TMUX's pass through if tmux
/// is detected
macro_rules! tmux_write {
    ( $w:ident, $($t:tt)* ) => {{
        if *crate::tmux::IS_TMUX {
            write!($w, "\x1bPtmux;")
                .and_then(|()| {
                    write!($w, "{}", format!($($t)*).replace('\x1b', "\x1b\x1b"))
                        .and_then(|()| write!($w, "\x1b\\"))
                })
        } else {
            write!($w, $($t)*)
        }
    }}
}

macro_rules! tmux_write_bytes {
    ( $w:ident, $data:expr ) => {{
        use crate::{config::album_art::ImageMethod, shared::terminal::TERMINAL};
        let skip_passthrough = if let Some(backend) = TERMINAL.resolved_backend.get() {
            matches!(backend, ImageMethod::Sixel) && *TERMINAL.sixel
        } else {
            false
        };

        if *crate::tmux::IS_TMUX && !skip_passthrough {
            $w.write_all("\x1bPtmux;".as_bytes())?;

            for b in $data {
                let b = *b;
                if b == b"\x1b"[0] {
                    $w.write_all(b"\x1b\x1b")?;
                } else {
                    $w.write_all(&[b])?;
                }
            }

            $w.write_all("\x1b\\".as_bytes())?
        } else {
            $w.write_all(&$data)?
        }
    }};
}

pub(crate) use tmux_write;
pub(crate) use tmux_write_bytes;
