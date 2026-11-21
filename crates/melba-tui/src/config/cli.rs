// Derived from rmpc rmpc/src/config/cli.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD remote-control verbs removed. The fixture slice keeps only
// startup flags; live-backend verbs arrive with the melbad transport.

use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum, ValueHint};

#[derive(Parser, Debug)]
#[command(
    name = "melba-tui",
    about = "Optional terminal UI for the melba daemon"
)]
pub struct Args {
    #[arg(short, long, value_hint = ValueHint::AnyPath, value_name = "FILE")]
    pub config: Option<PathBuf>,
    #[arg(short, long, value_hint = ValueHint::AnyPath, value_name = "FILE")]
    pub theme: Option<PathBuf>,
    #[arg(long, exclusive = true)]
    /// Skip user config and start with defaults, must be the only argument
    pub clean: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
    #[arg(long)]
    /// Backend to connect to: fixture (synthetic demo data) or melbad.
    /// Overrides the config file's `backend` key.
    pub backend: Option<BackendKindArg>,
    #[arg(short, long)]
    /// Print melba-tui version and exit
    pub version: bool,
}

/// CLI mirror of `config::BackendKind` (kept separate so clap derives do not
/// leak into the config schema type).
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
#[clap(rename_all = "lower")]
pub enum BackendKindArg {
    Fixture,
    Melbad,
}

#[derive(Subcommand, Clone, Debug, PartialEq)]
#[clap(rename_all = "lower")]
pub enum Command {
    /// Prints the default config. Can be used to bootstrap your config file.
    Config {
        #[clap(short, long, default_value_t = false)]
        /// Print the config with default keybinds and theme values
        defaults: bool,
    },
    /// Prints the default theme. Can be used to bootstrap your theme file.
    Theme,
    /// Prints the rmpc-style keybind map this build understands.
    DebugConfig,
}

#[derive(Parser, ValueEnum, Copy, Clone, Debug, PartialEq)]
pub enum OnOff {
    /// Enable
    On,
    /// Disable
    Off,
}

#[derive(Parser, ValueEnum, Copy, Clone, Debug, PartialEq)]
pub enum OnOffOneshot {
    /// Enable
    On,
    /// Disable
    Off,
    /// Track get removed from playlist after it has been played
    Oneshot,
}
