# melba-tui provenance ledger

Every file under `src/` that derives from rmpc carries a header line in the
form:

    // Derived from rmpc <upstream path> @ 3f5bb1e5d47ad16caff0f43960a9319e0d209a58
    // rmpc is BSD-3-Clause: (c) 2024 mierak and contributors, licenses/LICENSE-rmpc.txt

Upstream pin: `3f5bb1e5d47ad16caff0f43960a9319e0d209a58` (rmpc 0.10.1).
Adaptations replace MPD client types (`rmpc_mpd::*`) with
`crate::model`/`crate::backend` and drop MPD-, yt-dlp-, IPC-, cava- and
local-lrc-only branches; upstream logic and presentation are otherwise kept
verbatim so the port stays auditable with `diff` against the pinned tree.

Deferred to later tranches (not yet ported, do not appear in this tree):
`ctx.rs`, `core/` (event loop, work, command, input, scheduler,
config_watcher), `shared/events.rs`, `shared/keys/` (input-mode resolver),
`shared/{logging,clipboard,album_art,config_read,dependencies}.rs`,
`ui/` (panes, modals, widgets, input, dirstack, image facade, browser).

## Landed files (tranche 1: foundation — config/theme engine + backend spine)

| Upstream | Ours |
| --- | --- |
| `rmpc/src/config/album_art.rs` | `src/config/album_art.rs` |
| `rmpc/src/config/artists.rs` | `src/config/artists.rs` |
| `rmpc/src/config/cli.rs` | `src/config/cli.rs` |
| `rmpc/src/config/defaults.rs` | `src/config/defaults.rs` |
| `rmpc/src/config/keys/actions.rs` | `src/config/keys/actions.rs` |
| `rmpc/src/config/keys/key.rs` | `src/config/keys/key.rs` |
| `rmpc/src/config/keys/mod.rs` | `src/config/keys/mod.rs` |
| `rmpc/src/config/mod.rs` | `src/config/mod.rs` |
| `rmpc/src/config/search.rs` | `src/config/search.rs` |
| `rmpc/src/config/sort_mode.rs` | `src/config/sort_mode.rs` |
| `rmpc/src/config/tabs.rs` | `src/config/tabs.rs` |
| `rmpc/src/config/theme/borders.rs` | `src/config/theme/borders.rs` |
| `rmpc/src/config/theme/header.rs` | `src/config/theme/header.rs` |
| `rmpc/src/config/theme/level_styles.rs` | `src/config/theme/level_styles.rs` |
| `rmpc/src/config/theme/lyrics.rs` | `src/config/theme/lyrics.rs` |
| `rmpc/src/config/theme/mod.rs` | `src/config/theme/mod.rs` |
| `rmpc/src/config/theme/progress_bar.rs` | `src/config/theme/progress_bar.rs` |
| `rmpc/src/config/theme/properties.rs` | `src/config/theme/properties.rs` |
| `rmpc/src/config/theme/queue_table.rs` | `src/config/theme/queue_table.rs` |
| `rmpc/src/config/theme/scrollbar.rs` | `src/config/theme/scrollbar.rs` |
| `rmpc/src/config/theme/style.rs` | `src/config/theme/style.rs` |
| `rmpc/src/config/theme/volume_slider.rs` | `src/config/theme/volume_slider.rs` |
| `rmpc/src/shared/args.rs` | `src/shared/args.rs` |
| `rmpc/src/shared/cmp.rs` | `src/shared/cmp.rs` |
| `rmpc/src/shared/duration_format.rs` | `src/shared/duration_format.rs` |
| `rmpc/src/shared/exit_code.rs` | `src/shared/exit_code.rs` |
| `rmpc/src/shared/ext.rs` | `src/shared/ext.rs` |
| `rmpc/src/shared/geometry.rs` | `src/shared/geometry.rs` |
| `rmpc/src/shared/id.rs` | `src/shared/id.rs` |
| `rmpc/src/shared/image.rs` | `src/shared/image.rs` |
| `rmpc/src/shared/macros.rs` | `src/shared/macros.rs` |
| `rmpc/src/shared/mouse_event.rs` | `src/shared/mouse_event.rs` |
| `rmpc/src/shared/percent.rs` | `src/shared/percent.rs` |
| `rmpc/src/shared/ring_vec.rs` | `src/shared/ring_vec.rs` |
| `rmpc/src/shared/song_ext.rs` | `src/shared/song_ext.rs` |
| `rmpc/src/shared/terminal/crossterm_backend.rs` | `src/shared/terminal/crossterm_backend.rs` |
| `rmpc/src/shared/terminal/emulator.rs` | `src/shared/terminal/emulator.rs` |
| `rmpc/src/shared/terminal/features.rs` | `src/shared/terminal/features.rs` |
| `rmpc/src/shared/terminal/mod.rs` | `src/shared/terminal/mod.rs` |
| `rmpc/src/shared/terminal/tty.rs` | `src/shared/terminal/tty.rs` |
| `rmpc/src/shared/tmux.rs` | `src/tmux.rs` (moved to crate root; module path `crate::tmux`) |

## Melba-side files (new code, no upstream counterpart)

- `src/model.rs` — MPD-shaped client-state types the ported panes read
  (`MetadataTag`, `Song`, `Status`, `QueuePosition`, `ValueChange`, `Tag`,
  `Filter`, `BackendEvent`, …); replaces `rmpc_mpd::commands::*`.
- `src/backend/mod.rs` — `Backend` trait + `BackendQuery`/`BackendCommand`/
  `QueryResult` envelopes; replaces `rmpc_mpd::MpdClient` and
  `rmpc/src/shared/mpd_query.rs`.
- `src/backend/fixture.rs` — synthetic fixture backend (slice 2 demo data).
- `src/shared/env.rs`, `src/shared/paths.rs`, `src/shared/version.rs` — local
  reimplementation of the `rmpc_shared` env/path/version helpers we actually
  use (`rmpc-shared` is excluded scope).
- `src/lib.rs`, `src/main.rs`, `src/shared/mod.rs`, `src/config/mod.rs`
  module wiring, `assets/synthetic_art.png` (generated placeholder art
  replacing upstream `assets/default.jpg`).
