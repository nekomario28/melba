// Derived from rmpc rmpc/src/config/theme/properties.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: status properties with no Apple Music equivalent (Single, Consume,
// Adapted: `SongProperty::Favorite`/`SongPropertyFile::Favorite` added; renders the configured heart symbol only when `ctx.favorites` knows the uri is favorite.
// Partition, Crossfade, ActiveOutputs/ActiveOutput) convert to `None` with a
// config warning and render as empty text; `Repeat` renders `RepeatMode`
// (off/all/one labels); `RepeatV2` gains `one_label`/`one_style`.
use std::collections::BTreeMap;

use crate::model::Tag;
use anyhow::{Result, bail};
use bon::Builder;
use itertools::Itertools;
use ratatui::style::Style;
use serde::{Deserialize, Serialize};
use serde_with::skip_serializing_none;
use strum::Display;

use super::style::ToConfigOr;
use crate::config::{defaults, theme::StyleFile};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SongPropertyFile {
    Filename,
    File,
    FileExtension,
    Title,
    Artist,
    Album,
    AlbumArtist,
    Duration,
    Track,
    Disc,
    Position,
    SampleRate(),
    Bits(),
    Channels(),
    Added(),
    LastModified(),
    Other(String),
    /// Favorite (heart) marker; renders `symbol` (default "♥") when the song
    /// is favorited, otherwise an empty string.
    Favorite {
        #[serde(default)]
        symbol: Option<String>,
    },
}

#[derive(Debug, Clone, strum::Display, Hash, Eq, PartialEq)]
pub enum SongProperty {
    Filename,
    File,
    FileExtension,
    Title,
    Artist,
    Album,
    AlbumArtist,
    Duration,
    Track,
    Disc,
    Position,
    SampleRate(),
    Bits(),
    Channels(),
    Added(),
    LastModified(),
    #[strum(to_string = "Other(\"{0}\")")]
    Other(String),
    /// Favorite marker rendered from `ctx.favorites`; carries the resolved
    /// symbol so the property stays `Hash`/`Eq` like the other variants.
    #[strum(to_string = "Favorite")]
    Favorite(String),
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub enum StatusPropertyFile {
    Volume,
    /// Stream quality label (`ALAC · LOSSLESS · 24-bit · 96 kHz`,
    /// `AAC · 44.1 kHz`), empty when the backend reports no label.
    Quality,
    Repeat,
    Random,
    Single,
    Consume,
    State,
    Partition,
    RepeatV2 {
        #[serde(default = "defaults::default_on_label")]
        on_label: String,
        #[serde(default = "defaults::default_off_label")]
        off_label: String,
        #[serde(default = "defaults::default_repeat_one_label")]
        one_label: String,
        #[serde(default)]
        on_style: Option<StyleFile>,
        #[serde(default)]
        off_style: Option<StyleFile>,
        #[serde(default)]
        one_style: Option<StyleFile>,
    },
    RandomV2 {
        #[serde(default = "defaults::default_on_label")]
        on_label: String,
        #[serde(default = "defaults::default_off_label")]
        off_label: String,
        #[serde(default)]
        on_style: Option<StyleFile>,
        #[serde(default)]
        off_style: Option<StyleFile>,
    },
    SingleV2 {
        #[serde(default = "defaults::default_on_label")]
        on_label: String,
        #[serde(default = "defaults::default_off_label")]
        off_label: String,
        #[serde(default = "defaults::default_oneshot_label")]
        oneshot_label: String,
        #[serde(default)]
        on_style: Option<StyleFile>,
        #[serde(default)]
        off_style: Option<StyleFile>,
        #[serde(default)]
        oneshot_style: Option<StyleFile>,
    },
    ConsumeV2 {
        #[serde(default = "defaults::default_on_label")]
        on_label: String,
        #[serde(default = "defaults::default_off_label")]
        off_label: String,
        #[serde(default = "defaults::default_oneshot_label")]
        oneshot_label: String,
        #[serde(default)]
        on_style: Option<StyleFile>,
        #[serde(default)]
        off_style: Option<StyleFile>,
        #[serde(default)]
        oneshot_style: Option<StyleFile>,
    },
    StateV2 {
        #[serde(default = "defaults::default_playing_label")]
        playing_label: String,
        #[serde(default = "defaults::default_paused_label")]
        paused_label: String,
        #[serde(default = "defaults::default_stopped_label")]
        stopped_label: String,
        #[serde(default)]
        playing_style: Option<StyleFile>,
        #[serde(default)]
        paused_style: Option<StyleFile>,
        #[serde(default)]
        stopped_style: Option<StyleFile>,
    },
    Elapsed,
    Duration,
    Crossfade,
    Bitrate,
    QueueLength {
        #[serde(default = "defaults::default_thousands_separator")]
        thousands_separator: String,
    },
    QueueTimeTotal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        separator: Option<String>,
    },
    QueueTimeRemaining {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        separator: Option<String>,
    },
    ActiveTab,
    InputBuffer(),
    InputMode(),
    KeyHints(),
    SampleRate(),
    Bits(),
    Channels(),
    ActiveOutputs {
        #[serde(default = "defaults::default_output_separator")]
        separator: String,
    },
    ActiveOutput {
        name: String,
        #[serde(default)]
        on_label: Option<String>,
        #[serde(default)]
        off_label: Option<String>,
        #[serde(default)]
        on_style: Option<StyleFile>,
        #[serde(default)]
        off_style: Option<StyleFile>,
    },
}

#[derive(Debug, Clone, Display, Hash, Eq, PartialEq)]
pub enum StatusProperty {
    Volume,
    Quality,
    Repeat {
        on_label: String,
        off_label: String,
        /// Label for `RepeatMode::One` (Apple Music repeat-one).
        one_label: String,
        on_style: Option<Style>,
        off_style: Option<Style>,
        one_style: Option<Style>,
    },
    Random {
        on_label: String,
        off_label: String,
        on_style: Option<Style>,
        off_style: Option<Style>,
    },
    State {
        playing_label: String,
        paused_label: String,
        stopped_label: String,
        playing_style: Option<Style>,
        paused_style: Option<Style>,
        stopped_style: Option<Style>,
    },
    Elapsed,
    Duration,
    Bitrate,
    QueueLength {
        thousands_separator: String,
    },
    QueueTimeTotal {
        separator: Option<String>,
    },
    QueueTimeRemaining {
        separator: Option<String>,
    },
    ActiveTab,
    InputBuffer(),
    InputMode(),
    KeyHints(),
    SampleRate(),
    Bits(),
    Channels(),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum PropertyKindFile {
    Song(SongPropertyFile),
    Status(StatusPropertyFile),
    Widget(WidgetPropertyFile),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum PropertyKindFileOrText<T: Clone> {
    Text(String),
    Sticker(String),
    Property(T),
    Group(Vec<PropertyFile<T>>),
    Transform(TransformFile<T>),
}

#[skip_serializing_none]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PropertyFile<T: Clone> {
    pub kind: PropertyKindFileOrText<T>,
    pub style: Option<StyleFile>,
    pub default: Option<Box<PropertyFile<T>>>,
}

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub enum PropertyKindOrText<T> {
    Text(String),
    Sticker(String),
    Property(T),
    Group(Vec<Property<T>>),
    Transform(Transform<T>),
}

impl<T: Clone> PropertyFile<T> {
    pub fn text(value: impl Into<String>) -> Self {
        Self {
            kind: PropertyKindFileOrText::Text(value.into()),
            style: None,
            default: None,
        }
    }

    pub fn property(value: T) -> Self {
        Self {
            kind: PropertyKindFileOrText::Property(value),
            style: None,
            default: None,
        }
    }
}

impl<T: Clone> PropertyKindOrText<T> {
    pub fn collect_properties(&self) -> Vec<T> {
        let mut buf = Vec::new();
        Self::collect_properties_inner(self, &mut buf);
        buf
    }

    fn collect_properties_inner(prop: &PropertyKindOrText<T>, buf: &mut Vec<T>) {
        match prop {
            PropertyKindOrText::Text(_) => {}
            PropertyKindOrText::Sticker(_) => {}
            PropertyKindOrText::Transform(_) => {}
            PropertyKindOrText::Property(p) => buf.push(p.clone()),
            PropertyKindOrText::Group(items) => {
                for p in items {
                    Self::collect_properties_inner(&p.kind, buf);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReplacementFile<T: Clone> {
    pub r#match: String,
    pub replace: PropertyFile<T>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TransformFile<T: Clone> {
    Truncate {
        content: Box<PropertyFile<T>>,
        length: usize,
        #[serde(default = "defaults::bool::<false>")]
        from_start: bool,
    },
    Replace {
        content: Box<PropertyFile<T>>,
        replacements: Vec<ReplacementFile<T>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Transform<T> {
    Truncate {
        content: Box<Property<T>>,
        length: usize,
        from_start: bool,
    },
    Replace {
        content: Box<Property<T>>,
        replacements: BTreeMap<String, Property<T>>,
    },
}

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub enum PropertyKind {
    Song(SongProperty),
    Status(StatusProperty),
    Widget(WidgetProperty),
}

#[derive(Debug, Clone, Hash, Eq, PartialEq, Builder)]
pub struct Property<T> {
    pub kind: PropertyKindOrText<T>,
    pub style: Option<Style>,
    pub default: Option<Box<Property<T>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum WidgetPropertyFile {
    ScanStatus,
    States {
        active_style: Option<StyleFile>,
        separator_style: Option<StyleFile>,
    },
    Volume,
}

#[derive(Debug, Display, Clone, Copy, Hash, Eq, PartialEq)]
pub enum WidgetProperty {
    ScanStatus,
    States {
        active_style: Style,
        separator_style: Style,
    },
    Volume,
}

#[derive(Debug, Default, Serialize, Deserialize, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Alignment {
    #[default]
    Left,
    Right,
    Center,
}

impl From<SongPropertyFile> for SongProperty {
    fn from(value: SongPropertyFile) -> Self {
        match value {
            SongPropertyFile::Filename => SongProperty::Filename,
            SongPropertyFile::FileExtension => SongProperty::FileExtension,
            SongPropertyFile::File => SongProperty::File,
            SongPropertyFile::Title => SongProperty::Title,
            SongPropertyFile::Artist => SongProperty::Artist,
            SongPropertyFile::Album => SongProperty::Album,
            SongPropertyFile::AlbumArtist => SongProperty::AlbumArtist,
            SongPropertyFile::Duration => SongProperty::Duration,
            SongPropertyFile::Track => SongProperty::Track,
            SongPropertyFile::Disc => SongProperty::Disc,
            SongPropertyFile::Other(name) => SongProperty::Other(name),
            SongPropertyFile::Favorite { symbol } => {
                SongProperty::Favorite(symbol.unwrap_or_else(|| "♥".to_owned()))
            }
            SongPropertyFile::Position => SongProperty::Position,
            SongPropertyFile::SampleRate() => SongProperty::SampleRate(),
            SongPropertyFile::Bits() => SongProperty::Bits(),
            SongPropertyFile::Channels() => SongProperty::Channels(),
            SongPropertyFile::Added() => SongProperty::Added(),
            SongPropertyFile::LastModified() => SongProperty::LastModified(),
        }
    }
}

impl From<Alignment> for ratatui::layout::Alignment {
    fn from(value: Alignment) -> Self {
        match value {
            Alignment::Left => Self::Left,
            Alignment::Right => Self::Right,
            Alignment::Center => Self::Center,
        }
    }
}

impl StatusPropertyFile {
    /// Converts a file-side status property to its runtime form. Properties
    /// with no Apple Music equivalent convert to `None` and record a warning
    /// in `crate::config::warnings`.
    pub(crate) fn convert(self) -> Result<Option<StatusProperty>, anyhow::Error> {
        fn removed<T>(name: &'static str) -> Option<T> {
            crate::config::warnings::removed("status property", name);
            None
        }

        Ok(Some(match self {
            StatusPropertyFile::StateV2 {
                playing_label,
                paused_label,
                stopped_label,
                playing_style,
                paused_style,
                stopped_style,
            } => StatusProperty::State {
                playing_label,
                paused_label,
                stopped_label,
                playing_style: playing_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
                paused_style: paused_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
                stopped_style: stopped_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
            },
            StatusPropertyFile::State => StatusProperty::State {
                playing_label: defaults::default_playing_label(),
                paused_label: defaults::default_paused_label(),
                stopped_label: defaults::default_stopped_label(),
                playing_style: None,
                paused_style: None,
                stopped_style: None,
            },
            StatusPropertyFile::Partition => return Ok(removed("Partition")),
            StatusPropertyFile::Duration => StatusProperty::Duration,
            StatusPropertyFile::Elapsed => StatusProperty::Elapsed,
            StatusPropertyFile::Volume => StatusProperty::Volume,
            StatusPropertyFile::Bitrate => StatusProperty::Bitrate,
            StatusPropertyFile::Quality => StatusProperty::Quality,
            StatusPropertyFile::Crossfade => return Ok(removed("Crossfade")),
            StatusPropertyFile::Repeat => StatusProperty::Repeat {
                on_label: defaults::default_on_label(),
                off_label: defaults::default_off_label(),
                one_label: defaults::default_repeat_one_label(),
                on_style: None,
                off_style: None,
                one_style: None,
            },
            StatusPropertyFile::Random => StatusProperty::Random {
                on_label: defaults::default_on_label(),
                off_label: defaults::default_off_label(),
                on_style: None,
                off_style: None,
            },
            StatusPropertyFile::Consume => return Ok(removed("Consume")),
            StatusPropertyFile::Single => return Ok(removed("Single")),
            StatusPropertyFile::RepeatV2 {
                on_label,
                off_label,
                one_label,
                on_style,
                off_style,
                one_style,
            } => StatusProperty::Repeat {
                on_label,
                off_label,
                one_label,
                on_style: on_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
                off_style: off_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
                one_style: one_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
            },
            StatusPropertyFile::RandomV2 {
                on_label,
                off_label,
                on_style,
                off_style,
            } => StatusProperty::Random {
                on_label,
                off_label,
                on_style: on_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
                off_style: off_style
                    .map(|s| -> Result<_> { s.to_config_or(None, None) })
                    .transpose()?,
            },
            StatusPropertyFile::ConsumeV2 { .. } => return Ok(removed("ConsumeV2")),
            StatusPropertyFile::SingleV2 { .. } => return Ok(removed("SingleV2")),
            StatusPropertyFile::QueueLength {
                thousands_separator,
            } => StatusProperty::QueueLength {
                thousands_separator,
            },
            StatusPropertyFile::QueueTimeTotal { separator } => {
                StatusProperty::QueueTimeTotal { separator }
            }
            StatusPropertyFile::QueueTimeRemaining { separator } => {
                StatusProperty::QueueTimeRemaining { separator }
            }
            StatusPropertyFile::ActiveTab => StatusProperty::ActiveTab,
            StatusPropertyFile::InputBuffer() => StatusProperty::InputBuffer(),
            StatusPropertyFile::InputMode() => StatusProperty::InputMode(),
            StatusPropertyFile::KeyHints() => StatusProperty::KeyHints(),
            StatusPropertyFile::SampleRate() => StatusProperty::SampleRate(),
            StatusPropertyFile::Bits() => StatusProperty::Bits(),
            StatusPropertyFile::Channels() => StatusProperty::Channels(),
            StatusPropertyFile::ActiveOutputs { .. } => return Ok(removed("ActiveOutputs")),
            StatusPropertyFile::ActiveOutput { .. } => return Ok(removed("ActiveOutput")),
        }))
    }
}

impl TryFrom<PropertyFile<PropertyKindFile>> for Property<PropertyKind> {
    type Error = anyhow::Error;

    fn try_from(value: PropertyFile<PropertyKindFile>) -> std::result::Result<Self, Self::Error> {
        Ok(Self {
            kind: match value.kind {
                PropertyKindFileOrText::Text(value) => PropertyKindOrText::Text(value),
                PropertyKindFileOrText::Transform(TransformFile::Truncate {
                    content,
                    length,
                    from_start,
                }) => PropertyKindOrText::Transform(Transform::Truncate {
                    content: Box::new((*content).try_into()?),
                    length,
                    from_start,
                }),
                PropertyKindFileOrText::Transform(TransformFile::Replace {
                    content,
                    replacements,
                }) => PropertyKindOrText::Transform(Transform::Replace {
                    content: Box::new((*content).try_into()?),
                    replacements: replacements
                        .into_iter()
                        .map(|r| -> Result<_> { Ok((r.r#match, r.replace.try_into()?)) })
                        .try_collect()?,
                }),
                PropertyKindFileOrText::Sticker(value) => PropertyKindOrText::Sticker(value),
                PropertyKindFileOrText::Property(prop) => {
                    PropertyKindOrText::Property(match prop {
                        PropertyKindFile::Song(s) => PropertyKind::Song(s.into()),
                        PropertyKindFile::Status(s) => match s.convert()? {
                            Some(prop) => PropertyKind::Status(prop),
                            // Dropped properties render as nothing.
                            None => {
                                return Ok(Property {
                                    kind: PropertyKindOrText::Text(String::new()),
                                    style: None,
                                    default: None,
                                });
                            }
                        },
                        PropertyKindFile::Widget(WidgetPropertyFile::Volume) => {
                            PropertyKind::Widget(WidgetProperty::Volume)
                        }
                        PropertyKindFile::Widget(WidgetPropertyFile::States {
                            active_style,
                            separator_style,
                        }) => PropertyKind::Widget(WidgetProperty::States {
                            active_style: active_style.to_config_or(None, None)?,
                            separator_style: separator_style.to_config_or(None, None)?,
                        }),
                        PropertyKindFile::Widget(WidgetPropertyFile::ScanStatus) => {
                            PropertyKind::Widget(WidgetProperty::ScanStatus)
                        }
                    })
                }
                PropertyKindFileOrText::Group(group) => {
                    let res: Vec<_> = group
                        .into_iter()
                        .map(|p| -> Result<Property<PropertyKind>> { p.try_into() })
                        .try_collect()?;
                    PropertyKindOrText::Group(res)
                }
            },
            style: Some(value.style.to_config_or(None, None)?),
            default: value
                .default
                .map(|v| -> Result<_> {
                    Ok(Box::new(
                        TryFrom::<PropertyFile<PropertyKindFile>>::try_from(*v)?,
                    ))
                })
                .transpose()?,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SongFormatFile(pub Vec<PropertyFile<SongPropertyFile>>);

#[derive(Debug, Default, Clone)]
pub struct SongFormat(pub Vec<Property<SongProperty>>);

impl TryFrom<SongFormatFile> for SongFormat {
    type Error = anyhow::Error;

    fn try_from(value: SongFormatFile) -> Result<Self, Self::Error> {
        let properties: Vec<_> = value.0.into_iter().map(|v| v.convert()).try_collect()?;
        Ok(SongFormat(properties))
    }
}

impl Default for SongFormatFile {
    fn default() -> Self {
        Self(vec![
            PropertyFile {
                kind: PropertyKindFileOrText::Group(vec![
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(SongPropertyFile::Track),
                        style: None,
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Text(" ".to_string()),
                        style: None,
                        default: None,
                    },
                ]),
                style: None,
                default: None,
            },
            PropertyFile {
                kind: PropertyKindFileOrText::Group(vec![
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(SongPropertyFile::Artist),
                        style: None,
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Text(" - ".to_string()),
                        style: None,
                        default: None,
                    },
                    PropertyFile {
                        kind: PropertyKindFileOrText::Property(SongPropertyFile::Title),
                        style: None,
                        default: None,
                    },
                ]),
                style: None,
                default: Some(Box::new(PropertyFile {
                    kind: PropertyKindFileOrText::Property(SongPropertyFile::Filename),
                    style: None,
                    default: None,
                })),
            },
        ])
    }
}

impl TryFrom<SongProperty> for Tag {
    type Error = anyhow::Error;

    fn try_from(value: SongProperty) -> Result<Self, Self::Error> {
        match value {
            SongProperty::Filename => bail!("Cannot convert Filename to Tag"),
            SongProperty::File => bail!("Cannot convert File to Tag"),
            SongProperty::FileExtension => bail!("Cannot convert FileExtension to Tag"),
            SongProperty::Title => Ok(Tag::Title),
            SongProperty::Artist => Ok(Tag::Artist),
            SongProperty::Album => Ok(Tag::Album),
            SongProperty::AlbumArtist => Ok(Tag::AlbumArtist),
            SongProperty::Duration => bail!("Cannot convert Duration to Tag"),
            SongProperty::Track => Ok(Tag::Custom("track".to_string())),
            SongProperty::Disc => Ok(Tag::Custom("disc".to_string())),
            SongProperty::Position => bail!("Cannot convert Position to Tag"),
            SongProperty::SampleRate() => bail!("Cannot convert SampleRate to Tag"),
            SongProperty::Bits() => bail!("Cannot convert Bits to Tag"),
            SongProperty::Channels() => bail!("Cannot convert Channels to Tag"),
            SongProperty::Added() => bail!("Cannot convert Added to Tag"),
            SongProperty::LastModified() => bail!("Cannot convert LastModified to Tag"),
            SongProperty::Other(val) => Ok(Tag::Custom(val)),
            SongProperty::Favorite(_) => bail!("Cannot convert Favorite to Tag"),
        }
    }
}
