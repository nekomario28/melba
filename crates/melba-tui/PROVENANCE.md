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

Files that have not been ported yet are tracked by tranche in the "Tranche
ledger" section of `specs/done/melba-tui/plan.md`, not here.

| Melba file | Upstream source | Notes |
| --- | --- | --- |
| `src/config/album_art.rs` | `rmpc/src/config/album_art.rs` | ported |
| `src/config/artists.rs` | `rmpc/src/config/artists.rs` | ported |
| `src/config/cli.rs` | `rmpc/src/config/cli.rs` | ported |
| `src/config/defaults.rs` | `rmpc/src/config/defaults.rs` | clickable transport (`⏮`/`⏸`/`▶`/`⏭`) & mode icons (`↻`/`↻1`/`⇄`), Queue-first layout, `melbad` quality/verdict header |
| `src/config/keys/actions.rs` | `rmpc/src/config/keys/actions.rs` | removed actions drop to `None` via `Option` with config warnings |
| `src/config/keys/key.rs` | `rmpc/src/config/keys/key.rs` | ported |
| `src/config/keys/mod.rs` | `rmpc/src/config/keys/mod.rs` | default keybinds drop removed actions; `r` = `ToggleFavorite` |
| `src/config/mod.rs` | `rmpc/src/config/mod.rs` | ported |
| `src/config/search.rs` | `rmpc/src/config/search.rs` | ported |
| `src/config/sort_mode.rs` | `rmpc/src/config/sort_mode.rs` | ported |
| `src/config/tabs.rs` | `rmpc/src/config/tabs.rs` | `Directories`/`AlbumArtists`/`Browser`/`Sticker` removed at runtime, map to `Empty` + warning; `RecentlyPlayed` added |
| `src/config/theme/borders.rs` | `rmpc/src/config/theme/borders.rs` | ported |
| `src/config/theme/header.rs` | `rmpc/src/config/theme/header.rs` | ported |
| `src/config/theme/level_styles.rs` | `rmpc/src/config/theme/level_styles.rs` | ported |
| `src/config/theme/lyrics.rs` | `rmpc/src/config/theme/lyrics.rs` | ported |
| `src/config/theme/mod.rs` | `rmpc/src/config/theme/mod.rs` | ported |
| `src/config/theme/progress_bar.rs` | `rmpc/src/config/theme/progress_bar.rs` | ported |
| `src/config/theme/properties.rs` | `rmpc/src/config/theme/properties.rs` | Single/Consume/Partition/Crossfade/ActiveOutputs removed (`None` + warning); `Repeat` renders `RepeatMode` |
| `src/config/theme/queue_table.rs` | `rmpc/src/config/theme/queue_table.rs` | ported |
| `src/config/theme/scrollbar.rs` | `rmpc/src/config/theme/scrollbar.rs` | ported |
| `src/config/theme/style.rs` | `rmpc/src/config/theme/style.rs` | ported |
| `src/config/theme/volume_slider.rs` | `rmpc/src/config/theme/volume_slider.rs` | ported |
| `src/core/config_watcher.rs` | `rmpc/src/core/config_watcher.rs` | ported |
| `src/core/event_loop.rs` | `rmpc/src/core/event_loop.rs` | tmux/external-cmd/lyrics/ytdlp/art/IPC/sticker branches removed; IdleEvent -> BackendEvent |
| `src/core/input.rs` | `rmpc/src/core/input.rs` | ported; handles TTY EOF/BrokenPipe/EIO/EBADF as clean `UiEvent::Exit` |
| `src/core/scheduler/job.rs` | `rmpc/src/core/scheduler/job.rs` | ported |
| `src/core/scheduler/mod.rs` | `rmpc/src/core/scheduler/mod.rs` | ported |
| `src/core/scheduler/repeated_job.rs` | `rmpc/src/core/scheduler/repeated_job.rs` | ported |
| `src/core/scheduler/time_provider.rs` | `rmpc/src/core/scheduler/time_provider.rs` | ported |
| `src/ctx.rs` | `rmpc/src/ctx.rs` | MPD client -> `Backend`; stickers/partitions/lrc/ytdlp removed |
| `src/main.rs` | `rmpc/src/main.rs` | MPD connect/IPC/remote/cli_config removed; interactive shell on `Backend` (`melbad` default with `DaemonLifecycle`, `--fixture` demo) + 4-worker catalog pool |
| `src/shared/clipboard.rs` | `rmpc/src/shared/clipboard.rs` | ported |
| `src/shared/cmp.rs` | `rmpc/src/shared/cmp.rs` | ported |
| `src/shared/config_read.rs` | `rmpc/src/shared/config_read.rs` | ported |
| `src/shared/duration_format.rs` | `rmpc/src/shared/duration_format.rs` | ported |
| `src/shared/events.rs` | `rmpc/src/shared/events.rs` | Mpd* types -> crate::backend envelopes |
| `src/shared/exit_code.rs` | `rmpc/src/shared/exit_code.rs` | ported |
| `src/shared/ext.rs` | `rmpc/src/shared/ext.rs` | ported; dead `mpsc` helper removed |
| `src/shared/id.rs` | `rmpc/src/shared/id.rs` | ported |
| `src/shared/album_art.rs` | `rmpc/src/shared/album_art.rs` | `Backend::album_art` query; MPD loader/order paths removed |
| `src/shared/image.rs` | `rmpc/src/shared/image.rs` | ported |
| `src/shared/keys/action_event.rs` | `rmpc/src/shared/keys/action_event.rs` | ported |
| `src/shared/keys/actions.rs` | `rmpc/src/shared/keys/actions.rs` | ported |
| `src/shared/keys/key_resolver.rs` | `rmpc/src/shared/keys/key_resolver.rs` | ported |
| `src/shared/keys/mod.rs` | `rmpc/src/shared/keys/mod.rs` | ported |
| `src/shared/keys/trie.rs` | `rmpc/src/shared/keys/trie.rs` | ported |
| `src/shared/logging.rs` | `rmpc/src/shared/logging.rs` | ported |
| `src/shared/macros.rs` | `rmpc/src/shared/macros.rs` | ported |
| `src/shared/mouse_event.rs` | `rmpc/src/shared/mouse_event.rs` | ported |
| `src/shared/percent.rs` | `rmpc/src/shared/percent.rs` | ported |
| `src/shared/ring_vec.rs` | `rmpc/src/shared/ring_vec.rs` | ported |
| `src/shared/song_ext.rs` | `rmpc/src/shared/song_ext.rs` | ported |
| `src/shared/terminal/crossterm_backend.rs` | `rmpc/src/shared/terminal/crossterm_backend.rs` | ported |
| `src/shared/terminal/emulator.rs` | `rmpc/src/shared/terminal/emulator.rs` | ported |
| `src/shared/terminal/features.rs` | `rmpc/src/shared/terminal/features.rs` | ported |
| `src/shared/terminal/mod.rs` | `rmpc/src/shared/terminal/mod.rs` | ported |
| `src/shared/terminal/tty.rs` | `rmpc/src/shared/terminal/tty.rs` | ported |
| `src/tests/fixtures/mod.rs` | `rmpc/src/tests/fixtures/mod.rs` | ported |
| `src/tmux.rs` | `rmpc/src/shared/tmux.rs` | moved to crate root; module path `crate::tmux` |
| `src/ui/dir_or_song.rs` | `rmpc/src/ui/dir_or_song.rs` | ported; browser-unreachable helpers (`LsInfoEntryExt`, name-only ctors, `with_custom_sort`) gated to cfg(test) |
| `src/ui/dirstack/dir.rs` | `rmpc/src/ui/dirstack/dir.rs` | ported |
| `src/ui/dirstack/mod.rs` | `rmpc/src/ui/dirstack/mod.rs` | ported |
| `src/ui/dirstack/path.rs` | `rmpc/src/ui/dirstack/path.rs` | ported |
| `src/ui/dirstack/stack.rs` | `rmpc/src/ui/dirstack/stack.rs` | ported |
| `src/ui/dirstack/state.rs` | `rmpc/src/ui/dirstack/state.rs` | ported |
| `src/ui/dirstack/walk.rs` | `rmpc/src/ui/dirstack/walk.rs` | ported |
| `src/ui/input/buffer.rs` | `rmpc/src/ui/input/buffer.rs` | ported |
| `src/ui/input/buffer_id.rs` | `rmpc/src/ui/input/buffer_id.rs` | ported |
| `src/ui/input/events.rs` | `rmpc/src/ui/input/events.rs` | ported |
| `src/ui/input/manager.rs` | `rmpc/src/ui/input/manager.rs` | ported |
| `src/ui/input/mod.rs` | `rmpc/src/ui/input/mod.rs` | ported |
| `src/ui/mod.rs` | `rmpc/src/ui/mod.rs` | full `Ui`; no-Apple-equivalent actions removed; `ToggleRepeat` cycles `RepeatMode`; 4b pane event/query routing |
| `src/ui/modals/confirm_modal.rs` | `rmpc/src/ui/modals/confirm_modal.rs` | `QueryResult` rename |
| `src/ui/modals/info_list_modal.rs` | `rmpc/src/ui/modals/info_list_modal.rs` | `crate::model` types |
| `src/ui/modals/info_modal.rs` | `rmpc/src/ui/modals/info_modal.rs` | `QueryResult` rename |
| `src/ui/modals/input_modal.rs` | `rmpc/src/ui/modals/input_modal.rs` | `crate::model` types |
| `src/ui/modals/keybinds.rs` | `rmpc/src/ui/modals/keybinds.rs` | `QueryResult` rename |
| `src/ui/modals/menu/list_section.rs` | `rmpc/src/ui/modals/menu/list_section.rs` | `crate::model` types |
| `src/ui/modals/menu/mod.rs` | `rmpc/src/ui/modals/menu/mod.rs` | sticker/server-playlist/multi/input sections dropped; `add_to_playlist_or_show_modal` adapted to editable library playlists |
| `src/ui/modals/menu/modal.rs` | `rmpc/src/ui/modals/menu/modal.rs` | `QueryResult` rename; single-click menu confirm + outside-click dismiss |
| `src/ui/modals/menu/select_section.rs` | `rmpc/src/ui/modals/menu/select_section.rs` | `crate::model` types |
| `src/ui/modals/mod.rs` | `rmpc/src/ui/modals/mod.rs` | module list drops add_random/decoders/downloads/outputs |
| `src/ui/image/block.rs` | `rmpc/src/ui/image/block.rs` | `ansi_colours` dep replaced with local rgb->ansi256 lookup; pre-encoded ANSI `Arc<[u8]>` on image worker with run-color elision |
| `src/ui/image/facade.rs` | `rmpc/src/ui/image/facade.rs` | ueberzug backend excluded; caches last encoded artwork for instant tab/modal redraw |
| `src/ui/image/iterm2.rs` | `rmpc/src/ui/image/iterm2.rs` | `shared::tmux` -> `crate::tmux`; `Arc<str>` payload |
| `src/ui/image/kitty.rs` | `rmpc/src/ui/image/kitty.rs` | `shared::tmux` -> `crate::tmux`; `Arc` payload |
| `src/ui/image/mod.rs` | `rmpc/src/ui/image/mod.rs` | ueberzug module excluded; `clear_area` resets SGR before fill and flushes cursor restore |
| `src/ui/image/sixel.rs` | `rmpc/src/ui/image/sixel.rs` | `shared::tmux` -> `crate::tmux`; 6-row band-packed Sixel encoder with fast RLE and `Arc<[u8]>` zero-copy display |
| `src/ui/panes/album_art.rs` | `rmpc/src/ui/panes/album_art.rs` | `Backend::album_art` source; `UiEvent::Displayed` arm dropped (no tmux emitter) |
| `src/ui/panes/lyrics.rs` | `rmpc/src/ui/panes/lyrics.rs` | `Lrc` -> `model::Lyrics` (Apple synced lyrics), backend query instead of lrc index |
| `src/ui/browser.rs` | `rmpc/src/ui/browser.rs` | `Client` -> `dyn Backend`; `Enqueue::Song/Album/Playlist`, `Delete::{Playlist,PlaylistItems}`; rename/sticker/external removed; trait widened to `pub(crate)` for tests |
| `src/ui/modals/select_modal.rs` | `rmpc/src/ui/modals/select_modal.rs` | `crate::model` types |
| `src/ui/panes/empty.rs` | `rmpc/src/ui/panes/empty.rs` | ported |
| `src/ui/panes/header.rs` | `rmpc/src/ui/panes/header.rs` | ported |
| `src/ui/panes/mod.rs` | `rmpc/src/ui/panes/mod.rs` | `Panes`/`PaneContainer` + Artists/Albums/Playlists/Search/RecentlyPlayed wiring; unported types -> EmptyPane (warn once) |
| `src/ui/panes/playlists.rs` | `rmpc/src/ui/panes/playlists.rs` | library playlists via `library_playlists`/`playlist_songs`; rename/reorder/cover actions removed |
| `src/ui/panes/progress_bar.rs` | `rmpc/src/ui/panes/progress_bar.rs` | ported |
| `src/ui/panes/recently_played.rs` | `rmpc/src/ui/panes/recently_played.rs` | sticker play counts -> `Backend::recently_played` history; `StickerPaneSort` dropped |
| `src/ui/panes/search/inputs.rs` | `rmpc/src/ui/panes/search/inputs.rs` | multi-field MPD filter form -> one query box + Catalog/Library scope + kind selectors |
| `src/ui/panes/search/mod.rs` | `rmpc/src/ui/panes/search/mod.rs` | same shape kept (inputs column + results + preview); album/artist/playlist rows drill into songs |
| `src/ui/panes/property.rs` | `rmpc/src/ui/panes/property.rs` | ported |
| `src/ui/panes/queue.rs` | `rmpc/src/ui/panes/queue.rs` | `Rate`->`ToggleFavorite`, `Save`->library playlists, removed actions dropped; moves/sorts via `swap_in_queue` |
| `src/ui/panes/queue_header.rs` | `rmpc/src/ui/panes/queue_header.rs` | MPD command-list sort -> per-swap `Backend::swap_in_queue`; sticker column sorts empty |
| `src/ui/panes/tabs.rs` | `rmpc/src/ui/panes/tabs.rs` | ported |
| `src/ui/panes/tag_browser.rs` | `rmpc/src/ui/panes/tag_browser.rs` | MPD tag listing -> `library_artists`/`library_albums`/`album_songs`; powers Artists (artist->albums->songs) and Albums (album->songs) |
| `src/ui/panes/volume.rs` | `rmpc/src/ui/panes/volume.rs` | ported |
| `src/ui/song_ext.rs` | `rmpc/src/ui/song_ext.rs` | sticker preview/as_line/matches paths resolve via `default` |
| `src/ui/tab_screen.rs` | `rmpc/src/ui/tab_screen.rs` | ported |
| `src/ui/widgets/button.rs` | `rmpc/src/ui/widgets/button.rs` | ported |
| `src/ui/widgets/header.rs` | `rmpc/src/ui/widgets/header.rs` | ported |
| `src/ui/widgets/input.rs` | `rmpc/src/ui/widgets/input.rs` | ported |
| `src/ui/widgets/browser.rs` | `rmpc/src/ui/widgets/browser.rs` | ported |
| `src/ui/widgets/mod.rs` | `rmpc/src/ui/widgets/mod.rs` | ported |
| `src/ui/widgets/progress_bar.rs` | `rmpc/src/ui/widgets/progress_bar.rs` | ported |
| `src/ui/widgets/scan_status.rs` | `rmpc/src/ui/widgets/scan_status.rs` | ported |
| `src/ui/widgets/scrolling_line.rs` | `rmpc/src/ui/widgets/scrolling_line.rs` | ported |
| `src/ui/widgets/tabs.rs` | `rmpc/src/ui/widgets/tabs.rs` | ported; keeps upstream MIT header |
| `src/ui/widgets/virtualized_table.rs` | `rmpc/src/ui/widgets/virtualized_table.rs` | ported |
| `src/ui/widgets/volume.rs` | `rmpc/src/ui/widgets/volume.rs` | ported |

## Melba-side files (new code, no upstream counterpart)

- `src/model.rs` — MPD-shaped client-state types the ported panes read
  (`MetadataTag`, `Song`, `Status`, `QueuePosition`, `ValueChange`, `Tag`,
  `Filter`, `BackendEvent`, `Dir`/`Playlist`/`LsInfoEntry`, …); replaces
  `rmpc_mpd::commands::*`.
- `src/backend/mod.rs` — `Backend` trait + `BackendQuery`/`BackendCommand`/
  `QueryResult`/`PreviewGroup` envelopes; replaces `rmpc_mpd::MpdClient` and
  `rmpc/src/shared/mpd_query.rs`.
- `src/backend/fixture.rs` — synthetic fixture backend (slice 2 demo data).
- `src/backend/melbad.rs` — blocking D-Bus client of the running melbad
  (`org.mpris.MediaPlayer2.melba` Player interface + `melba:*` metadata +
  `Melba*` queue verbs); slice 3's real playback backend, extended in
  slice 4 to delegate Apple Music calls to a shared `musickit::MusicKit`.
- `src/backend/catalog.rs` — the Apple Music half of the `Backend` surface,
  shared by `Melbad` and the 4-worker `CatalogLane` pool (`RwLock` TTL cache,
  queue metadata batch hydration, and shared `~/.cache/melba/art/` +
  `accounts/` disk cache via `melba-core`).
- `src/musickit/` (`mod.rs`, `map.rs`, `ttml.rs`) — synchronous Apple Music
  (MusicKit) client on ureq sharing core helpers/TTML/storefront validation
  from `crates/melba-core`, with auto-storefront detection (`/v1/me/storefront`)
  and single-flight token/storefront initialization.
- `src/tests/melbad_backend.rs` — private `dbus-daemon` + fake
  `org.mpris.MediaPlayer2.melba` service the melbad backend tests run
  against.
- `src/tests/musickit_fake.rs` — loopback HTTP fake (`TcpListener` on
  `127.0.0.1:0`) driving the real `MusicKit` client in tests.
- `src/tests/musickit.rs`, `src/tests/lanes.rs` — MusicKit wire/mapping and
  lane-routing tests.
- `src/tests/musickit_live.rs` — ignored read-only live smoke against the
  real Apple Music session (`MELBA_TUI_LIVE=1`).
- `src/shared/env.rs`, `src/shared/paths.rs`, `src/shared/version.rs` — local
  reimplementation of the `rmpc_shared` env/path/version helpers we actually
  use (`rmpc-shared` is excluded scope).
- `src/tests/render_smoke.rs` — headless layout/tab render smoke test.
- `src/tests/provenance.rs` — guard test keeping this ledger in sync with
  file headers.
- `src/tests/snapshots.rs` + `src/tests/snapshots/*.txt` — deterministic
  full-`Ui` render snapshots (invented data).
- `src/tests/no_network.rs` — source guard against accidental socket/HTTP use.
- `src/config/warnings.rs` — config-compat warning sink: removed
  action/property/pane names are recorded during file->runtime conversion and
  logged once each by the loaders.
- `src/tests/apple_music.rs` — Apple Music capability-matrix checks (config
  compat warnings, default surface guard, repeat cycle, favorites, playlists).
- `src/core/backend_thread.rs` — player backend thread + 4-worker catalog
  pool replacing upstream `core/client.rs` (replace_id coalescing on the
  player lane + `Backend::take_events` drain).
- `src/core/image_worker.rs` — image decode/resize/encode worker thread with
  queued-request coalescing; replaces upstream `core/work.rs` (whose
  yt-dlp/lrc/MPD-command arms are excluded scope).
- `src/tests/lyrics_and_art.rs` — lyrics/album-art behavior tests (line
  boundaries, render modes, query replace, encoders, worker roundtrip,
  stale-image ordering, artists config).
- `src/ui/panes/home.rs` — Home pane (`Liked Songs`, `Recently played`,
  `Made for you`, `Your top artists`) on the ported `BrowserPane`/`DirStack`;
  top artists drill into the catalog artist page (`Top songs`/`Albums`/`Similar artists`).
- `src/tests/home_and_favorites.rs` — tranche-4d behavior tests: favorite
  map population/optimism/stale-answer ordering, Home sections + drill,
  catalog artist page, playlist duplicate strategies + Ask modal.
- `tests/pty_smoke.py` — PTY smoke test (not wired into CI).
- `src/lib.rs`, `src/shared/mod.rs`, `src/config/mod.rs`
  module wiring, `assets/synthetic_art.png` (generated placeholder art
  replacing upstream `assets/default.jpg`).
