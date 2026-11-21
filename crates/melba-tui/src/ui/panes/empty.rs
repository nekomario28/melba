// Derived from rmpc rmpc/src/ui/panes/empty.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
use anyhow::Result;
use ratatui::{Frame, layout::Rect};

use crate::{ctx::Ctx, shared::keys::ActionEvent, ui::panes::Pane};

#[derive(Debug)]
pub struct EmptyPane;

impl Pane for EmptyPane {
    fn render(&mut self, _frame: &mut Frame, _area: Rect, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn handle_action(&mut self, _event: &mut ActionEvent, _ctx: &mut Ctx) -> Result<()> {
        Ok(())
    }
}
