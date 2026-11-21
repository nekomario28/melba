// melba-tui entry point — slice 2 foundation. The interactive UI is not wired
// yet; this binary proves the config/model/backend spine end-to-end by
// exercising the fixture backend. The ratatui shell lands in the next tranche.
use anyhow::Result;
use clap::Parser;
use melba_tui::{
    backend::{Backend, fixture::Fixture},
    config::{
        BackendKind, Config,
        cli::{Args, BackendKindArg, Command},
    },
    model::State,
};

fn main() -> Result<()> {
    let args = Args::parse();

    if args.version {
        println!("melba-tui {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    let config = if args.clean {
        Config::default()
    } else {
        // Config file loading lands with the UI tranche; until then the
        // fixture runs on built-in defaults.
        Config::default()
    };
    config.validate()?;

    match args.command {
        Some(Command::DebugConfig) => {
            println!("{config:#?}");
            return Ok(());
        }
        Some(Command::Config { .. } | Command::Theme) => {
            anyhow::bail!("config/theme printing arrives with the UI tranche");
        }
        None => {}
    }

    let backend_kind = match args.backend.unwrap_or(BackendKindArg::Fixture) {
        BackendKindArg::Fixture => BackendKind::Fixture,
        BackendKindArg::Melbad => {
            anyhow::bail!("the melbad backend lands in slice 3; use --backend fixture")
        }
    };
    let _ = backend_kind;

    let mut backend = Fixture::default();
    let status = backend.get_status()?;
    let queue = backend.playlist_info()?.unwrap_or_default();

    println!("fixture backend: {:?}", status.state);
    if status.state == State::Play
        && let Some(song) = backend.get_current_song()?
    {
        let title = song
            .metadata
            .get("title")
            .map(|t| t.join("/").into_owned())
            .unwrap_or_default();
        println!("now playing: {title}");
    }
    println!("queue: {} track(s)", queue.len());

    Ok(())
}
