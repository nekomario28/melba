//! Every `GlobalAction`/`CommonAction` variant with no Melba equivalent must
//! go through `ui::unsupported_action`, producing a warn `AppEvent::Status`
//! on the app-event channel (the `status_warn!` -> `StatusBarWriter` path).

use std::sync::{Arc, Once};

use crossbeam::channel::Receiver;
use rstest::rstest;

use crate::{
    AppEvent, Ctx,
    config::keys::GlobalAction,
    shared::{
        events::Level,
        keys::{ActionEvent, Actions},
        logging,
    },
    tests::fixtures::{app_event_channel, ctx},
    ui::Ui,
};

static LOGGER: Once = Once::new();

fn init_logger(tx: crossbeam::channel::Sender<AppEvent>) {
    LOGGER.call_once(|| {
        logging::init(tx).expect("test logger to initialize");
    });
}

#[rstest]
fn unsupported_global_actions_warn(
    ctx: Ctx,
    app_event_channel: (crossbeam::channel::Sender<AppEvent>, Receiver<AppEvent>),
) {
    init_logger(app_event_channel.0.clone());
    let rx = app_event_channel.1;

    let mut ctx = ctx;
    ctx.active_tab = ctx
        .config
        .tabs
        .names
        .first()
        .expect("a default tab")
        .clone();
    let mut ui = Ui::new(&ctx).expect("ui");

    let actions: Vec<GlobalAction> = vec![
        GlobalAction::Partition {
            name: Some("p".to_owned()),
            autocreate: false,
        },
        GlobalAction::Partition {
            name: None,
            autocreate: false,
        },
        GlobalAction::Command {
            command: "status".to_owned(),
            description: None,
        },
        GlobalAction::CommandMode,
        GlobalAction::CrossfadeUp,
        GlobalAction::CrossfadeDown,
        GlobalAction::Update,
        GlobalAction::Rescan,
        GlobalAction::ExternalCommand {
            prompt: false,
            command: Arc::new(vec!["echo".to_owned()]),
            description: None,
        },
        GlobalAction::ExternalCommand {
            prompt: true,
            command: Arc::new(vec!["echo".to_owned()]),
            description: None,
        },
        GlobalAction::ShowOutputs,
        GlobalAction::ShowDecoders,
        GlobalAction::AddRandom,
        GlobalAction::ShowDownloads,
    ];

    for action in actions {
        rx.try_iter().for_each(|_| {});
        let mut event = ActionEvent::from(Arc::new(vec![Actions::Global(action.clone())]));
        ui.handle_action(&mut event, &mut ctx)
            .expect("handle_action");

        let status = std::iter::from_fn(|| rx.recv_timeout(std::time::Duration::from_secs(2)).ok())
            .find_map(|ev| match ev {
                AppEvent::Status(message, level, _) => Some((message, level)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{action:?} produced no status event"));

        assert_eq!(status.1, Level::Warn, "{action:?} did not warn");
        assert!(
            status.0.contains("is not available in melba-tui"),
            "{action:?} produced unexpected message: {}",
            status.0
        );
    }
}
