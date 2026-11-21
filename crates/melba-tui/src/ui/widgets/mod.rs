// Derived from rmpc rmpc/src/ui/widgets/mod.rs @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58.
// rmpc is BSD-3-Clause: (c) 2024 mierak and contributors; see licenses/LICENSE-rmpc.txt and PROVENANCE.md.
// Adapted: `browser` module dropped (lands in tranche 4).
use ratatui::prelude::Alignment;

pub mod browser;
pub mod button;
pub mod header;
pub mod input;
pub mod progress_bar;
pub mod scan_status;
pub mod scrolling_line;
pub mod tabs;
pub mod virtualized_table;
pub mod volume;

fn get_line_offset(line_width: u16, text_area_width: u16, alignment: Alignment) -> u16 {
    match alignment {
        Alignment::Center => (text_area_width / 2).saturating_sub(line_width / 2),
        Alignment::Right => text_area_width.saturating_sub(line_width),
        Alignment::Left => 0,
    }
}
