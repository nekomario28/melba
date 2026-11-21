// Derived from rmpc rmpc/src/config/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: MPD address/password/timeouts -> backend selection + backend
// timeouts; cava, yt-dlp, local-lrc and arbitrary command hooks removed
// (excluded scope / unreviewed hooks).
use std::{collections::HashMap, path::PathBuf, str::FromStr, sync::Arc, time::Duration};

use crate::shared::paths::utils::absolute_env_var_expand_path;
use album_art::{AlbumArtConfig, AlbumArtConfigFile, ImageMethodFile};
use anyhow::{Context, Result};
use artists::{Artists, ArtistsFile};
use clap::Parser;
use cli::{Args, OnOff, OnOffOneshot};
use itertools::Itertools;
use search::SearchFile;
use serde::{Deserialize, Serialize};
use sort_mode::{SortMode, SortModeFile, SortOptions};
use tabs::{PaneType, Tabs, TabsFile, validate_tabs};
use theme::properties::{SongProperty, SongPropertyFile};

pub mod album_art;
pub mod artists;
pub mod cli;
mod defaults;
pub mod keys;
mod search;
pub mod sort_mode;
pub mod tabs;
pub mod theme;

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

/// Which playback backend `melba-tui` talks to. `Fixture` is the synthetic
/// demo backend (slice 2); `Melbad` is the live daemon (slice 3).
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    #[default]
    Fixture,
    Melbad,
}

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone)]
pub struct Config {
    pub backend: BackendKind,
    pub cache_dir: Option<PathBuf>,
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
    pub enable_keepalive: bool,
    pub status_update_interval_ms: Option<u64>,
    pub select_current_song_on_change: bool,
    pub center_current_song_on_change: bool,
    pub reflect_changes_to_playlist: bool,
    pub rewind_to_start_sec: Option<u64>,
    pub keep_state_on_song_change: bool,
    pub backend_read_timeout: Duration,
    pub backend_write_timeout: Duration,
    pub backend_idle_read_timeout_ms: Option<Duration>,
    pub theme: UiConfig,
    pub theme_name: Option<String>,
    pub album_art: AlbumArtConfig,
    pub search: Search,
    pub artists: Artists,
    pub tabs: Tabs,
    pub original_tabs_definition: TabsFile,
    pub active_panes: Vec<PaneType>,
    pub browser_song_sort: Arc<SortOptions>,
    pub show_playlists_in_browser: ShowPlaylistsMode,
    pub directories_sort: Arc<SortOptions>,
    pub directories_hidden_dirs: Arc<Vec<String>>,
    pub duration_format: DurationFormat,
    pub quit_closes_modal: bool,
    pub queue_disable_current_item_style_timeout_ms: Option<Duration>,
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
            status_update_interval_ms: Some(1000),
            backend_write_timeout_ms: 5_000,
            backend_read_timeout_ms: 10_000,
            backend_idle_read_timeout_ms: None,
            max_fps: 30,
            theme: None,
            cache_dir: None,
            image_method: None,
            select_current_song_on_change: false,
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
        let mut config = Config {
            backend: self.backend,
            theme_name: self.theme,
            cache_dir: self
                .cache_dir
                .map_or(Ok(None), |v| -> Result<Option<PathBuf>> {
                    absolute_env_var_expand_path(&v)
                })
                .context("Invalid cache_dir path")?,
            tabs,
            original_tabs_definition,
            active_panes,
            volume_step: self.volume_step,
            max_fps: self.max_fps,
            scrolloff: self.scrolloff,
            wrap_navigation: self.wrap_navigation,
            status_update_interval_ms: self.status_update_interval_ms.map(|v| v.max(100)),
            backend_read_timeout: Duration::from_millis(self.backend_read_timeout_ms),
            backend_write_timeout: Duration::from_millis(self.backend_write_timeout_ms),
            backend_idle_read_timeout_ms: self
                .backend_idle_read_timeout_ms
                .map(Duration::from_millis),
            enable_mouse: self.enable_mouse,
            enable_focus_events: self.enable_focus_events,
            scroll_amount: self.scroll_amount,
            enable_config_hot_reload: self.enable_config_hot_reload,
            enable_keepalive: self.enable_keepalive,
            normal_timeout_ms: self.normal_timeout_ms,
            insert_timeout_ms: self.insert_timeout_ms,
            keybinds: self.keybinds.try_into()?,
            select_current_song_on_change: self.select_current_song_on_change,
            center_current_song_on_change: self.center_current_song_on_change,
            search: self.search.try_into()?,
            artists: self.artists.into(),
            album_art: self.album_art.into(),
            show_playlists_in_browser: self.show_playlists_in_browser,
            directories_hidden_dirs: Arc::new(self.directories_hidden_dirs),
            browser_song_sort: Arc::new(SortOptions {
                mode: SortMode::Format(
                    self.browser_song_sort
                        .iter()
                        .cloned()
                        .map(SongProperty::from)
                        .collect_vec(),
                ),
                group_by_type: true,
                reverse: false,
                ignore_leading_the: self.ignore_leading_the,
                fold_case: true,
            }),
            directories_sort: Arc::new(match self.directories_sort {
                SortModeFile::Format {
                    group_by_type,
                    reverse,
                } => SortOptions {
                    mode: SortMode::Format(
                        theme
                            .browser_song_format
                            .0
                            .iter()
                            .flat_map(|prop| prop.kind.collect_properties())
                            .collect_vec(),
                    ),
                    group_by_type,
                    reverse,
                    ignore_leading_the: self.ignore_leading_the,
                    fold_case: true,
                },
                SortModeFile::SortFormat {
                    group_by_type,
                    reverse,
                } => SortOptions {
                    mode: SortMode::Format(
                        self.browser_song_sort
                            .into_iter()
                            .map(SongProperty::from)
                            .collect_vec(),
                    ),
                    group_by_type,
                    reverse,
                    ignore_leading_the: self.ignore_leading_the,
                    fold_case: true,
                },
                SortModeFile::ModifiedTime {
                    group_by_type,
                    reverse,
                } => SortOptions {
                    mode: SortMode::ModifiedTime,
                    group_by_type,
                    reverse,
                    ignore_leading_the: self.ignore_leading_the,
                    fold_case: true,
                },
            }),
            theme,
            rewind_to_start_sec: self.rewind_to_start_sec,
            keep_state_on_song_change: self.keep_state_on_song_change,
            reflect_changes_to_playlist: self.reflect_changes_to_playlist,
            duration_format: DurationFormat::parse(&self.duration_format)?,
            quit_closes_modal: self.quit_closes_modal,
            queue_disable_current_item_style_timeout_ms: self
                .queue_disable_current_item_style_timeout_ms
                .map(Duration::from_millis),
        };

        if skip_album_art_check {
            return Ok(config);
        }

        let is_tmux = tmux::is_inside_tmux();
        if is_tmux && !tmux::is_passthrough_enabled()? {
            tmux::enable_passthrough()?;
        }

        config.album_art.method =
            TERMINAL.resolve_image_backend(self.image_method.unwrap_or(album_art_method));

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

impl From<OnOffOneshot> for crate::model::OnOffOneshot {
    fn from(value: OnOffOneshot) -> Self {
        match value {
            OnOffOneshot::On => crate::model::OnOffOneshot::On,
            OnOffOneshot::Off => crate::model::OnOffOneshot::Off,
            OnOffOneshot::Oneshot => crate::model::OnOffOneshot::Oneshot,
        }
    }
}
