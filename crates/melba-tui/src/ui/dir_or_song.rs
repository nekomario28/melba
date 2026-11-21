// Derived from rmpc rmpc/src/ui/dir_or_song.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `rmpc_mpd::commands::{Song, lsinfo::*}` -> `crate::model`.
// Adapted: `SongProperty::Favorite` is a stable no-op ordering key (state lives in `ctx.favorites`, not the song).
use std::{cmp::Ordering, collections::HashMap, str::FromStr};

use crate::model::Song;

use crate::{
    config::theme::properties::SongProperty, shared::cmp::StringCompare, ui::song_ext::SongExt as _,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DirOrSong {
    Dir {
        name: String,
        display_name: Option<String>,
        full_path: String,
        last_modified: chrono::DateTime<chrono::Utc>,
        playlist: bool,
        metadata: HashMap<String, String>,
    },
    Song(Song),
}

impl DirOrSong {
    pub fn name_display_name_with_metadata(
        name: String,
        display_name: String,
        metadata: HashMap<String, String>,
    ) -> Self {
        DirOrSong::Dir {
            name,
            display_name: Some(display_name),
            full_path: String::new(),
            last_modified: chrono::Utc::now(),
            playlist: false,
            metadata,
        }
    }
}

pub struct CmpByProp {
    pub ordering: Ordering,
    pub first_empty: bool,
    pub second_empty: bool,
}

impl CmpByProp {
    fn opt_str<T: AsRef<str>>(
        a: Option<T>,
        b: Option<T>,
        fold_case: bool,
        a_ignore_leading_the: bool,
        b_ignore_leading_the: bool,
    ) -> Self {
        match (a, b) {
            (Some(a), Some(b)) => {
                let a = a.as_ref();
                let b = b.as_ref();
                Self {
                    ordering: StringCompare::builder()
                        .fold_case(fold_case)
                        .ignore_leading_the_in_a(a_ignore_leading_the)
                        .ignore_leading_the_in_b(b_ignore_leading_the)
                        .build()
                        .compare(a, b),
                    first_empty: a.is_empty(),
                    second_empty: b.is_empty(),
                }
            }
            (_, Some(b)) => Self {
                ordering: Ordering::Greater,
                first_empty: true,
                second_empty: b.as_ref().is_empty(),
            },
            (Some(a), _) => Self {
                ordering: Ordering::Less,
                first_empty: a.as_ref().is_empty(),
                second_empty: true,
            },
            (None, None) => Self {
                ordering: Ordering::Equal,
                first_empty: true,
                second_empty: true,
            },
        }
    }

    fn opt_str_parse<T: AsRef<str>, N: FromStr + Ord>(
        a: Option<T>,
        b: Option<T>,
        fold_case: bool,
        a_ignore_leading_the: bool,
        b_ignore_leading_the: bool,
    ) -> Self {
        match (a, b) {
            (Some(a), Some(b)) => match (a.as_ref().parse::<N>(), b.as_ref().parse::<N>()) {
                (Ok(a), Ok(b)) => Self {
                    ordering: a.cmp(&b),
                    first_empty: false,
                    second_empty: false,
                },
                (Ok(_), Err(_)) => Self {
                    ordering: Ordering::Less,
                    first_empty: false,
                    second_empty: false,
                },
                (Err(_), Ok(_)) => Self {
                    ordering: Ordering::Greater,
                    first_empty: false,
                    second_empty: false,
                },
                _ => Self::opt_str(
                    Some(a),
                    Some(b),
                    fold_case,
                    a_ignore_leading_the,
                    b_ignore_leading_the,
                ),
            },
            (_, Some(b)) => Self {
                ordering: Ordering::Greater,
                first_empty: true,
                second_empty: b.as_ref().is_empty(),
            },
            (Some(a), _) => Self {
                ordering: Ordering::Less,
                first_empty: a.as_ref().is_empty(),
                second_empty: true,
            },
            (None, None) => Self {
                ordering: Ordering::Equal,
                first_empty: true,
                second_empty: true,
            },
        }
    }

    fn cmp<T: Ord>(a: Option<T>, b: Option<T>) -> Self {
        match (a, b) {
            (Some(a), Some(b)) => Self {
                ordering: a.cmp(&b),
                first_empty: false,
                second_empty: false,
            },
            (_, Some(_)) => Self {
                ordering: Ordering::Greater,
                first_empty: true,
                second_empty: false,
            },
            (Some(_), _) => Self {
                ordering: Ordering::Less,
                first_empty: false,
                second_empty: true,
            },
            (None, None) => Self {
                ordering: Ordering::Equal,
                first_empty: true,
                second_empty: true,
            },
        }
    }

    pub fn song_cmp(
        a: &Song,
        b: &Song,
        property: &SongProperty,
        fold_case: bool,
        ignore_the: bool,
        ignore_the_other: bool,
    ) -> CmpByProp {
        match property {
            SongProperty::Filename => CmpByProp::opt_str(
                a.file_name(),
                b.file_name(),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::FileExtension => CmpByProp::opt_str(
                a.file_ext(),
                b.file_ext(),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::File => CmpByProp::opt_str(
                Some(&a.file),
                Some(&b.file),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::Title => CmpByProp::opt_str(
                a.metadata.get("title").map(|v| v.join("")),
                b.metadata.get("title").map(|v| v.join("")),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::Artist => CmpByProp::opt_str(
                a.metadata.get("artist").map(|v| v.join("")),
                b.metadata.get("artist").map(|v| v.join("")),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::Album => CmpByProp::opt_str(
                a.metadata.get("album").map(|v| v.join("")),
                b.metadata.get("album").map(|v| v.join("")),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::AlbumArtist => CmpByProp::opt_str(
                a.metadata.get("albumartist").map(|v| v.join("")),
                b.metadata.get("albumartist").map(|v| v.join("")),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::Other(prop) => CmpByProp::opt_str(
                a.metadata.get(prop).map(|v| v.join("")),
                b.metadata.get(prop).map(|v| v.join("")),
                fold_case,
                ignore_the,
                ignore_the_other,
            ),
            SongProperty::Track => {
                let self_track = a.metadata.get("track").map(|v| v.join(""));
                let other_track = b.metadata.get("track").map(|v| v.join(""));
                CmpByProp::opt_str_parse::<_, i32>(
                    self_track,
                    other_track,
                    fold_case,
                    ignore_the,
                    ignore_the_other,
                )
            }
            SongProperty::Position => {
                // last() is fine because position should never have multiple
                // values
                let self_pos = a.metadata.get("pos").map(|v| v.last());
                let other_pos = b.metadata.get("pos").map(|v| v.last());
                CmpByProp::opt_str_parse::<_, usize>(
                    self_pos,
                    other_pos,
                    fold_case,
                    ignore_the,
                    ignore_the_other,
                )
            }
            SongProperty::Disc => {
                let self_disc = a.metadata.get("disc").map(|v| v.join(""));
                let other_disc = b.metadata.get("disc").map(|v| v.join(""));
                CmpByProp::opt_str_parse::<_, i32>(
                    self_disc,
                    other_disc,
                    fold_case,
                    ignore_the,
                    ignore_the_other,
                )
            }
            SongProperty::Duration => CmpByProp::cmp(a.duration, b.duration),
            SongProperty::SampleRate() => CmpByProp::cmp(a.samplerate(), b.samplerate()),
            SongProperty::Bits() => CmpByProp::cmp(a.bits(), b.bits()),
            SongProperty::Channels() => CmpByProp::cmp(a.channels(), b.channels()),
            SongProperty::Added() => CmpByProp::cmp(a.added, b.added),
            // Favorite state needs `ctx.favorites`; sorting by it is not
            // meaningful here, keep a stable order (all equal).
            SongProperty::Favorite(_) => CmpByProp::cmp(Option::<u8>::None, None),
            SongProperty::LastModified() => {
                CmpByProp::cmp(Some(a.last_modified), Some(b.last_modified))
            }
        }
    }
}

#[cfg(test)]
impl DirOrSong {
    /// Test-only constructor for the `dirstack::walk` tests.
    pub fn name_only(name: String) -> Self {
        DirOrSong::Dir {
            name,
            display_name: None,
            full_path: String::new(),
            last_modified: chrono::Utc::now(),
            playlist: false,
            metadata: HashMap::new(),
        }
    }
}
