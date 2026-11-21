// Derived from rmpc rmpc/src/shared/config_read.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use std::{
    io::Read,
    path::{Path, PathBuf},
};

use crate::shared::paths::{config_paths, theme_paths};
use thiserror::Error;

// Adapted: drains `crate::config::warnings` (removed actions/properties/
// panes) into status-bar warnings after conversion.
// Adapted: `read_cli_config`/`read_cli_config_file` and CliConfig imports
// removed (remote-control verbs are excluded scope); `into_config` calls
// match the two-arg signature (no address/password overrides — melbad
// connection is not user-addressable).
use crate::config::{Config, ConfigFile, cli::Args, theme::UiConfigFile};

#[derive(Error, Debug)]
pub enum ConfigReadError {
    #[error("Deserialization error, {0}")]
    Deserialization(#[from] serde_path_to_error::Error<ron::Error>),
    #[error("Failed to deserialize ron config file, {0}")]
    Ron(#[from] ron::error::SpannedError),
    #[error("Configuration file not found at any of the possible paths")]
    ConfigNotFound,
    #[error("Theme file not found at any of the possible paths")]
    ThemeNotFound,
    #[error("IO error, {0}")]
    Io(#[from] std::io::Error),
    #[error("No configuration paths available")]
    NoConfigPaths,
    #[error("{0:?}")]
    Conversion(#[from] anyhow::Error),
}

pub fn read_config_for_debuginfo(
    cli_arg_config_path: Option<&Path>,
    cli_arg_theme_path: Option<&Path>,
) -> Result<(ConfigFile, Config, PathBuf, Option<PathBuf>), ConfigReadError> {
    let config_paths = config_paths(cli_arg_config_path);
    if config_paths.is_empty() {
        return Err(ConfigReadError::NoConfigPaths);
    }

    let Some(chosen_config_path) = find_first_existing_path(config_paths) else {
        return Err(ConfigReadError::ConfigNotFound);
    };

    let config = read_config_file(&chosen_config_path)?;

    let (chosen_theme_path, theme) = match &config.theme {
        Some(theme_name) => {
            let theme_paths = theme_paths(cli_arg_theme_path, &chosen_config_path, theme_name);
            let chosen_theme_path = find_first_existing_path(theme_paths);

            if let Some(theme_path) = chosen_theme_path {
                let theme = read_theme_file(&theme_path)?;
                (Some(theme_path), theme)
            } else {
                return Err(ConfigReadError::ThemeNotFound);
            }
        }
        // No theme set in the config file, this is OK, use the default theme
        None => (None, UiConfigFile::default()),
    };

    let theme = theme.try_into().map_err(ConfigReadError::Conversion)?;

    let converted = config.clone().into_config(theme, false)?;
    crate::config::warnings::log_all();
    Ok((config, converted, chosen_config_path, chosen_theme_path))
}

pub struct ConfigResult {
    pub config: Config,
    pub config_path: Option<PathBuf>,
    pub theme_path: Option<PathBuf>,
}

pub fn read_config_and_theme(args: &Args) -> Result<ConfigResult, ConfigReadError> {
    if args.clean {
        return Ok(ConfigResult {
            config: Config::default_with_album_art_check()?,
            config_path: None,
            theme_path: None,
        });
    }

    let config_paths = config_paths(args.config.as_deref());
    if config_paths.is_empty() {
        return Err(ConfigReadError::NoConfigPaths);
    }

    let Some(chosen_config_path) = find_first_existing_path(config_paths) else {
        return Err(ConfigReadError::ConfigNotFound);
    };

    let config = read_config_file(&chosen_config_path)?;

    let (theme_path, theme) = match &config.theme {
        Some(theme_name) => {
            let theme_paths = theme_paths(args.theme.as_deref(), &chosen_config_path, theme_name);
            let chosen_theme_path = find_first_existing_path(theme_paths);

            if let Some(theme_path) = chosen_theme_path {
                let theme = read_theme_file(&theme_path)?;
                (Some(theme_path), theme)
            } else {
                return Err(ConfigReadError::ThemeNotFound);
            }
        }
        // No theme set in the config file, this is OK, use the default theme
        None => (None, UiConfigFile::default()),
    };

    let theme = theme.try_into().map_err(ConfigReadError::Conversion)?;

    let config = config
        .into_config(theme, false)
        .map_err(ConfigReadError::Conversion)?;
    crate::config::warnings::log_all();
    Ok(ConfigResult {
        config,
        config_path: Some(chosen_config_path),
        theme_path,
    })
}

pub fn read_config_file(path: &Path) -> Result<ConfigFile, ConfigReadError> {
    let file = std::fs::File::open(path)?;
    let mut read = std::io::BufReader::new(file);
    let mut buf = Vec::new();
    read.read_to_end(&mut buf)?;

    Ok(serde_path_to_error::deserialize(
        &mut ron::de::Deserializer::from_bytes(&buf)?,
    )?)
}

pub fn read_theme_file(path: &Path) -> Result<UiConfigFile, ConfigReadError> {
    let file = std::fs::File::open(path)?;
    let mut read = std::io::BufReader::new(file);
    let mut buf = Vec::new();
    read.read_to_end(&mut buf)?;

    Ok(serde_path_to_error::deserialize(
        &mut ron::de::Deserializer::from_bytes(&buf)?,
    )?)
}

pub fn find_first_existing_path(paths: Vec<PathBuf>) -> Option<PathBuf> {
    paths.into_iter().find(|path| path.exists())
}
