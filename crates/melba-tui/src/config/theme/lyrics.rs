// Derived from rmpc rmpc/src/config/theme/lyrics.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use serde::{Deserialize, Serialize};

use crate::config::theme::properties::Alignment;

#[derive(Debug, Default, Clone)]
pub struct LyricsConfig {
    pub timestamp: bool,
    pub alignment: Alignment,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LyricsConfigFile {
    pub(super) timestamp: bool,
    pub(super) alignment: Alignment,
}

impl Default for LyricsConfigFile {
    fn default() -> Self {
        Self {
            timestamp: false,
            alignment: Alignment::Center,
        }
    }
}

impl From<LyricsConfigFile> for LyricsConfig {
    fn from(value: LyricsConfigFile) -> Self {
        LyricsConfig {
            timestamp: value.timestamp,
            alignment: value.alignment,
        }
    }
}
