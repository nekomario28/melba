//! Melba reimplementation of `rmpc-shared/src/version.rs` (upstream crate
//! excluded from import; see PROVENANCE.md). Used to describe the backend's
//! protocol version to panes that gate on it.
use std::{fmt::Display, str::FromStr};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Eq, PartialEq, Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Version {
    pub major: u8,
    pub minor: u8,
    pub patch: u8,
}

impl Version {
    pub fn new(major: u8, minor: u8, patch: u8) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

impl Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Error, Debug)]
pub enum VersionParseError {
    #[error("Invalid format, {0}")]
    InvalidFormat(String),
    #[error("Failed to parse version number, {0}")]
    Parse(#[from] std::num::ParseIntError),
}

impl FromStr for Version {
    type Err = VersionParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.trim().split('.');
        let major = parts
            .next()
            .ok_or(VersionParseError::InvalidFormat(format!(
                "Cannot parse major version from '{s}'"
            )))?;
        let minor = parts
            .next()
            .ok_or(VersionParseError::InvalidFormat(format!(
                "Cannot parse minor version from '{s}'"
            )))?;
        let patch = parts
            .next()
            .ok_or(VersionParseError::InvalidFormat(format!(
                "Cannot parse patch version from '{s}'"
            )))?;

        Ok(Self {
            major: major.parse()?,
            minor: minor.parse()?,
            patch: patch.parse()?,
        })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.major
            .cmp(&other.major)
            .then(self.minor.cmp(&other.minor))
            .then(self.patch.cmp(&other.patch))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
