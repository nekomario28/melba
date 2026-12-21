// Derived from rmpc rmpc/src/config/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD address/password/timeouts -> backend selection + backend
// timeouts; cava, yt-dlp, local-lrc and arbitrary command hooks removed
// (excluded scope / unreviewed hooks).
use std::{collections::HashMap, path::PathBuf, str::FromStr, time::Duration};

use album_art::{AlbumArtConfig, AlbumArtConfigFile, ImageMethodFile};
use anyhow::Result;
use artists::{Artists, ArtistsFile};
use clap::Parser;
use cli::{Args, OnOff};
use itertools::Itertools;
use search::SearchFile;
use serde::{Deserialize, Serialize};
use sort_mode::SortModeFile;
use tabs::{PaneType, Tabs, TabsFile, validate_tabs};
use theme::properties::SongPropertyFile;

pub mod album_art;
pub mod artists;
pub mod cli;
mod defaults;
pub mod keys;
mod search;
pub mod sort_mode;
pub mod tabs;
pub mod theme;
pub(crate) mod warnings;

pub use search::{FilterKindFile, Search};

use self::{
    keys::{KeyConfig, KeyConfigFile},
    theme::{ConfigColor, UiConfig},
};
use crate::{
    config::tabs::{SizedPaneOrSplit, Tab, TabName},
    shared::{duration_format::DurationFormat, terminal::TERMINAL},
    tmux,
};

/// Which playback backend `melba-tui` talks to. `Melbad` is the live daemon
/// and the default; `Fixture` is the synthetic demo backend.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    Fixture,
    #[default]
    Melbad,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone)]
pub struct Config {
    pub backend: BackendKind,
    pub volume_step: u8,
    pub max_fps: u32,
    pub scrolloff: usize,
    pub wrap_navigation: bool,
    pub keybinds: KeyConfig,
    pub normal_timeout_ms: u64,
    pub insert_timeout_ms: u64,
    pub enable_mouse: bool,
    pub enable_focus_events: bool,
    pub scroll_amount: usize,
    pub enable_config_hot_reload: bool,
    pub status_update_interval_ms: Option<u64>,
    pub select_current_song_on_change: bool,
    pub center_current_song_on_change: bool,
    pub rewind_to_start_sec: Option<u64>,
    pub theme: UiConfig,
    pub album_art: AlbumArtConfig,
    pub search: Search,
    pub artists: Artists,
    pub tabs: Tabs,
    pub original_tabs_definition: TabsFile,
    pub active_panes: Vec<PaneType>,
    pub duration_format: DurationFormat,
    pub quit_closes_modal: bool,
    pub queue_disable_current_item_style_timeout_ms: Option<Duration>,
    /// Synced-lyrics timing shift in milliseconds (upstream
    /// `lyrics_offset_ms`/`LrcOffset`).
    pub lyrics_offset_ms: i64,
}

impl Default for Config {
    fn default() -> Self {
        ConfigFile::default()
            .into_config(UiConfig::default(), true)
            .expect("Default config should be valid")
    }
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum ShowPlaylistsMode {
    All,
    None,
    #[default]
    NonRoot,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ConfigFile {
    pub backend: BackendKind,
    cache_dir: Option<PathBuf>,
    pub theme: Option<String>,
    volume_step: u8,
    pub max_fps: u32,
    scrolloff: usize,
    wrap_navigation: bool,
    status_update_interval_ms: Option<u64>,
    select_current_song_on_change: bool,
    center_current_song_on_change: bool,
    reflect_changes_to_playlist: bool,
    rewind_to_start_sec: Option<u64>,
    keep_state_on_song_change: bool,
    backend_read_timeout_ms: u64,
    backend_write_timeout_ms: u64,
    backend_idle_read_timeout_ms: Option<u64>,
    enable_mouse: bool,
    enable_focus_events: bool,
    scroll_amount: usize,
    pub enable_config_hot_reload: bool,
    enable_keepalive: bool,
    keybinds: KeyConfigFile,
    pub normal_timeout_ms: u64,
    pub insert_timeout_ms: u64,
    // Deprecated
    image_method: Option<ImageMethodFile>,
    album_art_max_size_px: Size,
    pub album_art: AlbumArtConfigFile,
    search: SearchFile,
    artists: ArtistsFile,
    tabs: TabsFile,
    pub ignore_leading_the: bool,
    pub browser_song_sort: Vec<SongPropertyFile>,
    pub show_playlists_in_browser: ShowPlaylistsMode,
    pub directories_sort: SortModeFile,
    pub directories_hidden_dirs: Vec<String>,
    pub duration_format: String,
    pub quit_closes_modal: bool,
    pub queue_disable_current_item_style_timeout_ms: Option<u64>,
    pub lyrics_offset_ms: i64,
}

#[derive(Debug, Serialize, Deserialize, Copy, Clone, PartialEq, Eq)]
pub struct Size {
    pub width: u16,
    pub height: u16,
}

impl Default for Size {
    fn default() -> Self {
        Self {
            width: 1200,
            height: 1200,
        }
    }
}

impl From<(u16, u16)> for Size {
    fn from(value: (u16, u16)) -> Self {
        Self {
            width: value.0,
            height: value.1,
        }
    }
}

impl Default for ConfigFile {
    fn default() -> Self {
        Self {
            backend: BackendKind::default(),
            keybinds: KeyConfigFile::default(),
            normal_timeout_ms: 1000,
            insert_timeout_ms: 1000,
            volume_step: 5,
            scrolloff: 0,
            status_update_interval_ms: Some(250),
            backend_write_timeout_ms: 5_000,
            backend_read_timeout_ms: 10_000,
            backend_idle_read_timeout_ms: None,
            max_fps: 30,
            theme: None,
            cache_dir: None,
            image_method: None,
            select_current_song_on_change: true,
            center_current_song_on_change: false,
            album_art_max_size_px: Size::default(),
            album_art: AlbumArtConfigFile {
                disabled_protocols: vec!["http://".to_string(), "https://".to_string()],
                ..Default::default()
            },
            search: SearchFile::default(),
            tabs: TabsFile::default(),
            enable_mouse: true,
            enable_focus_events: true,
            scroll_amount: 1,
            enable_config_hot_reload: true,
            enable_keepalive: true,
            wrap_navigation: false,
            artists: ArtistsFile::default(),
            ignore_leading_the: false,
            browser_song_sort: defaults::default_song_sort(),
            directories_sort: SortModeFile::SortFormat {
                group_by_type: true,
                reverse: false,
            },
            rewind_to_start_sec: None,
            keep_state_on_song_change: true,
            reflect_changes_to_playlist: false,
            show_playlists_in_browser: ShowPlaylistsMode::default(),
            directories_hidden_dirs: Vec::new(),
            duration_format: "%m:%S".to_string(),
            quit_closes_modal: false,
            queue_disable_current_item_style_timeout_ms: None,
            lyrics_offset_ms: 0,
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<()> {
        validate_tabs(&self.theme.layout, &self.tabs)
    }

    pub fn calc_active_panes(
        tabs: &HashMap<TabName, Tab>,
        layout: &SizedPaneOrSplit,
    ) -> Vec<PaneType> {
        tabs.values()
            .flat_map(|tab| tab.panes.panes_iter().map(|pane| pane.pane.clone()))
            .chain(layout.panes_iter().map(|pane| pane.pane.clone()))
            .unique()
            .collect_vec()
    }

    /// # Panics
    /// Panics if the built-in defaults fail to convert; they are tested.
    pub fn default_cli(_args: &mut Args) -> Config {
        ConfigFile::default()
            .into_config(UiConfig::default(), false)
            .expect("Default config should always convert")
    }

    pub fn default_with_album_art_check() -> Result<Config> {
        ConfigFile::default().into_config(UiConfig::default(), false)
    }
}

impl ConfigFile {
    pub fn into_config(
        self,
        theme: UiConfig,
        skip_album_art_check: bool,
    ) -> Result<Config, anyhow::Error> {
        let original_tabs_definition = self.tabs.clone();
        let tabs: Tabs = self
            .tabs
            .convert(&theme.components, &theme.border_symbol_sets)?;
        let active_panes = Config::calc_active_panes(&tabs.tabs, &theme.layout);

        let album_art_method = self.album_art.method;
        for (name, set) in [
            ("cache_dir", self.cache_dir.is_some()),
            (
                "backend_read_timeout_ms",
                self.backend_read_timeout_ms != 10_000,
            ),
            (
                "backend_write_timeout_ms",
                self.backend_write_timeout_ms != 5_000,
            ),
            (
                "backend_idle_read_timeout_ms",
                self.backend_idle_read_timeout_ms.is_some(),
            ),
            ("enable_keepalive", !self.enable_keepalive),
            ("keep_state_on_song_change", !self.keep_state_on_song_change),
            (
                "reflect_changes_to_playlist",
                self.reflect_changes_to_playlist,
            ),
            (
                "directories_hidden_dirs",
                !self.directories_hidden_dirs.is_empty(),
            ),
            (
                "show_playlists_in_browser",
                self.show_playlists_in_browser != ShowPlaylistsMode::NonRoot,
            ),
            ("ignore_leading_the", self.ignore_leading_the),
        ] {
            if set {
                warnings::removed("config option", name);
            }
        }
        if matches!(
            self.image_method.unwrap_or(self.album_art.method),
            album_art::ImageMethodFile::UeberzugWayland | album_art::ImageMethodFile::UeberzugX11
        ) {
            warnings::removed("image method", "Ueberzug");
        }
        if self.browser_song_sort != defaults::default_song_sort() {
            warnings::removed("config option", "browser_song_sort");
        }
        if self.directories_sort
            != (SortModeFile::SortFormat {
                group_by_type: true,
                reverse: false,
            })
        {
            warnings::removed("config option", "directories_sort");
        }
        let mut config = Config {
            backend: self.backend,
            tabs,
            original_tabs_definition,
            active_panes,
            volume_step: self.volume_step,
            max_fps: self.max_fps,
            scrolloff: self.scrolloff,
            wrap_navigation: self.wrap_navigation,
            status_update_interval_ms: self.status_update_interval_ms.map(|v| v.max(100)),
            enable_mouse: self.enable_mouse,
            enable_focus_events: self.enable_focus_events,
            scroll_amount: self.scroll_amount,
            enable_config_hot_reload: self.enable_config_hot_reload,
            normal_timeout_ms: self.normal_timeout_ms,
            insert_timeout_ms: self.insert_timeout_ms,
            keybinds: self.keybinds.try_into()?,
            select_current_song_on_change: self.select_current_song_on_change,
            center_current_song_on_change: self.center_current_song_on_change,
            search: self.search.try_into()?,
            artists: self.artists.into(),
            album_art: self.album_art.into(),
            theme,
            rewind_to_start_sec: self.rewind_to_start_sec,
            duration_format: DurationFormat::parse(&self.duration_format)?,
            quit_closes_modal: self.quit_closes_modal,
            queue_disable_current_item_style_timeout_ms: self
                .queue_disable_current_item_style_timeout_ms
                .map(Duration::from_millis),
            lyrics_offset_ms: self.lyrics_offset_ms,
        };

        if skip_album_art_check {
            return Ok(config);
        }

        let requested_method = self.image_method.unwrap_or(album_art_method);
        let is_tmux = tmux::is_inside_tmux();
        let tmux_passthrough = if is_tmux {
            match tmux::is_passthrough_enabled() {
                Ok(enabled) => enabled,
                Err(err) => {
                    log::warn!(err:?; "Could not query tmux allow-passthrough; falling back to block art");
                    false
                }
            }
        } else {
            true
        };
        if is_tmux && !tmux_passthrough {
            // Never silently mutate the user's tmux pane options; warn and
            // avoid graphics escape passthrough unless the user opts in.
            log::warn!(
                "tmux allow-passthrough is disabled; run `tmux set -g allow-passthrough on` for inline album art"
            );
            config.album_art.method = match requested_method {
                ImageMethodFile::None => album_art::ImageMethod::None,
                ImageMethodFile::Auto => album_art::ImageMethod::Block,
                other => TERMINAL.resolve_image_backend(other),
            };
        } else {
            config.album_art.method = TERMINAL.resolve_image_backend(requested_method);
        }

        Ok(config)
    }
}

impl FromStr for Args {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Args::try_parse_from(
            std::iter::once("").chain(s.split_whitespace()),
        )?)
    }
}

impl From<OnOff> for bool {
    fn from(value: OnOff) -> Self {
        match value {
            OnOff::On => true,
            OnOff::Off => false,
        }
    }
}
