// Derived from rmpc rmpc/src/config/defaults.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: the `[zxcv]` flag block drops Consume/Single (no Apple Music
// equivalent) and RepeatV2 gains a `one_label` (`RepeatMode::One`).
// Adapted: `artist_and_album` header component gains a `Favorite` heart marker (empty when the song is not a known favorite).
#![allow(clippy::unnecessary_wraps)]

use std::collections::HashMap;

use super::theme::{Modifiers, StyleFile, properties::SongPropertyFile};
use crate::config::{
    tabs::{
        BorderTitlePosition, BordersFile, DirectionFile, PaneOrSplitFile, PaneTypeFile,
        SubPaneFile, VolumeTypeFile,
    },
    theme::{
        borders::BorderSymbolsFile,
        properties::{
            Alignment, PropertyFile, PropertyKindFile, PropertyKindFileOrText, ReplacementFile,
            StatusPropertyFile, TransformFile,
        },
        volume_slider::VolumeSliderConfigFile,
    },
};

pub fn bool<const V: bool>() -> bool {
    V
}

pub fn i32<const V: i32>() -> i32 {
    V
}

pub fn default_playing_label() -> String {
    "Playing".to_string()
}

pub fn default_paused_label() -> String {
    "Paused".to_string()
}

pub fn default_stopped_label() -> String {
    "Stopped".to_string()
}

pub fn default_on_label() -> String {
    "On".to_string()
}

pub fn default_off_label() -> String {
    "Off".to_string()
}

pub fn default_oneshot_label() -> String {
    "OS".to_string()
}

pub fn default_repeat_one_label() -> String {
    "One".to_string()
}

pub fn default_song_sort() -> Vec<SongPropertyFile> {
    vec![
        SongPropertyFile::Disc,
        SongPropertyFile::Track,
        SongPropertyFile::Artist,
        SongPropertyFile::Title,
    ]
}

pub fn playlist_symbol() -> String {
    "»".to_owned()
}

pub fn default_thousands_separator() -> String {
    ",".to_string()
}

pub fn default_output_separator() -> String {
    ", ".to_string()
}

pub fn rating_options() -> Vec<i32> {
    vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
}

pub fn components() -> HashMap<String, PaneOrSplitFile> {
    HashMap::from([
        (
            "state".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Horizontal,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "5".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Left,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Text(" [⏮]".to_string()),
                                style: Some(StyleFile {
                                    fg: Some("white".to_string()),
                                    bg: None,
                                    modifiers: Some(Modifiers::Bold),
                                }),
                                default: None,
                            }],
                        }),
                    },
                    SubPaneFile {
                        size: "5".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Left,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                                    StatusPropertyFile::StateV2 {
                                        playing_label: " [⏸]".to_string(),
                                        paused_label: " [▶]".to_string(),
                                        stopped_label: " [▶]".to_string(),
                                        playing_style: Some(StyleFile {
                                            fg: Some("yellow".to_string()),
                                            bg: None,
                                            modifiers: Some(Modifiers::Bold),
                                        }),
                                        paused_style: Some(StyleFile {
                                            fg: Some("yellow".to_string()),
                                            bg: None,
                                            modifiers: Some(Modifiers::Bold),
                                        }),
                                        stopped_style: Some(StyleFile {
                                            fg: Some("dark_gray".to_string()),
                                            bg: None,
                                            modifiers: None,
                                        }),
                                    },
                                )),
                                style: None,
                                default: None,
                            }],
                        }),
                    },
                    SubPaneFile {
                        size: "5".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Left,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Text(" [⏭]".to_string()),
                                style: Some(StyleFile {
                                    fg: Some("white".to_string()),
                                    bg: None,
                                    modifiers: Some(Modifiers::Bold),
                                }),
                                default: None,
                            }],
                        }),
                    },
                    SubPaneFile {
                        size: "100%".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Left,
                            scroll_speed: 0,
                            content: vec![
                                PropertyFile {
                                    kind: PropertyKindFileOrText::Text(" ".to_string()),
                                    style: None,
                                    default: None,
                                },
                                PropertyFile {
                                    kind: PropertyKindFileOrText::Property(
                                        PropertyKindFile::Status(StatusPropertyFile::StateV2 {
                                            playing_label: default_playing_label(),
                                            paused_label: default_paused_label(),
                                            stopped_label: default_stopped_label(),
                                            playing_style: Some(StyleFile {
                                                fg: Some("green".to_string()),
                                                bg: None,
                                                modifiers: Some(Modifiers::Bold),
                                            }),
                                            paused_style: Some(StyleFile {
                                                fg: Some("yellow".to_string()),
                                                bg: None,
                                                modifiers: None,
                                            }),
                                            stopped_style: Some(StyleFile {
                                                fg: Some("dark_gray".to_string()),
                                                bg: None,
                                                modifiers: None,
                                            }),
                                        }),
                                    ),
                                    style: None,
                                    default: None,
                                },
                            ],
                        }),
                    },
                ],
            },
        ),
        (
            "elapsed_and_bitrate".to_string(),
            PaneOrSplitFile::Pane(PaneTypeFile::Property {
                align: Alignment::Left,
                scroll_speed: 0,
                content: vec![
                    PropertyFile {
                        kind: PropertyKindFileOrText::Text(" ".to_string()),
                        style: None,
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                            StatusPropertyFile::Elapsed,
                        )),
                        style: Some(StyleFile {
                            fg: Some("gray".to_string()),
                            bg: None,
                            modifiers: None,
                        }),
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Text(" / ".to_string()),
                        style: Some(StyleFile {
                            fg: Some("dark_gray".to_string()),
                            bg: None,
                            modifiers: None,
                        }),
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                            StatusPropertyFile::Duration,
                        )),
                        style: Some(StyleFile {
                            fg: Some("gray".to_string()),
                            bg: None,
                            modifiers: None,
                        }),
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Group(vec![
                            PropertyFile {
                                kind: PropertyKindFileOrText::Text(" (".to_string()),
                                style: None,
                                default: None,
                            },
                            PropertyFile {
                                kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                                    StatusPropertyFile::Bitrate,
                                )),
                                style: None,
                                default: None,
                            },
                            PropertyFile {
                                kind: PropertyKindFileOrText::Text(" kbps)".to_string()),
                                style: None,
                                default: None,
                            },
                        ]),
                        style: None,
                        default: None,
                    },
                ],
            }),
        ),
        (
            "title".to_string(),
            PaneOrSplitFile::Pane(PaneTypeFile::Property {
                align: Alignment::Center,
                scroll_speed: 1,
                content: vec![PropertyFile {
                    kind: PropertyKindFileOrText::Property(PropertyKindFile::Song(
                        SongPropertyFile::Title,
                    )),
                    style: Some(StyleFile {
                        fg: None,
                        bg: None,
                        modifiers: Some(Modifiers::Bold),
                    }),
                    default: Some(Box::new(PropertyFile {
                        kind: PropertyKindFileOrText::Text("No Song".to_string()),
                        style: Some(StyleFile {
                            fg: None,
                            bg: None,
                            modifiers: Some(Modifiers::Bold),
                        }),
                        default: None,
                    })),
                }],
            }),
        ),
        (
            "artist_and_album".to_string(),
            PaneOrSplitFile::Pane(PaneTypeFile::Property {
                align: Alignment::Center,
                scroll_speed: 1,
                content: vec![
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(PropertyKindFile::Song(
                            SongPropertyFile::Favorite {
                                symbol: Some("\u{2665} ".to_string()),
                            },
                        )),
                        style: Some(StyleFile {
                            fg: Some("red".to_string()),
                            bg: None,
                            modifiers: Some(Modifiers::Bold),
                        }),
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(PropertyKindFile::Song(
                            SongPropertyFile::Artist,
                        )),
                        style: Some(StyleFile {
                            fg: Some("cyan".to_string()),
                            bg: None,
                            modifiers: Some(Modifiers::Bold),
                        }),
                        default: Some(Box::new(PropertyFile {
                            kind: PropertyKindFileOrText::Text(String::new()),
                            style: Some(StyleFile {
                                fg: Some("cyan".to_string()),
                                bg: None,
                                modifiers: Some(Modifiers::Bold),
                            }),
                            default: None,
                        })),
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Text(" · ".to_string()),
                        style: Some(StyleFile {
                            fg: Some("dark_gray".to_string()),
                            bg: None,
                            modifiers: None,
                        }),
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(PropertyKindFile::Song(
                            SongPropertyFile::Album,
                        )),
                        style: Some(StyleFile {
                            fg: Some("gray".to_string()),
                            bg: None,
                            modifiers: None,
                        }),
                        default: Some(Box::new(PropertyFile {
                            kind: PropertyKindFileOrText::Text(String::new()),
                            style: Some(StyleFile {
                                fg: Some("gray".to_string()),
                                bg: None,
                                modifiers: None,
                            }),
                            default: None,
                        })),
                    },
                ],
            }),
        ),
        (
            "volume".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Horizontal,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Left,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Text(String::new()),
                                style: None,
                                default: None,
                            }],
                        }),
                    },
                    SubPaneFile {
                        size: "100%".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Volume {
                            kind: VolumeTypeFile::Slider(VolumeSliderConfigFile {
                                symbols: crate::config::theme::volume_slider::Symbols {
                                    start: None,
                                    filled: "━".to_string(),
                                    thumb: "╸".to_string(),
                                    track: "━".to_string(),
                                    end: None,
                                },
                                track_style: Some(StyleFile {
                                    fg: Some("dark_gray".to_string()),
                                    bg: None,
                                    modifiers: None,
                                }),
                                filled_style: Some(StyleFile {
                                    fg: Some("cyan".to_string()),
                                    bg: None,
                                    modifiers: None,
                                }),
                                thumb_style: Some(StyleFile {
                                    fg: Some("cyan".to_string()),
                                    bg: None,
                                    modifiers: Some(Modifiers::Bold),
                                }),
                            }),
                        }),
                    },
                    SubPaneFile {
                        size: "4".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Right,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                                    StatusPropertyFile::Volume,
                                )),
                                style: Some(StyleFile {
                                    fg: Some("gray".to_string()),
                                    bg: None,
                                    modifiers: None,
                                }),
                                default: None,
                            }],
                        }),
                    },
                    SubPaneFile {
                        size: "2".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Left,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Text("%".to_string()),
                                style: Some(StyleFile {
                                    fg: Some("gray".to_string()),
                                    bg: None,
                                    modifiers: None,
                                }),
                                default: None,
                            }],
                        }),
                    },
                ],
            },
        ),
        (
            "input_mode".to_string(),
            PaneOrSplitFile::Pane(PaneTypeFile::Property {
                align: Alignment::Center,
                scroll_speed: 0,
                content: vec![PropertyFile {
                    kind: PropertyKindFileOrText::Transform(TransformFile::Replace {
                        content: Box::new(PropertyFile {
                            kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                                StatusPropertyFile::InputMode(),
                            )),
                            style: None,
                            default: None,
                        }),
                        replacements: vec![
                            ReplacementFile {
                                r#match: "Normal".to_string(),
                                replace: PropertyFile {
                                    kind: PropertyKindFileOrText::Text(" NORMAL ".to_string()),
                                    style: Some(StyleFile {
                                        fg: Some("black".to_string()),
                                        bg: Some("blue".to_string()),
                                        modifiers: None,
                                    }),
                                    default: None,
                                },
                            },
                            ReplacementFile {
                                r#match: "Insert".to_string(),
                                replace: PropertyFile {
                                    kind: PropertyKindFileOrText::Text(" INSERT ".to_string()),
                                    style: Some(StyleFile {
                                        fg: Some("black".to_string()),
                                        bg: Some("green".to_string()),
                                        modifiers: None,
                                    }),
                                    default: None,
                                },
                            },
                        ],
                    }),
                    style: None,
                    default: None,
                }],
            }),
        ),
        (
            "states".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Horizontal,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Empty()),
                    },
                    SubPaneFile {
                        size: "100%".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Left,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                                    StatusPropertyFile::InputBuffer(),
                                )),
                                style: Some(StyleFile {
                                    fg: Some("cyan".to_string()),
                                    bg: None,
                                    modifiers: None,
                                }),
                                default: None,
                            }],
                        }),
                    },
                    SubPaneFile {
                        size: "8".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Right,
                            scroll_speed: 0,
                            content: vec![PropertyFile {
                                kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                                    StatusPropertyFile::RepeatV2 {
                                        on_label: "[↻ All]".to_string(),
                                        off_label: "[↻ Off]".to_string(),
                                        one_label: "[↻ One]".to_string(),
                                        on_style: Some(StyleFile {
                                            fg: Some("black".to_string()),
                                            bg: Some("cyan".to_string()),
                                            modifiers: Some(Modifiers::Bold),
                                        }),
                                        one_style: Some(StyleFile {
                                            fg: Some("black".to_string()),
                                            bg: Some("cyan".to_string()),
                                            modifiers: Some(Modifiers::Bold),
                                        }),
                                        off_style: Some(StyleFile {
                                            fg: Some("dark_gray".to_string()),
                                            bg: None,
                                            modifiers: None,
                                        }),
                                    },
                                )),
                                style: None,
                                default: None,
                            }],
                        }),
                    },
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Empty()),
                    },
                    SubPaneFile {
                        size: "10".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                            align: Alignment::Right,
                            scroll_speed: 0,
                            content: vec![
                                PropertyFile {
                                    kind: PropertyKindFileOrText::Property(
                                        PropertyKindFile::Status(StatusPropertyFile::RandomV2 {
                                            on_label: "[⇄ Shuf]".to_string(),
                                            off_label: "[⇄ Shuf]".to_string(),
                                            on_style: Some(StyleFile {
                                                fg: Some("black".to_string()),
                                                bg: Some("cyan".to_string()),
                                                modifiers: Some(Modifiers::Bold),
                                            }),
                                            off_style: Some(StyleFile {
                                                fg: Some("dark_gray".to_string()),
                                                bg: None,
                                                modifiers: None,
                                            }),
                                        }),
                                    ),
                                    style: None,
                                    default: None,
                                },
                                PropertyFile {
                                    kind: PropertyKindFileOrText::Text(" ".to_string()),
                                    style: None,
                                    default: None,
                                },
                            ],
                        }),
                    },
                ],
            },
        ),
        (
            "header_left".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Vertical,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Component("state".to_string()),
                    },
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Component("elapsed_and_bitrate".to_string()),
                    },
                ],
            },
        ),
        (
            "header_center".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Vertical,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Component("title".to_string()),
                    },
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Component("artist_and_album".to_string()),
                    },
                ],
            },
        ),
        (
            "header_right".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Vertical,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Component("volume".to_string()),
                    },
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Component("states".to_string()),
                    },
                ],
            },
        ),
        (
            "key_hints".to_string(),
            PaneOrSplitFile::Pane(PaneTypeFile::Property {
                align: Alignment::Left,
                scroll_speed: 0,
                content: vec![PropertyFile {
                    kind: PropertyKindFileOrText::Property(PropertyKindFile::Status(
                        StatusPropertyFile::KeyHints(),
                    )),
                    style: Some(StyleFile {
                        fg: Some("dark_gray".to_string()),
                        bg: None,
                        modifiers: None,
                    }),
                    default: None,
                }],
            }),
        ),
        (
            "now_playing".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Vertical,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Split {
                            direction: DirectionFile::Horizontal,
                            borders: BordersFile::NONE,
                            panes: vec![
                                SubPaneFile {
                                    size: "100%".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Left,
                                        scroll_speed: 0,
                                        content: vec![
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Text(" ".to_string()),
                                                style: None,
                                                default: None,
                                            },
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Property(
                                                    PropertyKindFile::Song(
                                                        SongPropertyFile::Favorite {
                                                            symbol: Some("\u{2665} ".to_string()),
                                                        },
                                                    ),
                                                ),
                                                style: Some(StyleFile {
                                                    fg: Some("red".to_string()),
                                                    bg: None,
                                                    modifiers: Some(Modifiers::Bold),
                                                }),
                                                default: None,
                                            },
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Property(
                                                    PropertyKindFile::Song(SongPropertyFile::Title),
                                                ),
                                                style: Some(StyleFile {
                                                    fg: None,
                                                    bg: None,
                                                    modifiers: Some(Modifiers::Bold),
                                                }),
                                                default: Some(Box::new(PropertyFile {
                                                    kind: PropertyKindFileOrText::Text(
                                                        "No Song".to_string(),
                                                    ),
                                                    style: Some(StyleFile {
                                                        fg: Some("dark_gray".to_string()),
                                                        bg: None,
                                                        modifiers: None,
                                                    }),
                                                    default: None,
                                                })),
                                            },
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Group(vec![
                                                    PropertyFile {
                                                        kind: PropertyKindFileOrText::Text(
                                                            " — ".to_string(),
                                                        ),
                                                        style: Some(StyleFile {
                                                            fg: Some("dark_gray".to_string()),
                                                            bg: None,
                                                            modifiers: None,
                                                        }),
                                                        default: None,
                                                    },
                                                    PropertyFile {
                                                        kind: PropertyKindFileOrText::Property(
                                                            PropertyKindFile::Song(
                                                                SongPropertyFile::Artist,
                                                            ),
                                                        ),
                                                        style: Some(StyleFile {
                                                            fg: Some("cyan".to_string()),
                                                            bg: None,
                                                            modifiers: None,
                                                        }),
                                                        default: None,
                                                    },
                                                ]),
                                                style: None,
                                                default: None,
                                            },
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Group(vec![
                                                    PropertyFile {
                                                        kind: PropertyKindFileOrText::Text(
                                                            " · ".to_string(),
                                                        ),
                                                        style: Some(StyleFile {
                                                            fg: Some("dark_gray".to_string()),
                                                            bg: None,
                                                            modifiers: None,
                                                        }),
                                                        default: None,
                                                    },
                                                    PropertyFile {
                                                        kind: PropertyKindFileOrText::Property(
                                                            PropertyKindFile::Song(
                                                                SongPropertyFile::Album,
                                                            ),
                                                        ),
                                                        style: Some(StyleFile {
                                                            fg: Some("gray".to_string()),
                                                            bg: None,
                                                            modifiers: None,
                                                        }),
                                                        default: None,
                                                    },
                                                ]),
                                                style: None,
                                                default: None,
                                            },
                                        ],
                                    }),
                                },
                                SubPaneFile {
                                    size: "4".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Center,
                                        scroll_speed: 0,
                                        content: vec![PropertyFile {
                                            kind: PropertyKindFileOrText::Text("[⏮]".to_string()),
                                            style: Some(StyleFile {
                                                fg: None,
                                                bg: None,
                                                modifiers: Some(Modifiers::Bold),
                                            }),
                                            default: None,
                                        }],
                                    }),
                                },
                                SubPaneFile {
                                    size: "4".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Center,
                                        scroll_speed: 0,
                                        content: vec![PropertyFile {
                                            kind: PropertyKindFileOrText::Property(
                                                PropertyKindFile::Status(
                                                    StatusPropertyFile::StateV2 {
                                                        playing_label: "[⏸]".to_string(),
                                                        paused_label: "[▶]".to_string(),
                                                        stopped_label: "[▶]".to_string(),
                                                        playing_style: Some(StyleFile {
                                                            fg: Some("cyan".to_string()),
                                                            bg: None,
                                                            modifiers: Some(Modifiers::Bold),
                                                        }),
                                                        paused_style: Some(StyleFile {
                                                            fg: Some("yellow".to_string()),
                                                            bg: None,
                                                            modifiers: Some(Modifiers::Bold),
                                                        }),
                                                        stopped_style: Some(StyleFile {
                                                            fg: Some("dark_gray".to_string()),
                                                            bg: None,
                                                            modifiers: None,
                                                        }),
                                                    },
                                                ),
                                            ),
                                            style: None,
                                            default: None,
                                        }],
                                    }),
                                },
                                SubPaneFile {
                                    size: "4".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Center,
                                        scroll_speed: 0,
                                        content: vec![PropertyFile {
                                            kind: PropertyKindFileOrText::Text("[⏭]".to_string()),
                                            style: Some(StyleFile {
                                                fg: None,
                                                bg: None,
                                                modifiers: Some(Modifiers::Bold),
                                            }),
                                            default: None,
                                        }],
                                    }),
                                },
                                SubPaneFile {
                                    size: "1".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Empty()),
                                },
                                SubPaneFile {
                                    size: "7".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Center,
                                        scroll_speed: 0,
                                        content: vec![PropertyFile {
                                            kind: PropertyKindFileOrText::Property(
                                                PropertyKindFile::Status(
                                                    StatusPropertyFile::RepeatV2 {
                                                        on_label: "[↻ All]".to_string(),
                                                        off_label: "[↻ Off]".to_string(),
                                                        one_label: "[↻ One]".to_string(),
                                                        on_style: Some(StyleFile {
                                                            fg: Some("black".to_string()),
                                                            bg: Some("cyan".to_string()),
                                                            modifiers: Some(Modifiers::Bold),
                                                        }),
                                                        one_style: Some(StyleFile {
                                                            fg: Some("black".to_string()),
                                                            bg: Some("cyan".to_string()),
                                                            modifiers: Some(Modifiers::Bold),
                                                        }),
                                                        off_style: Some(StyleFile {
                                                            fg: Some("dark_gray".to_string()),
                                                            bg: None,
                                                            modifiers: None,
                                                        }),
                                                    },
                                                ),
                                            ),
                                            style: None,
                                            default: None,
                                        }],
                                    }),
                                },
                                SubPaneFile {
                                    size: "1".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Empty()),
                                },
                                SubPaneFile {
                                    size: "8".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Center,
                                        scroll_speed: 0,
                                        content: vec![PropertyFile {
                                            kind: PropertyKindFileOrText::Property(
                                                PropertyKindFile::Status(
                                                    StatusPropertyFile::RandomV2 {
                                                        on_label: "[⇄ Shuf]".to_string(),
                                                        off_label: "[⇄ Shuf]".to_string(),
                                                        on_style: Some(StyleFile {
                                                            fg: Some("black".to_string()),
                                                            bg: Some("cyan".to_string()),
                                                            modifiers: Some(Modifiers::Bold),
                                                        }),
                                                        off_style: Some(StyleFile {
                                                            fg: Some("dark_gray".to_string()),
                                                            bg: None,
                                                            modifiers: None,
                                                        }),
                                                    },
                                                ),
                                            ),
                                            style: None,
                                            default: None,
                                        }],
                                    }),
                                },
                                SubPaneFile {
                                    size: "1".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Empty()),
                                },
                                SubPaneFile {
                                    size: "14".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Component("volume".to_string()),
                                },
                            ],
                        },
                    },
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Split {
                            direction: DirectionFile::Horizontal,
                            borders: BordersFile::NONE,
                            panes: vec![
                                SubPaneFile {
                                    size: "7".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Right,
                                        scroll_speed: 0,
                                        content: vec![
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Property(
                                                    PropertyKindFile::Status(
                                                        StatusPropertyFile::Elapsed,
                                                    ),
                                                ),
                                                style: Some(StyleFile {
                                                    fg: Some("gray".to_string()),
                                                    bg: None,
                                                    modifiers: None,
                                                }),
                                                default: None,
                                            },
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Text(" ".to_string()),
                                                style: None,
                                                default: None,
                                            },
                                        ],
                                    }),
                                },
                                SubPaneFile {
                                    size: "100%".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Component("progress_bar".to_string()),
                                },
                                SubPaneFile {
                                    size: "7".to_string(),
                                    background_color: None,
                                    borders: BordersFile::NONE,
                                    border_style: None,
                                    border_active_style: None,
                                    border_title: Vec::new(),
                                    border_title_position: BorderTitlePosition::Top,
                                    border_title_alignment: Alignment::Left,
                                    border_symbols: BorderSymbolsFile::default(),
                                    pane: PaneOrSplitFile::Pane(PaneTypeFile::Property {
                                        align: Alignment::Left,
                                        scroll_speed: 0,
                                        content: vec![
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Text(" ".to_string()),
                                                style: None,
                                                default: None,
                                            },
                                            PropertyFile {
                                                kind: PropertyKindFileOrText::Property(
                                                    PropertyKindFile::Status(
                                                        StatusPropertyFile::Duration,
                                                    ),
                                                ),
                                                style: Some(StyleFile {
                                                    fg: Some("gray".to_string()),
                                                    bg: None,
                                                    modifiers: None,
                                                }),
                                                default: None,
                                            },
                                        ],
                                    }),
                                },
                            ],
                        },
                    },
                ],
            },
        ),
        (
            "progress_bar".to_string(),
            PaneOrSplitFile::Split {
                direction: DirectionFile::Horizontal,
                borders: BordersFile::NONE,
                panes: vec![
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Empty()),
                    },
                    SubPaneFile {
                        size: "100%".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::ProgressBar),
                    },
                    SubPaneFile {
                        size: "1".to_string(),
                        background_color: None,
                        borders: BordersFile::NONE,
                        border_style: None,
                        border_active_style: None,
                        border_title: Vec::new(),
                        border_title_position: BorderTitlePosition::Top,
                        border_title_alignment: Alignment::Left,
                        border_symbols: BorderSymbolsFile::default(),
                        pane: PaneOrSplitFile::Pane(PaneTypeFile::Empty()),
                    },
                ],
            },
        ),
    ])
}
