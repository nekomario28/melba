// Derived from rmpc rmpc/src/config/sort_mode.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use serde::{Deserialize, Serialize};

use super::defaults;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Copy)]
pub enum SortModeFile {
    Format {
        #[serde(default = "defaults::bool::<true>")]
        group_by_type: bool,
        #[serde(default = "defaults::bool::<false>")]
        reverse: bool,
    },
    SortFormat {
        #[serde(default = "defaults::bool::<true>")]
        group_by_type: bool,
        #[serde(default = "defaults::bool::<false>")]
        reverse: bool,
    },
    ModifiedTime {
        #[serde(default = "defaults::bool::<true>")]
        group_by_type: bool,
        #[serde(default = "defaults::bool::<false>")]
        reverse: bool,
    },
}

impl Default for SortModeFile {
    fn default() -> Self {
        Self::SortFormat {
            group_by_type: true,
            reverse: false,
        }
    }
}
