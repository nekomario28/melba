// Derived from rmpc rmpc/src/ui/panes/lyrics.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `Lrc`/`.lrc` files replaced by `model::Lyrics` (Apple synced
// lyrics, `mk.lyrics`, LRCLIB fallback in slice 4) fetched through the backend
// thread via `ctx.query` instead of a local `LrcIndex`. Synced lyrics keep
// upstream's current-line centering; unsynced lyrics render as a manually
// scrollable list; instrumental shows a centered marker; `None` renders the
// pane empty like upstream.
use anyhow::Result;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::Text,
};

use super::Pane;
use crate::{
    backend::{QueryResult, run_status_update},
    config::{tabs::PaneType, theme::properties::Alignment},
    ctx::Ctx,
    model::{Lyrics, State},
    shared::{
        id::{self, Id},
        keys::ActionEvent,
        mouse_event::{MouseEvent, MouseEventKind},
    },
    ui::UiEvent,
};

pub const LYRICS: &str = "lyrics";

#[derive(Debug)]
pub struct LyricsPane {
    area: Rect,
    /// Timestamp (`at_ms`) rendered at each visible row in synced mode so
    /// clicking a lyric line jumps playback directly to that line.
    rendered_line_ms: Vec<Option<u32>>,
    current_lyrics: Option<Lyrics>,
    initialized: bool,
    last_requested_line_idx: usize,
    next_line_schedule_id: Id,
    /// Manual scroll offset for unsynced lyrics.
    scroll: usize,
}

impl LyricsPane {
    pub fn new(_ctx: &Ctx) -> Self {
        Self {
            area: Rect::default(),
            rendered_line_ms: Vec::new(),
            current_lyrics: None,
            initialized: false,
            last_requested_line_idx: 0,
            next_line_schedule_id: id::new(),
            scroll: 0,
        }
    }

    /// Issues the lyrics backend query for the current song; `replace_id`
    /// keeps rapid track skips from piling up requests.
    pub fn request_lyrics(&self, ctx: &Ctx) {
        let Some(song) = ctx.current_song().cloned() else {
            return;
        };
        ctx.query()
            .id(LYRICS)
            .replace_id(LYRICS)
            .target(PaneType::Lyrics)
            .lane(crate::backend::Lane::Catalog)
            .query(move |client| {
                let uri = song.file.clone();
                Ok(QueryResult::Lyrics {
                    uri,
                    lyrics: client.lyrics(&song)?,
                })
            });
    }

    /// Millisecond position used to pick the current line, with the
    /// user-configured `lyrics_offset_ms` applied (upstream `LrcOffset`).
    fn position_ms(ctx: &Ctx) -> u32 {
        ctx.effective_elapsed()
            .as_millis()
            .try_into()
            .unwrap_or(u32::MAX)
            .saturating_add_signed(ctx.config.lyrics_offset_ms.try_into().unwrap_or(0))
    }
}

fn align_text(text: Text, alignment: Alignment) -> Text {
    match alignment {
        Alignment::Left => text.left_aligned(),
        Alignment::Right => text.right_aligned(),
        Alignment::Center => text.centered(),
    }
}

fn format_line(at_ms: Option<u32>, text: &str, show_timestamp: bool) -> String {
    if show_timestamp && !text.is_empty() {
        let secs = u64::from(at_ms.unwrap_or_default()) / 1000;
        format!("[{:02}:{:02}] {text}", secs / 60, secs % 60)
    } else {
        text.to_owned()
    }
}

impl LyricsPane {
    fn render_synced(
        rendered_line_ms: &mut Vec<Option<u32>>,
        last_requested_line_idx: &mut usize,
        next_line_schedule_id: Id,
        lyrics: &Lyrics,
        frame: &mut Frame,
        area: Rect,
        ctx: &Ctx,
    ) {
        let position_ms = Self::position_ms(ctx);
        let (current_line_idx, first_line_reached) = lyrics
            .active_line(position_ms)
            .map_or((0, false), |idx| (idx, true));

        let rows = area.height;
        rendered_line_ms.clear();
        rendered_line_ms.resize(usize::from(rows), None);
        let areas = Layout::vertical((0..rows).map(|_| Constraint::Length(1))).split(area);
        let middle_row = rows.saturating_sub(1) / 2;

        let default_style = ctx.config.as_text_style();
        let middle_style = if first_line_reached {
            ctx.config
                .as_text_style()
                .patch(ctx.config.theme.highlighted_item_style)
        } else {
            default_style
        };

        let timestamp = ctx.config.theme.lyrics.timestamp;

        let Some(current_line) = lyrics.lines.get(current_line_idx) else {
            return;
        };
        let formatted_line = format_line(current_line.at_ms, &current_line.text, timestamp);

        let wrapped_lines = textwrap::wrap(&formatted_line, area.width as usize);
        let wrapped_lines_length = wrapped_lines.len();

        let active_lyric_start_row =
            (middle_row as usize).saturating_sub(wrapped_lines_length.saturating_sub(1));
        let mut current_area = active_lyric_start_row;

        for l in wrapped_lines {
            let Some(area) = areas.get(current_area) else {
                break;
            };
            if let Some(slot) = rendered_line_ms.get_mut(current_area) {
                *slot = current_line.at_ms;
            }
            let text = Text::from(l).style(middle_style);
            frame.render_widget(align_text(text, ctx.config.theme.lyrics.alignment), *area);
            current_area += 1;
        }

        let mut before_lyrics_cursor = current_line_idx;
        let mut before_area_cursor = active_lyric_start_row;
        while before_lyrics_cursor > 0 && before_area_cursor > 0 {
            before_lyrics_cursor -= 1;
            let Some(line) = lyrics.lines.get(before_lyrics_cursor) else {
                break;
            };
            let formatted_line = format_line(line.at_ms, &line.text, timestamp);
            for l in textwrap::wrap(&formatted_line, area.width as usize)
                .iter()
                .rev()
            {
                if before_area_cursor == 0 {
                    break;
                }
                let Some(area) = areas.get(before_area_cursor - 1) else {
                    break;
                };
                if let Some(slot) = rendered_line_ms.get_mut(before_area_cursor - 1) {
                    *slot = line.at_ms;
                }
                let text = Text::from(l.as_ref()).style(default_style);
                frame.render_widget(align_text(text, ctx.config.theme.lyrics.alignment), *area);
                before_area_cursor -= 1;
            }
        }
        let mut after_lyrics_cursor = current_line_idx;
        let mut after_area_cursor = current_area.saturating_sub(1);

        while !areas.is_empty()
            && after_lyrics_cursor < lyrics.lines.len() - 1
            && after_area_cursor < areas.len() - 1
        {
            after_lyrics_cursor += 1;
            let Some(line) = lyrics.lines.get(after_lyrics_cursor) else {
                break;
            };
            let formatted_line = format_line(line.at_ms, &line.text, timestamp);
            for l in textwrap::wrap(&formatted_line, area.width as usize) {
                let Some(area) = areas.get(after_area_cursor + 1) else {
                    break;
                };
                if let Some(slot) = rendered_line_ms.get_mut(after_area_cursor + 1) {
                    *slot = line.at_ms;
                }
                let text = Text::from(l).style(default_style);
                frame.render_widget(align_text(text, ctx.config.theme.lyrics.alignment), *area);
                after_area_cursor += 1;
            }
        }

        // Schedule a status update so the next line lights up on time while playing.
        if ctx.status.state == State::Play
            && *last_requested_line_idx != current_line_idx + 1
            && let Some(line) = lyrics.lines.get(current_line_idx + 1)
            && let Some(at_ms) = line.at_ms
        {
            *last_requested_line_idx = current_line_idx + 1;
            let wait = std::time::Duration::from_millis(
                u64::from(at_ms).saturating_sub(u64::from(position_ms)),
            );
            ctx.scheduler
                .schedule_replace(next_line_schedule_id, wait, |t| {
                    run_status_update(t);
                    Ok(())
                });
        }
    }

    fn render_unsynced(&self, lyrics: &Lyrics, frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let rows = area.height;
        let areas = Layout::vertical((0..rows).map(|_| Constraint::Length(1))).split(area);
        let default_style = ctx.config.as_text_style();
        let timestamp = ctx.config.theme.lyrics.timestamp;

        let mut row = 0usize;
        for line in lyrics.lines.iter().skip(self.scroll) {
            let formatted = format_line(line.at_ms, &line.text, timestamp);
            for l in textwrap::wrap(&formatted, area.width as usize) {
                let Some(area) = areas.get(row) else {
                    return;
                };
                frame.render_widget(
                    align_text(
                        Text::from(l).style(default_style),
                        ctx.config.theme.lyrics.alignment,
                    ),
                    *area,
                );
                row += 1;
            }
        }
    }

    fn render_instrumental(frame: &mut Frame, area: Rect, ctx: &Ctx) {
        let rows = area.height;
        let areas = Layout::vertical((0..rows).map(|_| Constraint::Length(1))).split(area);
        let middle_row = rows.saturating_sub(1) / 2;
        let Some(area) = areas.get(middle_row as usize) else {
            return;
        };
        let text = Text::from("Instrumental").style(ctx.config.as_text_style());
        frame.render_widget(align_text(text, ctx.config.theme.lyrics.alignment), *area);
    }
}

impl Pane for LyricsPane {
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx) -> Result<()> {
        enum Mode {
            Synced,
            Plain,
            Instrumental,
            None,
        }
        self.area = area;
        let mode = match &self.current_lyrics {
            Some(l) if l.instrumental => Mode::Instrumental,
            Some(l) if l.synced => Mode::Synced,
            Some(_) => Mode::Plain,
            None => Mode::None,
        };
        match mode {
            Mode::Instrumental => {
                self.rendered_line_ms.clear();
                Self::render_instrumental(frame, area, ctx);
                Ok(())
            }
            Mode::Synced => {
                if let Some(lyrics) = self.current_lyrics.as_ref() {
                    Self::render_synced(
                        &mut self.rendered_line_ms,
                        &mut self.last_requested_line_idx,
                        self.next_line_schedule_id,
                        lyrics,
                        frame,
                        area,
                        ctx,
                    );
                }
                Ok(())
            }
            Mode::Plain => {
                self.rendered_line_ms.clear();
                let Some(lyrics) = &self.current_lyrics else {
                    return Ok(());
                };
                self.render_unsynced(lyrics, frame, area, ctx);
                Ok(())
            }
            Mode::None => {
                self.rendered_line_ms.clear();
                Ok(())
            }
        }
    }

    fn handle_mouse_event(&mut self, event: MouseEvent, ctx: &Ctx) -> Result<()> {
        if !self.area.contains(event.into()) {
            return Ok(());
        }
        let Some(lyrics) = self.current_lyrics.as_ref() else {
            return Ok(());
        };
        match event.kind {
            MouseEventKind::LeftClick | MouseEventKind::DoubleClick
                if lyrics.synced && matches!(ctx.status.state, State::Play | State::Pause) =>
            {
                let row = usize::from(event.y.saturating_sub(self.area.y));
                if let Some(Some(at_ms)) = self.rendered_line_ms.get(row).copied() {
                    let target_ms = i64::from(at_ms)
                        .saturating_sub(ctx.config.lyrics_offset_ms)
                        .max(0) as u64;
                    let target = std::time::Duration::from_millis(target_ms);
                    ctx.seek_optimistic(target);
                    ctx.command(move |_, client| {
                        client.seek_current_ms(target_ms)?;
                        Ok(())
                    });
                }
            }
            MouseEventKind::ScrollDown if !lyrics.synced && !lyrics.instrumental => {
                let max_scroll = lyrics.lines.len().saturating_sub(1);
                self.scroll = self
                    .scroll
                    .saturating_add(ctx.config.scroll_amount)
                    .min(max_scroll);
                ctx.render()?;
            }
            MouseEventKind::ScrollUp if !lyrics.synced && !lyrics.instrumental => {
                self.scroll = self.scroll.saturating_sub(ctx.config.scroll_amount);
                ctx.render()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn before_show(&mut self, ctx: &Ctx) -> Result<()> {
        if !self.initialized {
            self.request_lyrics(ctx);
            self.last_requested_line_idx = 0;
            self.scroll = 0;
            self.initialized = true;
        }
        Ok(())
    }

    fn on_query_finished(
        &mut self,
        id: &'static str,
        data: QueryResult,
        _is_visible: bool,
        ctx: &Ctx,
    ) -> Result<()> {
        if let (LYRICS, QueryResult::Lyrics { uri, lyrics }) = (id, data) {
            let current_uri = ctx.current_song().map(|s| s.file.as_str());
            if !uri.is_empty() && current_uri != Some(uri.as_str()) {
                log::debug!(
                    response_uri = uri.as_str(),
                    current_uri:?;
                    "Dropping stale lyrics response"
                );
                return Ok(());
            }
            self.current_lyrics = lyrics;
            self.scroll = 0;
            self.last_requested_line_idx = 0;
            ctx.render()?;
        }
        Ok(())
    }

    fn on_event(&mut self, event: &mut UiEvent, _is_visible: bool, ctx: &Ctx) -> Result<()> {
        match event {
            UiEvent::SongChanged | UiEvent::Reconnected => {
                self.current_lyrics = None;
                self.scroll = 0;
                self.last_requested_line_idx = 0;
                self.request_lyrics(ctx);
                ctx.render()?;
            }
            UiEvent::Player | UiEvent::PlaybackStateChanged => {
                self.last_requested_line_idx = 0;
                if ctx.current_song().is_none() {
                    self.current_lyrics = None;
                }
                ctx.render()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_action(&mut self, event: &mut ActionEvent, _ctx: &mut Ctx) -> Result<()> {
        use crate::config::keys::actions::CommonAction;
        if let Some(action) = event.claim_common() {
            match action {
                CommonAction::Up => {
                    self.scroll = self.scroll.saturating_sub(1);
                }
                CommonAction::Down => {
                    if let Some(lyrics) = &self.current_lyrics
                        && self.scroll + 1 < lyrics.lines.len()
                    {
                        self.scroll += 1;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
