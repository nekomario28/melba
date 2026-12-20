// Derived from rmpc rmpc/src/ui/panes/search/inputs.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: the MPD multi-field filter form becomes Apple Music's shape -- one
// Query textbox, a "Search in" spinner (Catalog/Library), a "Kind" spinner
// (Songs/Albums/Artists/Playlists), Reset/Search buttons. Rating/liked
// sticker filters, custom query, case-fold and diacritics spinners removed
// (Apple Music search has no such options). Keeps upstream's input types and
// render flow.
use bon::bon;
use ratatui::{
    buffer::Buffer,
    layout::{Alignment, Position, Rect},
    style::Style,
    widgets::{Block, Borders, Widget},
};

use crate::{
    ctx::Ctx,
    model::{SearchKind, SearchScope},
    ui::{
        input::BufferId,
        widgets::{button::Button, input::Input},
    },
};

pub const QUERY_KEY: &str = "query";
pub const SCOPE_KEY: &str = "scope";
pub const KIND_KEY: &str = "kind";
pub const RESET_BUTTON_KEY: &str = "reset";
pub const SEARCH_BUTTON_KEY: &str = "search_button";

#[derive(derive_more::Debug)]
pub(super) struct InputGroups {
    pub inputs: Vec<InputType>,

    search_button: bool,
    focused_idx: usize,
    pub area: Rect,

    text_style: Style,
    separator_style: Style,
    current_item_style: Style,
    highlight_item_style: Style,

    scope: SearchScope,
    kind: SearchKind,
}

#[bon]
impl InputGroups {
    #[builder]
    pub fn new(
        search_button: bool,
        text_style: Style,
        separator_style: Style,
        current_item_style: Style,
        highlight_item_style: Style,
        ctx: &Ctx,
    ) -> Self {
        let mut inputs = Vec::new();

        let buffer_id = BufferId::new();
        ctx.input.create_buffer(buffer_id, None);
        inputs.push(InputType::Textbox(TextboxInput {
            key: QUERY_KEY,
            label: format!(" {:<12}:", "Query"),
            initial_value: None,
            buffer_id,
        }));

        inputs.push(InputType::Separator);
        inputs.push(InputType::Spinner(SpinnerInput {
            key: SCOPE_KEY,
            label: format!(" {:<12}:", "Search in"),
        }));
        inputs.push(InputType::Spinner(SpinnerInput {
            key: KIND_KEY,
            label: format!(" {:<12}:", "Kind"),
        }));

        inputs.push(InputType::Separator);

        inputs.push(InputType::Button(ButtonInput {
            key: RESET_BUTTON_KEY,
            label: " Reset".to_owned(),
        }));

        if search_button {
            inputs.push(InputType::Button(ButtonInput {
                key: SEARCH_BUTTON_KEY,
                label: " Search".to_owned(),
            }));
        }

        Self {
            inputs,
            focused_idx: 0,
            area: Rect::default(),
            search_button,
            text_style,
            separator_style,
            current_item_style,
            highlight_item_style,
            scope: SearchScope::Catalog,
            kind: SearchKind::All,
        }
    }

    pub fn query(&self, ctx: &Ctx) -> String {
        self.textbox_value(QUERY_KEY, ctx).unwrap_or_default()
    }

    pub fn scope(&self) -> SearchScope {
        self.scope
    }

    pub fn kind(&self) -> SearchKind {
        self.kind
    }

    pub fn focused(&self) -> &InputType {
        &self.inputs[self.focused_idx]
    }

    pub fn activate_focused(&mut self, ctx: &Ctx) -> ActionResult {
        match &mut self.inputs[self.focused_idx] {
            InputType::Textbox(input) => {
                if ctx.input.is_active(input.buffer_id) {
                    ctx.input.normal_mode();
                } else if ctx.input.is_normal_mode() {
                    ctx.input.insert_mode(input.buffer_id);
                }

                if self.search_button {
                    ActionResult::None
                } else {
                    ActionResult::Search
                }
            }
            InputType::Spinner(input) => {
                match input.key {
                    SCOPE_KEY => {
                        self.scope = match self.scope {
                            SearchScope::Catalog => SearchScope::Library,
                            SearchScope::Library => SearchScope::Catalog,
                        };
                    }
                    KIND_KEY => {
                        let i = match self.kind {
                            SearchKind::All => 0,
                            SearchKind::Songs => 1,
                            SearchKind::Albums => 2,
                            SearchKind::Artists => 3,
                            SearchKind::Playlists => 4,
                        };
                        self.kind = match (i + 1) % 5 {
                            0 => SearchKind::All,
                            1 => SearchKind::Songs,
                            2 => SearchKind::Albums,
                            3 => SearchKind::Artists,
                            _ => SearchKind::Playlists,
                        };
                    }
                    _ => {}
                }

                if self.search_button {
                    ActionResult::None
                } else {
                    ActionResult::Search
                }
            }
            InputType::Button(ButtonInput {
                key: RESET_BUTTON_KEY,
                ..
            }) => {
                self.reset_all(ctx);

                ActionResult::Reset
            }
            InputType::Button(ButtonInput {
                key: SEARCH_BUTTON_KEY,
                ..
            }) => ActionResult::Search,
            InputType::Button(_) => ActionResult::None,
            InputType::Separator => ActionResult::None,
        }
    }

    fn reset_item(&mut self, idx: usize, ctx: &Ctx) {
        if let Some(input) = self.inputs.get_mut(idx) {
            match input {
                InputType::Textbox(input) => {
                    if let Some(init) = &input.initial_value {
                        ctx.input.set_buffer(init.clone(), input.buffer_id);
                    } else {
                        ctx.input.clear_buffer(input.buffer_id);
                    }
                }
                InputType::Spinner(spinner) => match spinner.key {
                    SCOPE_KEY => {
                        self.scope = SearchScope::Catalog;
                    }
                    KIND_KEY => {
                        self.kind = SearchKind::All;
                    }
                    _ => {}
                },
                InputType::Button(_) | InputType::Separator => {}
            }
        }
    }

    pub fn reset_all(&mut self, ctx: &Ctx) {
        for idx in 0..self.inputs.len() {
            self.reset_item(idx, ctx);
        }
    }

    pub fn reset_focused(&mut self, ctx: &Ctx) {
        self.reset_item(self.focused_idx, ctx);
    }

    pub fn enter_insert_mode(&mut self, ctx: &Ctx) {
        if let InputType::Textbox(input) = self.focused() {
            ctx.input.insert_mode(input.buffer_id);
        }
    }

    pub fn focus_query_insert(&mut self, ctx: &Ctx) {
        self.focused_idx = 0;
        self.enter_insert_mode(ctx);
    }

    pub fn next_non_wrapping(&mut self) {
        self.focused_idx = (self.focused_idx + 1).min(self.inputs.len() - 1);

        if matches!(self.focused(), InputType::Separator) {
            self.next_non_wrapping();
        }
    }

    pub fn prev_non_wrapping(&mut self) {
        if self.focused_idx > 0 {
            self.focused_idx -= 1;
        }

        if matches!(self.focused(), InputType::Separator) {
            self.prev_non_wrapping();
        }
    }

    pub fn focus_input_at(&mut self, position: Position) {
        if !self.area.contains(position) {
            return;
        }
        let y = (position.y - self.area.y) as usize;

        if let Some(input) = self.inputs.get(y)
            && !matches!(input, InputType::Separator)
        {
            self.focused_idx = y;
        }
    }

    fn textbox_value(&self, key: &str, ctx: &Ctx) -> Option<String> {
        for input in &self.inputs {
            if let InputType::Textbox(input) = input
                && input.key == key
            {
                return Some(ctx.input.value(input.buffer_id).trim().to_owned());
            }
        }
        None
    }
}

#[derive(Debug)]
pub(super) enum InputType {
    Textbox(TextboxInput),
    Spinner(SpinnerInput),
    Button(ButtonInput),
    Separator,
}

#[derive(Debug)]
pub(super) struct TextboxInput {
    pub label: String,
    pub key: &'static str,
    pub initial_value: Option<String>,
    pub buffer_id: BufferId,
}

#[derive(Debug)]
pub(super) struct SpinnerInput {
    pub key: &'static str,
    pub label: String,
}

pub(super) enum ActionResult {
    None,
    Search,
    Reset,
}

#[derive(derive_more::Debug)]
pub(super) struct ButtonInput {
    pub key: &'static str,
    pub label: String,
}

impl InputGroups {
    #[cfg(test)]
    pub(crate) fn set_filters(&mut self, scope: SearchScope, kind: SearchKind) {
        self.scope = scope;
        self.kind = kind;
    }

    #[cfg(test)]
    pub(crate) fn set_textbox_value(&mut self, key: &str, value: &str, ctx: &Ctx) {
        for input in &self.inputs {
            if let InputType::Textbox(t) = input
                && t.key == key
            {
                ctx.input.set_buffer(value.to_owned(), t.buffer_id);
            }
        }
    }

    pub fn render(&mut self, mut area: Rect, buf: &mut Buffer, ctx: &Ctx) {
        self.area = area;
        let mut remaining_height = area.height as usize;
        area.height = 1;
        for (idx, input) in self.inputs.iter().enumerate() {
            if remaining_height == 0 {
                break;
            }

            let is_focused = idx == self.focused_idx;

            match input {
                InputType::Textbox(input) => {
                    let widget = Input::builder()
                        .ctx(ctx)
                        .buffer_id(input.buffer_id)
                        .borderless(true)
                        .label(&input.label)
                        .placeholder("<None>")
                        .focused(is_focused && ctx.input.is_active(input.buffer_id));

                    let widget = if ctx.input.is_active(input.buffer_id) && is_focused {
                        widget
                            .label_style(self.highlight_item_style)
                            .input_style(self.text_style)
                            .build()
                    } else if is_focused {
                        widget
                            .label_style(self.current_item_style)
                            .input_style(self.current_item_style)
                            .build()
                    } else {
                        widget
                            .label_style(self.text_style)
                            .input_style(self.text_style)
                            .build()
                    };

                    widget.render(area, buf);
                }
                InputType::Spinner(input) => {
                    let text = match input.key {
                        SCOPE_KEY => match self.scope {
                            SearchScope::Catalog => "Catalog",
                            SearchScope::Library => "Library",
                        },
                        KIND_KEY => match self.kind {
                            SearchKind::All => "All",
                            SearchKind::Songs => "Songs",
                            SearchKind::Albums => "Albums",
                            SearchKind::Artists => "Artists",
                            SearchKind::Playlists => "Playlists",
                        },
                        _ => "",
                    };
                    let inp = Input::new_static()
                        .ctx(ctx)
                        .text(text)
                        .borderless(true)
                        .label(&input.label);

                    let inp = if is_focused {
                        inp.label_style(self.current_item_style)
                            .input_style(self.current_item_style)
                            .call()
                    } else {
                        inp.label_style(self.text_style)
                            .input_style(self.text_style)
                            .call()
                    };

                    inp.render(area, buf);
                }
                InputType::Button(input) => {
                    Button::default()
                        .label(&input.label)
                        .label_alignment(Alignment::Left)
                        .style(if is_focused {
                            self.current_item_style
                        } else {
                            self.text_style
                        })
                        .render(area, buf);
                }
                InputType::Separator => {
                    Block::default()
                        .borders(Borders::TOP)
                        .border_style(self.separator_style)
                        .render(area, buf);
                }
            }
            area.y += 1;
            remaining_height = remaining_height.saturating_sub(1);
        }
    }
}
