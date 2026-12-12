// Derived from rmpc rmpc/src/ui/modals/menu/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: dropped `create_rating_modal`, `create_save_modal`, `create_duplicate_songs_modal`, `create_delete_modal`, `delete_from_playlist_or_show_confirmation` (stickers/server playlists); `add_to_playlist_or_show_modal` re-added adapted to Apple Music library playlists (`library_playlists`/`create_playlist`/`add_to_playlist`, "New playlist..." entry, duplicate check via `playlist_duplicates` + `duplicates_strategy`/`Ask` confirm modal); `MpdClientExt::resolve_and_enqueue` -> `crate::backend::resolve_and_enqueue`, `Enqueue` -> `crate::model`.

use anyhow::Result;
use input_section::InputSection;
use itertools::Itertools;
use list_section::ListSection;
use modal::MenuModal;
use multi_action_section::MultiActionSection;
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
};

use crate::{
    QueryResult,
    backend::resolve_and_enqueue,
    config::{
        keys::actions::{AddOpts, CopyContent, CopyContents},
        theme::properties::{Property, SongProperty},
    },
    ctx::Ctx,
    model::Enqueue,
    shared::{clipboard::Clipboard, macros::status_error},
    ui::{dirstack::DirStackItem, modals::menu::select_section::SelectSection},
};

mod input_section;
mod list_section;
pub mod modal;
mod multi_action_section;
mod select_section;

trait Section {
    fn down(&mut self) -> bool;
    fn up(&mut self) -> bool;
    fn right(&mut self) -> bool {
        true
    }
    fn left(&mut self) -> bool {
        true
    }
    fn selected(&self) -> Option<usize>;
    fn select(&mut self, idx: usize);
    fn unselect(&mut self, ctx: &Ctx);
    fn unfocus(&mut self, _ctx: &Ctx) {}

    /// Returns true if the modal should be destroyed upon executing
    fn confirm(&mut self, ctx: &Ctx) -> Result<bool>;
    fn on_close(&mut self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn len(&self) -> usize;
    fn preferred_height(&self) -> u16;
    fn render(&mut self, area: Rect, buf: &mut Buffer, filter: Option<&str>, ctx: &Ctx);

    fn left_click(&mut self, pos: ratatui::layout::Position, ctx: &Ctx);
    fn double_click(&mut self, pos: ratatui::layout::Position, ctx: &Ctx) -> Result<bool>;

    fn item_labels_iter(&self) -> Box<dyn Iterator<Item = &str> + '_>;
}

#[derive(Debug)]
enum SectionType<'a> {
    Menu(ListSection),
    Select(SelectSection),
    Multi(MultiActionSection<'a>),
    Input(InputSection<'a>),
}

impl Section for SectionType<'_> {
    fn down(&mut self) -> bool {
        match self {
            SectionType::Menu(s) => s.down(),
            SectionType::Multi(s) => s.down(),
            SectionType::Input(s) => s.down(),
            SectionType::Select(s) => s.down(),
        }
    }

    fn up(&mut self) -> bool {
        match self {
            SectionType::Menu(s) => s.up(),
            SectionType::Multi(s) => s.up(),
            SectionType::Input(s) => s.up(),
            SectionType::Select(s) => s.up(),
        }
    }

    fn right(&mut self) -> bool {
        match self {
            SectionType::Menu(s) => s.right(),
            SectionType::Multi(s) => s.right(),
            SectionType::Input(s) => s.right(),
            SectionType::Select(s) => s.right(),
        }
    }

    fn left(&mut self) -> bool {
        match self {
            SectionType::Menu(s) => s.left(),
            SectionType::Multi(s) => s.left(),
            SectionType::Input(s) => s.left(),
            SectionType::Select(s) => s.left(),
        }
    }

    fn selected(&self) -> Option<usize> {
        match self {
            SectionType::Menu(s) => s.selected(),
            SectionType::Multi(s) => s.selected(),
            SectionType::Input(s) => s.selected(),
            SectionType::Select(s) => s.selected(),
        }
    }

    fn select(&mut self, idx: usize) {
        match self {
            SectionType::Menu(s) => s.select(idx),
            SectionType::Multi(s) => s.select(idx),
            SectionType::Input(s) => s.select(idx),
            SectionType::Select(s) => s.select(idx),
        }
    }

    fn unselect(&mut self, ctx: &Ctx) {
        match self {
            SectionType::Menu(s) => s.unselect(ctx),
            SectionType::Multi(s) => s.unselect(ctx),
            SectionType::Input(s) => s.unselect(ctx),
            SectionType::Select(s) => s.unselect(ctx),
        }
    }

    fn unfocus(&mut self, ctx: &Ctx) {
        match self {
            SectionType::Menu(s) => s.unfocus(ctx),
            SectionType::Multi(s) => s.unfocus(ctx),
            SectionType::Input(s) => s.unfocus(ctx),
            SectionType::Select(s) => s.unfocus(ctx),
        }
    }

    fn confirm(&mut self, ctx: &Ctx) -> Result<bool> {
        match self {
            SectionType::Menu(s) => s.confirm(ctx),
            SectionType::Multi(s) => s.confirm(ctx),
            SectionType::Input(s) => s.confirm(ctx),
            SectionType::Select(s) => s.confirm(ctx),
        }
    }

    fn on_close(&mut self, ctx: &Ctx) -> Result<()> {
        match self {
            SectionType::Menu(s) => s.on_close(ctx),
            SectionType::Multi(s) => s.on_close(ctx),
            SectionType::Input(s) => s.on_close(ctx),
            SectionType::Select(s) => s.on_close(ctx),
        }
    }

    fn len(&self) -> usize {
        match self {
            SectionType::Menu(s) => s.len(),
            SectionType::Multi(s) => s.len(),
            SectionType::Input(s) => s.len(),
            SectionType::Select(s) => s.len(),
        }
    }

    fn preferred_height(&self) -> u16 {
        match self {
            SectionType::Menu(s) => s.preferred_height(),
            SectionType::Multi(s) => s.preferred_height(),
            SectionType::Input(s) => s.preferred_height(),
            SectionType::Select(s) => s.preferred_height(),
        }
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer, filter: Option<&str>, ctx: &Ctx) {
        match self {
            SectionType::Menu(s) => s.render(area, buf, filter, ctx),
            SectionType::Multi(s) => s.render(area, buf, filter, ctx),
            SectionType::Input(s) => s.render(area, buf, filter, ctx),
            SectionType::Select(s) => s.render(area, buf, filter, ctx),
        }
    }

    fn left_click(&mut self, pos: Position, ctx: &Ctx) {
        match self {
            SectionType::Menu(s) => s.left_click(pos, ctx),
            SectionType::Multi(s) => s.left_click(pos, ctx),
            SectionType::Input(s) => s.left_click(pos, ctx),
            SectionType::Select(s) => s.left_click(pos, ctx),
        }
    }

    fn double_click(&mut self, pos: Position, ctx: &Ctx) -> Result<bool> {
        match self {
            SectionType::Menu(s) => s.double_click(pos, ctx),
            SectionType::Multi(s) => s.double_click(pos, ctx),
            SectionType::Input(s) => s.double_click(pos, ctx),
            SectionType::Select(s) => s.double_click(pos, ctx),
        }
    }

    fn item_labels_iter(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        match self {
            SectionType::Menu(s) => s.item_labels_iter(),
            SectionType::Multi(s) => s.item_labels_iter(),
            SectionType::Input(s) => s.item_labels_iter(),
            SectionType::Select(s) => s.item_labels_iter(),
        }
    }
}

pub fn create_add_modal<'a>(
    opts: Vec<(String, AddOpts, (Vec<Enqueue>, Option<usize>))>,
    ctx: &Ctx,
) -> MenuModal<'a> {
    MenuModal::new(ctx)
        .list_section(ctx, |section| {
            let current_song_idx = ctx.current_song_index();
            let mut section = section;

            for (label, options, (enqueue, hovered_idx)) in opts {
                section = section.item(label, move |ctx| {
                    if !enqueue.is_empty() {
                        resolve_and_enqueue(
                            ctx,
                            enqueue,
                            options.position,
                            options.autoplay,
                            current_song_idx,
                            hovered_idx,
                        );
                    }
                    Ok(())
                });
            }
            Some(section)
        })
        .list_section(ctx, |section| Some(section.item("Cancel", |_ctx| Ok(()))))
        .build()
}

pub fn create_copy_to_clipboard_modal<'a, I>(
    opts: &Vec<(String, CopyContents)>,
    column_formats: Vec<Property<SongProperty>>,
    items: Vec<I>,
    all_items: Vec<I>,
    display_value_sep: &'static str,
    sep: &'static str,
    ctx: &Ctx,
) -> MenuModal<'a>
where
    I: DirStackItem + Send + Sync + 'static,
{
    MenuModal::new(ctx)
        .select_section(ctx, |mut section| {
            for opt in opts {
                section.add_item(opt.0.clone(), opt.0.clone());
            }

            let opts = opts.clone();
            section.action(move |ctx, value| {
                let Some(opt) = opts.iter().find(|opt| opt.0 == value) else {
                    // shouldn't happen since the options are generated from
                    // the same list, but just in case
                    status_error!("Invalid option selected");
                    return Ok(());
                };

                let (sep, format) = match &opt.1.content {
                    CopyContent::DisplayedValue => (display_value_sep, &column_formats),
                    CopyContent::Metadata(props) => (sep, props),
                };

                let items = if opt.1.all { all_items } else { items };
                let content = items
                    .into_iter()
                    .map(|song| <I as DirStackItem>::format(&song, format, sep, ctx))
                    .join("\n");

                Clipboard::from(content).write_with_status();
                Ok(())
            });
            Some(section)
        })
        .list_section(ctx, |section| Some(section.item("Cancel", |_ctx| Ok(()))))
        .build()
}

const NEW_PLAYLIST_LABEL: &str = "New playlist…";

/// Add `uris` to the library playlist named `name`, creating it when it does
/// not exist (mirrors upstream's implicit create-on-add). Duplicate handling
/// follows `strategy` like upstream `add_to_playlist_or_show_modal`, but all
/// backend work happens on the backend thread (`query` + `command`, never
/// `query_sync`).
pub fn add_to_named_playlist(
    name: String,
    uris: Vec<String>,
    strategy: crate::config::keys::actions::DuplicateStrategy,
    ctx: &Ctx,
) {
    add_to_playlist_checked(None, name, uris, strategy, ctx);
}

/// Core add-to-playlist flow for every `Save` path (picker, named playlist,
/// current song). `playlist_id` is `None` when the target was given by name
/// only; it is resolved (and created when missing) on the backend thread.
fn add_to_playlist_checked(
    playlist_id: Option<String>,
    playlist_name: String,
    uris: Vec<String>,
    strategy: crate::config::keys::actions::DuplicateStrategy,
    ctx: &Ctx,
) {
    use crate::config::keys::actions::DuplicateStrategy;

    if matches!(strategy, DuplicateStrategy::Ask) {
        // Duplicates must be known before the modal can be built, so this is
        // a query answered on the UI side by `resolve_duplicate_check`.
        let name = playlist_name.clone();
        ctx.query()
            .id(DUPLICATE_CHECK)
            .replace_id(DUPLICATE_CHECK)
            .lane(crate::backend::Lane::Catalog)
            .query(move |client| {
                let found = client
                    .library_playlists()?
                    .into_iter()
                    .find(|p| p.name == name || Some(&p.id) == playlist_id.as_ref());
                let (playlist_id, duplicates) = match found {
                    Some(p) => (
                        Some(p.id.clone()),
                        client.playlist_duplicates(&p.id, &uris)?,
                    ),
                    None => (playlist_id.clone(), Vec::new()),
                };
                Ok(QueryResult::DuplicateCheck(Box::new(
                    crate::backend::DuplicateCheck {
                        playlist_id,
                        playlist_name: name,
                        uris,
                        duplicates,
                    },
                )))
            });
        return;
    }

    ctx.catalog_command(move |_, client| {
        let playlist_id = match playlist_id {
            Some(id) => id,
            None => match client
                .library_playlists()?
                .into_iter()
                .find(|p| p.name == playlist_name)
            {
                Some(p) => p.id,
                None => client.create_playlist(&playlist_name)?.id,
            },
        };
        let duplicates = client.playlist_duplicates(&playlist_id, &uris)?;
        match strategy {
            DuplicateStrategy::None if !duplicates.is_empty() => {
                crate::status_warn!(
                    "{} of {} songs are already in {playlist_name}; nothing added",
                    duplicates.len(),
                    uris.len()
                );
            }
            DuplicateStrategy::NonDuplicate if !duplicates.is_empty() => {
                let missing: Vec<String> = uris
                    .iter()
                    .filter(|u| !duplicates.contains(u))
                    .cloned()
                    .collect();
                client.add_to_playlist(&playlist_id, &missing)?;
                crate::status_info!("Added {} songs to playlist {playlist_name}", missing.len());
            }
            _ => {
                client.add_to_playlist(&playlist_id, &uris)?;
                crate::status_info!("Added {} songs to playlist {playlist_name}", uris.len());
            }
        }
        Ok(())
    });
}

/// UI side of the Ask duplicate check: add directly when nothing is
/// duplicated, otherwise ask via a confirm modal ("Add all" /
/// "Skip duplicates" / "Cancel").
pub fn resolve_duplicate_check(check: crate::backend::DuplicateCheck, ctx: &Ctx) {
    use crate::ui::modals::confirm_modal::{Action, ConfirmModal};

    let crate::backend::DuplicateCheck {
        playlist_id,
        playlist_name,
        uris,
        duplicates,
    } = check;

    if duplicates.is_empty() {
        let name = playlist_name.clone();
        ctx.catalog_command(move |_, client| {
            let playlist_id = match playlist_id {
                Some(id) => id,
                None => match client
                    .library_playlists()?
                    .into_iter()
                    .find(|p| p.name == name)
                {
                    Some(p) => p.id,
                    None => client.create_playlist(&name)?.id,
                },
            };
            client.add_to_playlist(&playlist_id, &uris)?;
            crate::status_info!("Added {} songs to playlist {name}", uris.len());
            Ok(())
        });
        return;
    }

    let dup_count = duplicates.len();
    let all_uris = uris.clone();
    let skip_uris: Vec<String> = uris
        .into_iter()
        .filter(|u| !duplicates.contains(u))
        .collect();
    let id = playlist_id.clone().unwrap_or_default();
    let name = playlist_name.clone();
    let modal = ConfirmModal::builder()
        .ctx(ctx)
        .message(vec![format!(
            "{dup_count} of {} songs are already in {playlist_name}",
            all_uris.len()
        )])
        .action(Action::CustomButtons {
            buttons: vec![
                (
                    "Add all",
                    Box::new(move |ctx| {
                        let id = id.clone();
                        let uris = all_uris.clone();
                        let name = name.clone();
                        ctx.catalog_command(move |_, client| {
                            client.add_to_playlist(&id, &uris)?;
                            crate::status_info!("Added {} songs to playlist {name}", uris.len());
                            Ok(())
                        });
                        Ok(())
                    }),
                ),
                (
                    "Skip duplicates",
                    Box::new(move |ctx| {
                        let id = playlist_id.clone().unwrap_or_default();
                        let uris = skip_uris.clone();
                        let name = playlist_name.clone();
                        ctx.catalog_command(move |_, client| {
                            client.add_to_playlist(&id, &uris)?;
                            crate::status_info!("Added {} songs to playlist {name}", uris.len());
                            Ok(())
                        });
                        Ok(())
                    }),
                ),
                ("Cancel", Box::new(|_ctx| Ok(()))),
            ],
        })
        .build();
    crate::modal!(ctx, modal);
}

const DUPLICATE_CHECK: &str = "playlist_duplicate_check";

pub fn add_to_playlist_or_show_modal(
    uris: Vec<String>,
    strategy: crate::config::keys::actions::DuplicateStrategy,
    ctx: &Ctx,
) {
    ctx.catalog_then(
        |client| client.library_playlists(),
        move |ctx, playlists| {
            build_add_to_playlist_modal(ctx, playlists, uris, strategy);
            Ok(())
        },
    );
}

fn build_add_to_playlist_modal(
    ctx: &Ctx,
    playlists: Vec<crate::model::PlaylistSummary>,
    uris: Vec<String>,
    strategy: crate::config::keys::actions::DuplicateStrategy,
) {
    use crate::ui::modals::{input_modal::InputModal, select_modal::SelectModal};

    // Only editable Apple Music playlists can receive tracks; read-only
    // editorial/followed playlists are excluded so users cannot pick a
    // guaranteed HTTP 403/405 target.
    let editable: Vec<crate::model::PlaylistSummary> =
        playlists.into_iter().filter(|p| p.can_edit).collect();
    let mut options: Vec<String> = editable.iter().map(|p| p.name.clone()).collect();
    options.push(NEW_PLAYLIST_LABEL.to_owned());
    let playlist_count = editable.len();

    let modal = SelectModal::builder()
        .ctx(ctx)
        .title("Add to playlist")
        .options(options)
        .confirm_label("Add")
        .on_confirm(move |ctx, _selected, idx| {
            if idx == playlist_count {
                let uris = uris.clone();
                crate::modal!(
                    ctx,
                    InputModal::new(ctx)
                        .title("Create new playlist")
                        .confirm_label("Create")
                        .input_label("Playlist name:")
                        .on_confirm(move |ctx, value| {
                            let name = value.to_owned();
                            let uris = uris.clone();
                            ctx.catalog_command(move |_, client| {
                                let playlist = client.create_playlist(&name)?;
                                client.add_to_playlist(&playlist.id, &uris)?;
                                crate::status_info!(
                                    "Added {} songs to playlist {name}",
                                    uris.len()
                                );
                                Ok(())
                            });
                            Ok(())
                        })
                );
                return Ok(());
            }

            let Some(playlist) = editable.get(idx) else {
                return Ok(());
            };
            let playlist = playlist.clone();
            let uris = uris.clone();
            add_to_playlist_checked(Some(playlist.id), playlist.name, uris, strategy, ctx);
            Ok(())
        })
        .build();

    crate::modal!(ctx, modal);
}
