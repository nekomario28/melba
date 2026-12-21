// Derived from rmpc rmpc/src/main.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD connect/IPC socket/remote verbs/cli_config removed; the
// interactive shell runs on the `Backend` trait (`--backend melbad`, the
// default, coordinates melbad startup/shutdown with `melba` GUI; `--backend fixture` is demo data). Terminal setup/restore and the
// panic hook come from `shared::terminal`.
use std::io::IsTerminal as _;

use anyhow::{Context as _, Result};
use clap::Parser;
use crossbeam::channel::unbounded;
use melba_tui::{
    AppEvent, Ctx,
    backend::{Backend, DaemonLifecycle, Melbad, fixture::Fixture},
    config::{
        BackendKind, Config,
        cli::{Args, BackendKindArg, Command},
    },
    core::{self, scheduler::Scheduler},
    shared::{
        config_read::{self, ConfigReadError},
        events::{ClientRequest, WorkRequest},
        logging,
        terminal::Terminal,
    },
};

fn main() -> Result<()> {
    let mut args = Args::parse();

    let (worker_tx, worker_rx) = unbounded::<WorkRequest>();
    let (client_tx, client_rx) = unbounded::<ClientRequest>();
    let (event_tx, event_rx) = unbounded::<AppEvent>();
    let _logger = logging::init(event_tx.clone()).expect("Logger to initialize");

    match args.command {
        Some(Command::DebugConfig) => {
            let config = if args.clean {
                Config::default()
            } else {
                match config_read::read_config_and_theme(&args) {
                    Ok(result) => result.config,
                    Err(err) => {
                        eprintln!("Error: Failed to read config: {err}; showing defaults");
                        Config::default()
                    }
                }
            };
            println!("{config:#?}");
            return Ok(());
        }
        None => {}
    }

    if args.version {
        println!("melba-tui {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }

    if !std::io::stdout().is_terminal() {
        eprintln!("melba-tui is an interactive terminal UI and must be run on a TTY");
        std::process::exit(1);
    }

    let config_read::ConfigResult {
        config,
        config_path,
        theme_path,
    } = config_read::read_config_and_theme(&args).unwrap_or_else(|err| {
        if let ConfigReadError::ConfigNotFound = err {
            // Config not being found is not considered an error.
            // But the user should still be warned to setup
            // their config file.
            log::warn!("No config file was found. Using default values.");
            log::warn!(target: "{status_bar}", "No config file was found. Using default values.");
        } else {
            eprintln!("Error: Failed to read config");
            eprintln!("Caused by:");
            eprintln!("  {err}");
            eprintln!("Using the default values");
            if let Err(err) = event_tx.send(AppEvent::InfoModal {
                message: vec![
                    "Error: Failed to read config".to_string(),
                    "Caused by:".to_string(),
                    format!("  {err}"),
                    String::new(),
                    "Using the default values".to_string(),
                ],
                replacement_id: Some(core::config_watcher::ERROR_CONFIG_MODAL_ID.into()),
                title: None,
                size: None,
            }) {
                log::error!("Failed to send info modal request: {err}");
            }
        }

        config_read::ConfigResult {
            config: Config::default_cli(&mut args),
            config_path: None,
            theme_path: None,
        }
    });

    config.validate()?;

    let backend_kind = if args.fixture {
        BackendKind::Fixture
    } else {
        args.backend.map_or(config.backend, |b| match b {
            BackendKindArg::Fixture => BackendKind::Fixture,
            BackendKindArg::Melbad => BackendKind::Melbad,
        })
    };

    let daemon_lifecycle =
        (backend_kind == BackendKind::Melbad).then(DaemonLifecycle::ensure_session);

    let mut backend: Box<dyn Backend + Send> = match backend_kind {
        BackendKind::Fixture => Box::<Fixture>::default(),
        BackendKind::Melbad => match daemon_lifecycle.as_ref() {
            Some(lifecycle) => Box::new(Melbad::session_supervised(lifecycle.supervisor())),
            None => Box::new(Melbad::session()),
        },
    };

    // The catalog lane (Apple Music reads/writes) gets a pool of 4 concurrent
    // worker threads sharing the same `MusicKit` client and cache, so album
    // art, lyrics, search, favorites, and library browsing run in parallel and
    // never block transport or each other.
    let mut catalog_lanes = Vec::new();
    for _ in 0..4 {
        if let Some(lane) = backend.catalog_lane() {
            catalog_lanes.push(lane);
        } else {
            break;
        }
    }
    let (catalog_tx, catalog_rx) = unbounded::<ClientRequest>();

    let tx_clone = event_tx.clone();
    let ctx = Ctx::try_new(
        backend.as_mut(),
        config,
        tx_clone,
        worker_tx.clone(),
        client_tx.clone(),
        (!catalog_lanes.is_empty()).then_some(catalog_tx),
        Scheduler::new((event_tx.clone(), client_tx.clone())),
    )
    .context("Failed to create app context")?;

    core::backend_thread::init(backend, client_rx.clone(), event_tx.clone())?;
    if !catalog_lanes.is_empty() {
        core::backend_thread::init_catalog_pool(catalog_lanes, &catalog_rx, &event_tx)?;
    }
    core::image_worker::init(worker_rx, event_tx.clone())?;

    let _config_watcher_guard = if let Some(config_path) = config_path {
        if ctx.config.enable_config_hot_reload {
            log::debug!("Enabling config hot reload for '{}'", config_path.display());
            Some(
                core::config_watcher::init(config_path, theme_path, event_tx.clone()).inspect_err(
                    |e| {
                        log::warn!("Failed to initialize config watcher: {e}");
                    },
                ),
            )
        } else {
            None
        }
    } else {
        log::warn!("No config file was detected, not watching config for changes");
        None
    };

    let enable_mouse = ctx.config.enable_mouse;
    let enable_focus_events = ctx.config.enable_focus_events;
    core::input::install_signal_handlers();
    let terminal =
        Terminal::setup(enable_mouse, enable_focus_events).context("Failed to setup terminal")?;
    core::input::init(event_tx.clone())?;

    let event_loop_handle = core::event_loop::init(ctx, event_rx, terminal)?;

    log::info!("Application initialized successfully");

    event_loop_handle.join().expect("event loop to not panic");

    Terminal::restore(enable_mouse, enable_focus_events);

    Ok(())
}
