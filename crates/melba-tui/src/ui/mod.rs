// Derived from rmpc rmpc/src/ui/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `rmpc_mpd` -> `crate::model`/`crate::backend`; actions with no
// Adapted: `PaneType::Home` pane routing added; `UiEvent::Database` refreshes `ctx.favorites`.
// Apple Music equivalent are removed from the runtime enums (config files
// warn+drop them at load); `ToggleRepeat` cycles `RepeatMode` via
// `set_repeat` (`Cmd::SetLoop(0/1/2)`); `Save{current}` adds the current song
// to a library playlist; IPC/remote removed. Event/query routing extended
// for the 4b browser panes; `panes` is `pub(crate)` for test-driven pane setup.
pub mod browser;
pub mod dir_or_song;
pub mod dirstack;
pub mod image;
pub mod input;
pub mod modals;
pub mod panes;
pub mod song_ext;
pub mod tab_screen;
pub mod widgets;

use std::{collections::HashMap, time::Duration};

use anyhow::{Context as _, Result, anyhow};
use itertools::Itertools as _;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    widgets::Block,
};

use crate::{
    config::keys::{CommonAction, GlobalAction, actions::SaveKind},
    config::{
        Config,
        tabs::{SizedPaneOrSplit, TabName},
        theme::level_styles::LevelStyles,
    },
    ctx::Ctx,
    model::{BackendEvent, Bound as _, State, ValueChange},
    shared::{events::Level, id::Id, keys::ActionEvent, mouse_event::MouseEvent},
    ui::{
        input::InputResultEvent,
        modals::{
            Modal,
            info_list_modal::{InfoListModal, SongCtx},
            keybinds::KeybindsModal,
        },
        panes::{Pane, PaneContainer, Panes, pane_call},
        tab_screen::TabScreen,
    },
};

pub const FILTER_PREFIX: &str = "[FILTER]:";

#[derive(Debug, Clone, PartialEq)]
pub struct StatusMessage {
    pub message: String,
    pub level: Level,
    pub created: std::time::Instant,
    pub timeout: std::time::Duration,
}

impl StatusMessage {
    pub fn new(message: impl Into<String>, level: Level, timeout: std::time::Duration) -> Self {
        Self {
            message: message.into(),
            level,
            created: std::time::Instant::now(),
            timeout,
        }
    }

    pub fn is_error(&self) -> bool {
        matches!(self.level, Level::Error)
    }
}

#[derive(Debug)]
pub enum UiAppEvent {
    PopModal(Id),
    PopConfigErrorModal,
    ChangeTab(TabName),
    Modal(Box<dyn modals::Modal + Send + Sync>),
}

#[derive(Debug)]
pub enum UiEvent {
    Player,
    QueueChanged,
    Database,
    StoredPlaylist,
    LogAdded(Vec<u8>),
    ModalOpened,
    ModalClosed,
    Exit,
    SongChanged,
    ArtworkChanged,
    FavoritesChanged,
    Reconnected,
    TabChanged(TabName),
    ConfigChanged,
    PlaybackStateChanged,
    DisableQueueHighlight,
    ImageEncoded {
        data: crate::ui::image::facade::EncodeData,
    },
    ImageEncodeFailed {
        err: anyhow::Error,
    },
}

pub struct Ui<'ui> {
    /// `pub(crate)` for tests that drive a specific pane (snapshot setup).
    pub(crate) panes: PaneContainer<'ui>,
    modals: Vec<Box<dyn Modal>>,
    tabs: HashMap<TabName, TabScreen>,
    layout: SizedPaneOrSplit,
    area: Rect,
}

macro_rules! active_tab_call {
    ($self:ident, $ctx:ident, $fn:ident($($param:expr),+)) => {
        $self.tabs
            .get_mut(&$ctx.active_tab)
            .context(anyhow!("Expected tab '{}' to be defined. Please report this along with your config.", $ctx.active_tab))?
            .$fn(&mut $self.panes, $($param),+)
    }
}

impl<'ui> Ui<'ui> {
    pub fn new(ctx: &Ctx) -> Result<Ui<'ui>> {
        Ok(Self {
            panes: PaneContainer::new(ctx)?,
            layout: ctx.config.theme.layout.clone(),
            modals: Vec::default(),
            area: Rect::default(),
            tabs: Self::init_tabs(ctx)?,
        })
    }

    fn init_tabs(ctx: &Ctx) -> Result<HashMap<TabName, TabScreen>> {
        ctx.config
            .tabs
            .tabs
            .iter()
            .map(|(name, screen)| -> Result<_> {
                Ok((name.clone(), TabScreen::new(screen.panes.clone())?))
            })
            .try_collect()
    }

    fn calc_areas(&mut self, area: Rect, _ctx: &Ctx) {
        self.area = area;
    }

    pub fn change_tab(&mut self, new_tab: TabName, ctx: &mut Ctx) -> Result<()> {
        self.layout.for_each_pane(
            self.area,
            &mut |pane, _, _, _, _| {
                match self.panes.get_mut(&pane.pane, ctx)? {
                    Panes::TabContent => {
                        active_tab_call!(self, ctx, on_hide(ctx))?;
                    }
                    _ => {}
                }
                Ok(())
            },
            ctx,
        )?;

        ctx.active_tab = new_tab.clone();
        self.on_event(UiEvent::TabChanged(new_tab), ctx)?;

        self.layout.for_each_pane(
            self.area,
            &mut |pane, pane_area, _, _, _| {
                match self.panes.get_mut(&pane.pane, ctx)? {
                    Panes::TabContent => {
                        active_tab_call!(self, ctx, before_show(pane_area, ctx))?;
                    }
                    _ => {}
                }
                Ok(())
            },
            ctx,
        )
    }

    pub fn render(&mut self, frame: &mut Frame, ctx: &mut Ctx) -> Result<()> {
        self.area = frame.area();
        if let Some(bg_color) = ctx.config.theme.background_color {
            frame.render_widget(
                Block::default().style(Style::default().bg(bg_color)),
                frame.area(),
            );
        }

        self.layout.for_each_pane_custom_data(
            self.area,
            &mut *frame,
            &mut |pane, pane_area, block, block_area, bg_color, frame| {
                match self.panes.get_mut(&pane.pane, ctx)? {
                    Panes::TabContent => {
                        active_tab_call!(self, ctx, render(frame, pane_area, ctx))?;
                    }
                    mut pane_instance => {
                        pane_call!(pane_instance, render(frame, pane_area, ctx))?;
                    }
                }
                if let Some(bg_color) = bg_color {
                    frame.render_widget(
                        Block::default().style(Style::default().bg(bg_color)),
                        pane_area,
                    );
                }
                let border_style = pane
                    .border_style
                    .unwrap_or_else(|| ctx.config.as_border_style());
                frame.render_widget(block.border_style(border_style), block_area);
                Ok(())
            },
            &mut |block, block_area, background_color, frame| {
                if let Some(bg_color) = background_color {
                    frame.render_widget(
                        Block::default().style(Style::default().bg(bg_color)),
                        block.inner(block_area),
                    );
                }
                frame.render_widget(block, block_area);
                Ok(())
            },
            ctx,
        )?;

        if ctx.config.theme.modal_backdrop && !self.modals.is_empty() {
            let buffer = frame.buffer_mut();
            buffer.set_style(*buffer.area(), Style::default().fg(Color::DarkGray));
        }

        for modal in &mut self.modals {
            modal.render(frame, ctx)?;
        }

        Ok(())
    }

    pub fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &mut Ctx) -> Result<()> {
        if let Some(ref mut modal) = self.modals.last_mut() {
            modal.handle_mouse_event(event, ctx)?;
            return Ok(());
        }

        let mut header_action = None;
        self.layout.for_each_pane(
            self.area,
            &mut |pane, pane_area, _, _, _| {
                match self.panes.get_mut(&pane.pane, ctx)? {
                    Panes::TabContent => {
                        active_tab_call!(self, ctx, handle_mouse_event(event, ctx))?;
                    }
                    Panes::Property(prop_pane) => {
                        if header_action.is_none() {
                            header_action = prop_pane.click_action(pane_area, event);
                        }
                    }
                    mut pane_instance => {
                        pane_call!(pane_instance, handle_mouse_event(event, ctx))?;
                    }
                }
                Ok(())
            },
            ctx,
        )?;

        if let Some(action) = header_action {
            use crate::ui::panes::property::HeaderClickAction;
            match action {
                HeaderClickAction::PrevTrack if ctx.status.state != State::Stop => {
                    let rewind_to_start = ctx.config.rewind_to_start_sec;
                    let elapsed_sec = ctx.effective_elapsed().as_secs();
                    let rewinding = rewind_to_start.is_some_and(|v| elapsed_sec >= v);
                    if rewinding {
                        ctx.seek_optimistic(Duration::ZERO);
                    } else {
                        ctx.clear_pending_seek();
                    }
                    ctx.command(move |_, client| {
                        if rewinding {
                            client.seek_current(ValueChange::Set(0))?;
                        } else {
                            client.prev()?;
                        }
                        Ok(())
                    });
                }
                HeaderClickAction::TogglePause => {
                    ctx.command(move |_, client| {
                        client.toggle_pause()?;
                        Ok(())
                    });
                }
                HeaderClickAction::NextTrack if ctx.status.state != State::Stop => {
                    ctx.clear_pending_seek();
                    ctx.command(move |_, client| {
                        client.next()?;
                        Ok(())
                    });
                }
                HeaderClickAction::CycleRepeat => {
                    let next = ctx.status.repeat.cycle();
                    ctx.status.repeat = next;
                    ctx.command(move |_, client| {
                        client.set_repeat(next)?;
                        Ok(())
                    });
                }
                HeaderClickAction::ToggleShuffle => {
                    let next = !ctx.status.random;
                    ctx.status.random = next;
                    ctx.command(move |_, client| {
                        client.random(next)?;
                        Ok(())
                    });
                }
                HeaderClickAction::PrevTrack | HeaderClickAction::NextTrack => {}
            }
        }

        ctx.render()?;

        Ok(())
    }

    pub fn handle_action(
        &mut self,
        key: &mut ActionEvent,
        ctx: &mut Ctx,
    ) -> Result<KeyHandleResult> {
        if let Some(ref mut modal) = self.modals.last_mut() {
            if ctx.config.quit_closes_modal
                && let Some(action) = key.claim_global()
            {
                if matches!(action, GlobalAction::Quit) {
                    modal.hide(ctx)?;
                    return Ok(KeyHandleResult::None);
                }

                key.abandon();
            }

            modal.handle_key(key, ctx)?;
            return Ok(KeyHandleResult::None);
        }

        active_tab_call!(self, ctx, handle_action(key, ctx))?;

        if let Some(action) = key.claim_global() {
            match action {
                GlobalAction::NextTrack if ctx.status.state != State::Stop => {
                    ctx.clear_pending_seek();
                    ctx.command(move |_, client| {
                        client.next()?;
                        Ok(())
                    });
                }
                GlobalAction::PreviousTrack if ctx.status.state != State::Stop => {
                    let rewind_to_start = ctx.config.rewind_to_start_sec;
                    let elapsed_sec = ctx.effective_elapsed().as_secs();
                    let rewinding = rewind_to_start.is_some_and(|v| elapsed_sec >= v);
                    if rewinding {
                        ctx.seek_optimistic(Duration::ZERO);
                    } else {
                        ctx.clear_pending_seek();
                    }
                    ctx.command(move |_, client| {
                        if rewinding {
                            client.seek_current(ValueChange::Set(0))?;
                        } else {
                            client.prev()?;
                        }
                        Ok(())
                    });
                }
                GlobalAction::Stop if matches!(ctx.status.state, State::Play | State::Pause) => {
                    ctx.clear_pending_seek();
                    ctx.command(move |_, client| {
                        client.stop()?;
                        Ok(())
                    });
                }
                GlobalAction::ToggleRepeat => {
                    // Apple Music repeat control: Off -> All -> One -> Off
                    // (`Cmd::SetLoop(0/1/2)`).
                    let mode = ctx.status.repeat.cycle();
                    ctx.status.repeat = mode;
                    ctx.render()?;
                    ctx.command(move |_, client| {
                        client.set_repeat(mode)?;
                        Ok(())
                    });
                }
                GlobalAction::ToggleRandom => {
                    let random = !ctx.status.random;
                    ctx.status.random = random;
                    ctx.render()?;
                    ctx.command(move |_, client| {
                        client.random(random)?;
                        Ok(())
                    });
                }
                GlobalAction::TogglePause => {
                    if matches!(ctx.status.state, State::Play | State::Pause) {
                        ctx.command(move |_, client| {
                            client.toggle_pause()?;
                            Ok(())
                        });
                    } else {
                        ctx.command(move |_, client| {
                            client.play()?;
                            Ok(())
                        });
                    }
                }
                GlobalAction::Pause => {
                    if matches!(ctx.status.state, State::Play) {
                        ctx.command(move |_, client| {
                            client.pause(true)?;
                            Ok(())
                        });
                    } else {
                        crate::status_warn!("Can't pause when not playing");
                    }
                }
                GlobalAction::Unpause => {
                    if matches!(ctx.status.state, State::Pause) {
                        ctx.command(move |_, client| {
                            client.pause(false)?;
                            Ok(())
                        });
                    } else {
                        crate::status_warn!("Can't unpause when not paused");
                    }
                }
                GlobalAction::VolumeUp => {
                    let step = ctx.config.volume_step;
                    ctx.status.volume.inc_by(step.into());
                    ctx.render()?;
                    ctx.command(move |_, client| {
                        client.volume(ValueChange::Increase(step.into()))?;
                        Ok(())
                    });
                }
                GlobalAction::VolumeDown => {
                    let step = ctx.config.volume_step;
                    ctx.status.volume.dec_by(step.into());
                    ctx.render()?;
                    ctx.command(move |_, client| {
                        client.volume(ValueChange::Decrease(step.into()))?;
                        Ok(())
                    });
                }
                GlobalAction::SeekForward
                    if matches!(ctx.status.state, State::Play | State::Pause) =>
                {
                    let target = ctx
                        .effective_elapsed()
                        .saturating_add(Duration::from_secs(5));
                    ctx.seek_optimistic(target);
                    ctx.command(move |_, client| {
                        client.seek_current(ValueChange::Increase(5))?;
                        Ok(())
                    });
                }
                GlobalAction::SeekBack
                    if matches!(ctx.status.state, State::Play | State::Pause) =>
                {
                    let target = ctx
                        .effective_elapsed()
                        .saturating_sub(Duration::from_secs(5));
                    ctx.seek_optimistic(target);
                    ctx.command(move |_, client| {
                        client.seek_current(ValueChange::Decrease(5))?;
                        Ok(())
                    });
                }
                GlobalAction::SeekToStart
                    if matches!(ctx.status.state, State::Play | State::Pause) =>
                {
                    ctx.seek_optimistic(Duration::ZERO);
                    ctx.command(move |_, client| {
                        client.seek_current(ValueChange::Set(0))?;
                        Ok(())
                    });
                }
                GlobalAction::NextTab => {
                    self.change_tab(ctx.config.next_screen(&ctx.active_tab), ctx)?;
                    ctx.render()?;
                }
                GlobalAction::PreviousTab => {
                    self.change_tab(ctx.config.prev_screen(&ctx.active_tab), ctx)?;
                    ctx.render()?;
                }
                GlobalAction::SwitchToTab(name) => {
                    if ctx.config.tabs.names.contains(name) {
                        self.change_tab(name.clone(), ctx)?;
                        ctx.render()?;
                    } else {
                        crate::status_error!(
                            "Tab with name '{}' does not exist. Check your configuration.",
                            name
                        );
                    }
                }
                GlobalAction::NextTrack => {}
                GlobalAction::PreviousTrack => {}
                GlobalAction::Stop => {}
                GlobalAction::SeekBack => {}
                GlobalAction::SeekForward => {}
                GlobalAction::SeekToStart => {}
                GlobalAction::Quit => return Ok(KeyHandleResult::Quit),
                GlobalAction::ShowHelp => {
                    let modal = KeybindsModal::new(ctx);
                    crate::modal!(ctx, modal);
                }
                GlobalAction::ShowCurrentSongInfo => {
                    if let Some(current_song) = ctx.current_song() {
                        crate::modal!(
                            ctx,
                            InfoListModal::builder()
                                .items(SongCtx(current_song, ctx))
                                .title("Song info")
                                .column_widths(&[30, 70])
                                .build()
                        );
                    } else {
                        crate::status_info!("No song is currently playing");
                    }
                }
            }
        } else if let Some(CommonAction::Save {
            kind,
            current: true,
        }) = key.claim_common()
            && let Some(current) = ctx.current_song()
        {
            match kind {
                SaveKind::Playlist {
                    name,
                    duplicates_strategy,
                    ..
                } => {
                    crate::ui::modals::menu::add_to_named_playlist(
                        name.clone(),
                        vec![current.file.clone()],
                        *duplicates_strategy,
                        ctx,
                    );
                }
                SaveKind::Modal {
                    duplicates_strategy,
                    ..
                } => {
                    crate::ui::modals::menu::add_to_playlist_or_show_modal(
                        vec![current.file.clone()],
                        *duplicates_strategy,
                        ctx,
                    );
                }
            }
        }

        Ok(KeyHandleResult::None)
    }

    pub fn handle_insert_mode(
        &mut self,
        action: Option<&mut ActionEvent>,
        buf: &[crate::config::keys::Key],
        ctx: &mut Ctx,
    ) -> Result<()> {
        if let Some(action) = action {
            // We got some resolved keybind in insert mode. Currently only
            // Confirm and Close are possible to be bound there so
            // this is fine.
            let kind = match action.claim_common() {
                Some(CommonAction::Confirm) => InputResultEvent::Confirm,
                Some(CommonAction::Close) => InputResultEvent::Cancel,
                other => {
                    log::error!(other:?; "Expected Confirm or Close action in insert mode");
                    return Ok(());
                }
            };

            if let Some(ref mut modal) = self.modals.last_mut() {
                modal.handle_insert_mode(kind, ctx)?;
            } else {
                active_tab_call!(self, ctx, handle_insert_mode(kind, ctx))?;
            }

            ctx.input.normal_mode();
        } else {
            // Resolve each buffered key individually
            for key in buf {
                if let Some(kind) = ctx
                    .input
                    .handle_input(crate::ui::input::InputEvent::from_key_event(*key))
                {
                    if let Some(ref mut modal) = self.modals.last_mut() {
                        modal.handle_insert_mode(kind, ctx)?;
                    } else {
                        active_tab_call!(self, ctx, handle_insert_mode(kind, ctx))?;
                    }
                }
            }
        }

        ctx.render()?;
        Ok(())
    }

    pub fn before_show(&mut self, area: Rect, ctx: &mut Ctx) -> Result<()> {
        self.calc_areas(area, ctx);

        self.layout.for_each_pane(
            self.area,
            &mut |pane, pane_area, _, _, _| {
                match self.panes.get_mut(&pane.pane, ctx)? {
                    Panes::TabContent => {
                        active_tab_call!(self, ctx, before_show(pane_area, ctx))?;
                    }
                    mut pane_instance => {
                        pane_call!(pane_instance, calculate_areas(pane_area, ctx))?;
                        pane_call!(pane_instance, before_show(ctx))?;
                    }
                }
                Ok(())
            },
            ctx,
        )
    }

    pub fn on_ui_app_event(&mut self, event: UiAppEvent, ctx: &mut Ctx) -> Result<()> {
        match event {
            UiAppEvent::Modal(modal) => {
                let existing_modal = modal.replacement_id().and_then(|id| {
                    self.modals
                        .iter_mut()
                        .find(|m| m.replacement_id().as_ref().is_some_and(|m_id| *m_id == id))
                });

                if let Some(existing_modal) = existing_modal {
                    *existing_modal = modal;
                } else {
                    self.modals.push(modal);
                }

                self.on_event(UiEvent::ModalOpened, ctx)?;
                ctx.render()?;
            }
            UiAppEvent::PopConfigErrorModal => {
                let original_len = self.modals.len();
                self.modals.retain(|m| {
                    m.replacement_id()
                        .is_none_or(|id| id != crate::core::config_watcher::ERROR_CONFIG_MODAL_ID)
                });
                let new_len = self.modals.len();
                if original_len != new_len {
                    if new_len == 0 {
                        self.on_event(UiEvent::ModalClosed, ctx)?;
                    }
                    ctx.render()?;
                }
            }
            UiAppEvent::PopModal(id) => {
                let original_len = self.modals.len();
                self.modals.retain(|m| m.id() != id);
                let new_len = self.modals.len();
                if original_len != new_len {
                    if new_len == 0 {
                        self.on_event(UiEvent::ModalClosed, ctx)?;
                    }
                    ctx.render()?;
                }
            }
            UiAppEvent::ChangeTab(tab_name) => {
                self.change_tab(tab_name, ctx)?;
                ctx.render()?;
            }
        }
        Ok(())
    }

    pub fn resize(&mut self, area: Rect, ctx: &Ctx) -> Result<()> {
        log::trace!(area:?; "Terminal was resized");
        self.calc_areas(area, ctx);

        self.layout.for_each_pane(
            self.area,
            &mut |pane, pane_area, _, _, _| {
                match self.panes.get_mut(&pane.pane, ctx)? {
                    Panes::TabContent => {
                        active_tab_call!(self, ctx, resize(pane_area, ctx))?;
                    }
                    mut pane_instance => {
                        pane_call!(pane_instance, calculate_areas(pane_area, ctx))?;
                        pane_call!(pane_instance, resize(pane_area, ctx))?;
                    }
                }
                Ok(())
            },
            ctx,
        )
    }

    pub fn on_event(&mut self, mut event: UiEvent, ctx: &mut Ctx) -> Result<()> {
        match event {
            UiEvent::Database => {
                ctx.input.clear_all_buffers();
                ctx.refresh_favorites();
                crate::status_warn!(
                    "The music database has been updated. Some parts of the UI may have been reinitialized to prevent inconsistent behaviours."
                );
            }
            UiEvent::SongChanged => {
                if let Some(song) = ctx.current_song() {
                    ctx.request_favorite_states(vec![song.file.clone()]);
                }
            }
            UiEvent::ConfigChanged => {
                // Call on_hide for all panes in the current tab and current
                // layout because they might not be visible
                // after the change
                self.layout.for_each_pane(
                    self.area,
                    &mut |pane, _, _, _, _| {
                        match self.panes.get_mut(&pane.pane, ctx)? {
                            Panes::TabContent => {
                                active_tab_call!(self, ctx, on_hide(ctx))?;
                            }
                            mut pane_instance => {
                                pane_call!(pane_instance, on_hide(ctx))?;
                            }
                        }
                        Ok(())
                    },
                    ctx,
                )?;

                self.layout = ctx.config.theme.layout.clone();
                let new_active_tab = ctx
                    .config
                    .tabs
                    .names
                    .iter()
                    .find(|tab| tab == &&ctx.active_tab)
                    .or(ctx.config.tabs.names.first())
                    .context("Expected at least one tab")?;

                let mut old_other_panes = std::mem::take(&mut self.panes.others);
                for (key, new_other_pane) in PaneContainer::init_other_panes(ctx) {
                    let old = old_other_panes.remove(&key);
                    self.panes.others.insert(key, old.unwrap_or(new_other_pane));
                }
                // We have to be careful about the order of operations here as
                // they might cause a panic if done incorrectly
                self.tabs = Self::init_tabs(ctx)?;
                ctx.active_tab = new_active_tab.clone();
                self.on_event(UiEvent::TabChanged(new_active_tab.clone()), ctx)?;

                // Call before_show here, because we have "hidden" all the panes
                // before and this will force them to
                // reinitialize
                self.before_show(self.area, ctx)?;
            }
            _ => {}
        }

        for pane_type in &ctx.config.active_panes {
            let visible = self
                .tabs
                .get(&ctx.active_tab)
                .is_some_and(|tab| tab.panes.panes_iter().any(|pane| pane.pane == *pane_type))
                || self.layout.panes_iter().any(|pane| pane.pane == *pane_type);

            match self.panes.get_mut(pane_type, ctx)? {
                Panes::Home(p) => p.on_event(&mut event, visible, ctx),
                Panes::Queue(p) => p.on_event(&mut event, visible, ctx),
                Panes::QueueHeader(p) => p.on_event(&mut event, visible, ctx),
                Panes::Artists(p) | Panes::Albums(p) => p.on_event(&mut event, visible, ctx),
                Panes::Playlists(p) => p.on_event(&mut event, visible, ctx),
                Panes::RecentlyPlayed(p) => p.on_event(&mut event, visible, ctx),
                Panes::Search(p) => p.on_event(&mut event, visible, ctx),
                Panes::AlbumArt(p) => p.on_event(&mut event, visible, ctx),
                Panes::Lyrics(p) => p.on_event(&mut event, visible, ctx),
                Panes::ProgressBar(p) => p.on_event(&mut event, visible, ctx),
                Panes::Header(p) => p.on_event(&mut event, visible, ctx),
                Panes::Tabs(p) => p.on_event(&mut event, visible, ctx),
                Panes::Others(p) => p.on_event(&mut event, visible, ctx),
                // Property and the dummy TabContent pane do not need to receive
                // events
                Panes::Property(_) | Panes::TabContent => Ok(()),
                // Empty pane is a noop, no events
                Panes::Empty(_) => Ok(()),
            }?;
        }

        for modal in &mut self.modals {
            modal.on_event(&mut event, ctx)?;
        }

        Ok(())
    }

    pub(crate) fn on_command_finished(
        &mut self,
        id: &'static str,
        pane: Option<crate::config::tabs::PaneType>,
        mut data: crate::backend::QueryResult,
        ctx: &mut Ctx,
    ) -> Result<()> {
        // Favorites: any pane that loads songs gets their favorite state
        // merged into `ctx.favorites` (async; never blocks the UI thread).
        {
            let inner = match &data {
                crate::backend::QueryResult::Generated { inner, .. } => inner.as_ref(),
                other => other,
            };
            let uris: Vec<String> = match inner {
                crate::backend::QueryResult::SongsList { data, .. }
                | crate::backend::QueryResult::RecentlyPlayedList(data) => {
                    data.iter().map(|s| s.file.clone()).collect()
                }
                crate::backend::QueryResult::SearchList(results) => {
                    results.songs.iter().map(|s| s.file.clone()).collect()
                }
                crate::backend::QueryResult::ArtistPage { top_songs, .. } => {
                    top_songs.iter().map(|s| s.file.clone()).collect()
                }
                _ => Vec::new(),
            };
            ctx.request_favorite_states(uris);
        }

        if let Some(pane_type) = pane {
            {
                let visible =
                    self.tabs.get(&ctx.active_tab).is_some_and(|tab| {
                        tab.panes.panes_iter().any(|pane| pane.pane == pane_type)
                    }) || self.layout.panes_iter().any(|pane| pane.pane == pane_type);

                match self.panes.get_mut(&pane_type, ctx)? {
                    Panes::Home(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::Queue(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::QueueHeader(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::Artists(p) | Panes::Albums(p) => {
                        p.on_query_finished(id, data, visible, ctx)
                    }
                    Panes::Playlists(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::RecentlyPlayed(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::Search(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::AlbumArt(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::Lyrics(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::ProgressBar(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::Header(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::Tabs(p) => p.on_query_finished(id, data, visible, ctx),
                    Panes::Others(p) => p.on_query_finished(id, data, visible, ctx),
                    // Property and the dummy TabContent pane do not need to
                    // receive command notifications
                    Panes::Property(_) | Panes::TabContent => Ok(()),
                    // Empty pane is a noop, no commands
                    Panes::Empty(_) => Ok(()),
                }?;
            }
        } else {
            if let crate::backend::QueryResult::DuplicateCheck(check) = data {
                // Ask-strategy duplicate check resolved: ask (or add
                // directly when nothing is duplicated).
                crate::ui::modals::menu::resolve_duplicate_check(*check, ctx);
                return Ok(());
            }
            // Upstream routes unclaimed query results to all open modals;
            // the Outputs/Decoders modal ids do not exist in melba-tui.
            for modal in &mut self.modals {
                modal.on_query_finished(id, &mut data, ctx)?;
            }
        }

        Ok(())
    }
}

impl TryFrom<BackendEvent> for UiEvent {
    type Error = ();

    fn try_from(event: BackendEvent) -> Result<Self, ()> {
        Ok(match event {
            BackendEvent::Player => UiEvent::Player,
            BackendEvent::Database => UiEvent::Database,
            BackendEvent::StoredPlaylist => UiEvent::StoredPlaylist,
            _ => return Err(()),
        })
    }
}

/// Central sink for keybind actions that have no Melba equivalent. Emits a
#[derive(Debug)]
pub enum KeyHandleResult {
    None,
    Quit,
}

impl From<&Level> for Color {
    fn from(value: &Level) -> Self {
        match value {
            Level::Info => Color::Blue,
            Level::Warn => Color::Yellow,
            Level::Error => Color::Red,
            Level::Debug => Color::LightGreen,
            Level::Trace => Color::Magenta,
        }
    }
}

impl Level {
    pub fn into_style(self, config: &LevelStyles) -> Style {
        match self {
            Level::Trace => config.trace,
            Level::Debug => config.debug,
            Level::Warn => config.warn,
            Level::Error => config.error,
            Level::Info => config.info,
        }
    }
}

impl Config {
    fn next_screen(&self, current_screen: &TabName) -> TabName {
        let names = &self.tabs.names;
        names
            .iter()
            .enumerate()
            .find(|(_, s)| *s == current_screen)
            .and_then(|(idx, _)| names.get((idx + 1) % names.len()))
            .unwrap_or(current_screen)
            .clone()
    }

    fn prev_screen(&self, current_screen: &TabName) -> TabName {
        let names = &self.tabs.names;
        self.tabs
            .names
            .iter()
            .enumerate()
            .find(|(_, s)| *s == current_screen)
            .and_then(|(idx, _)| {
                names.get((if idx == 0 { names.len() - 1 } else { idx - 1 }) % names.len())
            })
            .unwrap_or(current_screen)
            .clone()
    }

    pub(crate) fn as_border_style(&self) -> ratatui::style::Style {
        self.theme.borders_style
    }

    pub(crate) fn as_focused_border_style(&self) -> ratatui::style::Style {
        self.theme.highlight_border_style
    }

    pub(crate) fn as_text_style(&self) -> ratatui::style::Style {
        self.theme
            .text_color
            .map(|color| Style::default().fg(color))
            .unwrap_or_default()
    }

    pub(crate) fn as_styled_scrollbar(&self) -> Option<ratatui::widgets::Scrollbar<'_>> {
        let scrollbar = self.theme.scrollbar.as_ref()?;
        let symbols = &scrollbar.symbols;
        Some(
            ratatui::widgets::Scrollbar::default()
                .orientation(ratatui::widgets::ScrollbarOrientation::VerticalRight)
                .track_symbol(if symbols[0].is_empty() {
                    None
                } else {
                    Some(&symbols[0])
                })
                .thumb_symbol(&scrollbar.symbols[1])
                .begin_symbol(if symbols[2].is_empty() {
                    None
                } else {
                    Some(&symbols[2])
                })
                .end_symbol(if symbols[3].is_empty() {
                    None
                } else {
                    Some(&symbols[3])
                })
                .track_style(scrollbar.track_style)
                .begin_style(scrollbar.ends_style)
                .end_style(scrollbar.ends_style)
                .thumb_style(scrollbar.thumb_style),
        )
    }
}
