# melba-tui — rmpc-derived terminal frontend

Issue: [#103](https://github.com/nekomario28/melba/issues/103).
Upstream: `mierak/rmpc` @ `3f5bb1e5d47ad16caff0f43960a9319e0d209a58` (BSD-3-Clause).
The file-by-file triage is the issue's inventory comment (R 61 / A 67 / X 182 /
H 7 / N 1 of 318 tree files). This plan is the build contract for it; it does
not re-decide the inventory, it sequences it.

## Goal

An optional, independent terminal frontend binary `melba-tui` that preserves
rmpc's Ratatui presentation and interactions where sound, driven entirely by
Melba: playback/queue via `melbad` (D-Bus/MPRIS), catalog/library via Melba's
MusicKit integration. No MPD backend, no second media-service owner, no change
to the egui app or `melbad` audio paths.

## Crate boundary

`crates/melba-tui/` is a standalone package with its own `[workspace]` table
and `Cargo.lock`, mirroring `crates/melba` — the daemon workspace
(`melbad`, `melba-cdm`, `melba-auth`) is untouched.

```
crates/melba-tui/
  Cargo.toml           # package melba-tui, own workspace
  LICENSE              # MIT text + "Portions ported from rmpc (BSD-3-Clause)"
  licenses/LICENSE-rmpc.txt  # verbatim upstream BSD-3 (the N file)
  PROVENANCE.md        # per-file port ledger: upstream path@sha -> local path
  src/
    main.rs            # entry, terminal bootstrap, --fixture mode
    model.rs           # Song, Status, State, Playlist, QueuePosition, ...
    backend/mod.rs     # trait Backend + BackendClient { Fixture, Melbad(later) }
    backend/fixture.rs # synthetic fixture backend (slice 2)
    ctx.rs             # adapted Ctx: config, status, queue, channels, keys
    config/            # ported rmpc config/theme/keys/tab system (R + A)
    core/              # event_loop, work, scheduler, input, config_watcher
    shared/            # events, keys, utils, terminal, image protocols
    ui/                # mod (subset Panes), panes, modals, widgets, dirstack
```

### Backend boundary (the A adaptation)

rmpc couples panes to `rmpc_mpd::client::Client` through `ctx.query()` /
`ctx.command()` callbacks and the `MpdQueryResult` enum. melba-tui keeps those
call shapes and replaces the target:

- `trait Backend` — the synchronous client the client-request thread owns:
  `status()`, `queue()`, `current_song()`, transport ops, and the data reads
  panes need. `Fixture` implements it from synthetic data (slice 2); `Melbad`
  implements it over D-Bus/MPRIS + `melbad`'s own IPC (slice 3).
- `MpdQuery`/`MpdCommand`/`MpdQueryResult`/`MpdQuerySync` become
  `BackendQuery`/`BackendCommand`/`QueryResult`/`BackendQuerySync` whose
  callbacks take `&mut dyn Backend`.
- `IdleEvent` (MPD server push) becomes `BackendEvent` — `Fixture` emits a
  synthetic ticker; `Melbad` maps D-Bus property signals (slice 3).
- `Song`/`Status`/`State` move to `model.rs` with the same field shapes panes
  read (`metadata` map, `duration`, `file`→track id/uri, `state`, `volume`,
  `elapsed`/`duration`, queue position) so ported render code stays near-verbatim.

### Excluded on import (per inventory, restated so the port has one doc)

MPD transport/auth/db/partition/mount/output/decoder/sticker code, `rmpc-mpd`,
`rmpc-shared`, `rmpcd` + Lua, `yt-dlp`, remote IPC socket (`shared/ipc/*`),
local lyrics engine (`shared/lrc/*` — Melba owns lyrics; the lyrics *pane* is
kept, backed by Melba later), MPD CLI verbs, `assets/default.jpg`,
`assets/preview.png` (image rights unverified — synthetic art only),
`ui/image/ueberzug.rs`, cava config/pane, logs pane (H — upstream diagnostics
pane tied to its own log plumbing; may return later).

## Slices

1. **(done in issue)** Inventory + triage + license gates.
2. **`melba-tui` on synthetic fixtures.** No `melbad` dependency; the fixture
   backend owns all state so panes render, keys work, modals pop, and the
   terminal restores — all verifiable headless. Staged:
   - 2.1 — crate + notices + ported leaf infra (shared utils, terminal,
     scheduler, input, theme types) + model/backend/ctx/events/config;
     compiles, unit-tested where upstream ships tests in the ported files.
   - 2.2 — UI shell: header, progress bar, volume, queue, tabs, empty pane,
     property, queue header, modals (confirm/info/input/select/keybinds +
     menu), widgets, dirstack, tab screen, adapted `ui/mod`; `melba-tui
     --fixture` runs an interactive demo; TestBackend snapshots pin the layout.
   - 2.3 — remaining panes on fixtures: album art (synthetic image, all
     protocols), browser (three-column), search, playlists, tag browser,
     recently played, lyrics; album-art facade minus ueberzug.
3. **`Melbad` backend.** D-Bus transport/queue/status, event → signal mapping,
   connect/lost-connection/reconnect flows, `melbad`-not-running state,
   honest verdict display. Does not own a second bus name or player.
4. **MusicKit reads.** Search/library/playlist/lyrics where Melba's API
   actually supports the operation — a shared read-only boundary, factored
   out of the GUI only where warranted.
5. **Audit + release.** packaging/licenses.py third graph (registered and
   regenerating real bundles as of tranche 1; `about.toml` policy passes on
   the melba-tui graph as measured). The melba-tui bundle is generated and
   policy-checked in CI via `--graphs melba-tui` but is not part of the
   release inputs until this slice + BSD/MIT-tabs notices in the bundle,
   synthetic-data screenshots, PTY/restore/resize/leak/resource evidence,
   gates rerun; only then any packaging/release inclusion.

## Tranche ledger (slice 2 execution)

Local commits, unpublished until the slice-2 gates below all pass.

| Tranche | Plan step | State | Content |
| --- | --- | --- | --- |
| 1 | 2.1a | landed `de22a02`, `0f5af7a` | config/theme engine, shared leaf utils, terminal, model/backend spine, license tooling |
| 2 | 2.1b | landed `4613cc9` | events, ctx, input buffers, keys/resolver, scheduler, input/config_watcher, logging, clipboard, config_read |
| 3a | 2.2 | landed `7aa9e26` | render substrate: widgets (minus browser), `dir_or_song`, `ui/song_ext`, dirstack, `panes/mod` (Pane trait, property formatting, subset `Panes`/`PaneContainer`), empty/header/progress_bar/volume/tabs/property/queue_header panes, `tab_screen` |
| 3b | 2.2 | landed `2fb498c` | interaction shell: modals (confirm/info/input/select/keybinds/info_list/menu), queue pane, full `Ui`, `core/event_loop`, Melba-side backend thread, interactive `main.rs`, TestBackend snapshots, PTY smoke, ledger guard |
| 4a | 2.3 | landed `08980b1` | Apple Music alignment of what has landed: drop MPD-only surface, remap favorite/playlist/repeat to Apple Music semantics, Apple-Music-shaped `Backend` + fixture (see capability matrix) |
| 4b | 2.3 | landed `58324b1` | browser widget + `ui/browser`; Artists and Albums (library) via tag browser, Playlists (library: open, play, remove songs, delete), Search (one query, catalog or library scope, kind filter), Recently Played (Apple history, not stickers); one coherent invented fixture library |
| 4c | 2.3 | landed `bd2432c` | Lyrics (Melba-side synced-lyrics type, no `shared/lrc`), album art + image facade (kitty/sixel/iterm2/block, no ueberzug) + Melba-side image worker |
| 4d | 2.3 | landed `c5197bc` | Apple Music features rmpc lacks: Favorite column/property for song lists, Home pane mirroring the GUI home (Liked Songs, Made for You, Recently Played, Your Top Songs, Your Top Artists, Recommended for You), catalog artist page (top songs + albums) from Search, add-to-playlist duplicate check through the upstream `duplicates_strategy` |
| S3a | 3 | landed | `Melbad` backend: playback/queue/status over `org.mpris.MediaPlayer2.melba`, connection states, quality/verdict property; tests against a fake service on a private bus |
| S3b | 3 | landed | evidence against a real `melbad serve` from this tree on a private bus (private PipeWire with only a null sink, temp HOME/XDG, generated WAV files, `unshare -rn`; ignored test `melbad_e2e`); default backend becomes `melbad` |
| — | 4 | after 3 | MusicKit read boundary |
| — | 5 | last | audit, notices, evidence, release inclusion |

### Apple Music capability matrix (directive 2026-11-21)

Rule: melba-tui exposes only what Apple Music offers, and offers what Apple
Music has, as far as Melba actually implements it. "Melba implements it"
means the GUI's API worker answers it (`crates/melba/src/daemon_worker.rs`,
`crates/melba/src/mk.rs`) or `melbad` accepts it (`src/player.rs` `Cmd`); an
API field or enum name alone is not a capability (`crates/melba/AGENTS.md`).

| Area | rmpc surface | Decision | Melba ground truth |
| --- | --- | --- | --- |
| Transport | play/pause/stop/next/prev/seek/volume | keep | `Cmd::{Play,Pause,Stop,Next,Prev,Seek}`, MPRIS volume |
| Shuffle | random | keep as Shuffle | `Cmd::Shuffle` |
| Repeat | repeat + single combos | remap: one cycle Off → All → One | `Cmd::SetLoop(0/1/2)` |
| Consume, crossfade, single-as-option | toggles, header flags | remove | no daemon command |
| Queue | add, play next, play row, move, clear, delete row | keep; delete row needs a slice-3 daemon path (`LoadQueue` rewrite or a new command) | `Cmd::{Enqueue,PlayQueued,Reorder,Clear,LoadQueue}` |
| Library browse | directories, album artists, artists, albums, custom tag `Browser` | keep Artists, Albums; remove Directories (filesystem), Album Artists (Apple has no such view) and the custom tag `Browser` pane (Apple has no tag listing) | `FollowedArtists` (`/library/artists`), `SavedAlbums`, `SavedTracks` |
| Playlists | MPD stored playlists | remap to library playlists: open, play, add tracks, remove tracks, create, delete; no rename, reorder or cover (Apple rejects, `daemon_worker.rs` UpdatePlaylist/ReorderPlaylist) | `MyPlaylists`, `PlaylistItems`, `AddToPlaylist`, `RemoveFromPlaylist`, `CreatePlaylist`, `playlist_delete`, `CheckPlaylistDuplicates` |
| Search | MPD find/search | remap to catalog + library search | `Search` |
| Rating / like / stickers | numeric rating, like stickers | remap to one Favorite toggle (library add + love, as the GUI heart does) | `SetSaved`, `Contains`, `FavoritesPlaylist` |
| Recently played | sticker play counts | remap to Apple history | `RecentlyPlayed` |
| Lyrics | local .lrc | remap to Apple synced lyrics with LRCLIB fallback | `mk.lyrics`, `crates/melba/src/lyrics.rs` |
| Album art | MPD readpicture/albumart | remap to Apple artwork URLs | `mk.artwork_bytes` |
| Outputs, decoders, partitions, DB update/rescan, add-random, downloads, yt-dlp, external commands | modals/actions | remove | no Apple Music equivalent; external commands also a #103 security exclusion |
| Related artists | (none) | do not add | worker answers an empty list |
| Made for You, recommendations, top songs/artists, liked songs, artist page | (none in rmpc) | add in 4d (Home pane mirrors `crates/melba/src/ui/home.rs` sections) | `MadeForYou`, `Recommendations`, `TopTracks`, `TopArtists`, `SavedTracks`, `ArtistTopTracks`, `ArtistAlbums` |
| Add/remove library without love | (none) | not separate: Melba's heart is library add + love in one (`mk.rs` save/unsave), so Favorite covers it | `SetSaved` |
| Playlist duplicate check | `duplicates_strategy` | remap to Apple check before add | `CheckPlaylistDuplicates` |

Removed surface stays out of default keybinds, keybind help, menus,
headers, theme defaults and pane types. rmpc config files that still name a
removed action, status property or pane keep loading instead of failing the
whole file: actions and properties are dropped, a removed pane renders as
`EmptyPane` (keeps the split geometry), each with one config warning at load.

Decisions fixed for tranches 3–4:

- Pane types whose port has not landed resolve to `EmptyPane` (logged once),
  so the upstream default tab layout loads and renders without panicking.
- (Superseded by the matrix above in 4a.) Tranche 3 routed actions without a
  Melba equivalent to a `status_warn` "not available in melba-tui" helper.
- `core/command.rs` (external process execution) and `core/work.rs`
  (yt-dlp/lrc worker) stay out per the #103 security reduction. Tranche 3
  keeps the `WorkRequest` receiver alive without a worker; tranche 4 adds a
  Melba-side image worker for album art only.
- The client thread is Melba-side code (`core/backend_thread.rs`); upstream
  `core/client.rs` is excluded. Backend push events come from
  `Backend::take_events()` drained after each request and on a tick.
- tmux hooks, IPC socket, lyrics watcher stay unwired.
- CI TUI clippy moves to `-D warnings` once lib dead-code warnings reach
  zero (expected at the end of tranche 4).

### Slice 3 decisions (2026-11-21)

Ground truth is the daemon's D-Bus surface (`src/player.rs` `serve`) and the
GUI worker that already drives it (`crates/melba/src/daemon_worker.rs`).
`melba-tui` is one more client of that service; it never owns the bus name,
never starts or stops `melbad`, and changes nothing in the daemon.

- Reads: one `Properties.GetAll` per poll (at most every 500 ms, on the
  backend thread). The queue is `melba:queue`/`titles`/`artists`/`artUrls`
  with `melba:idx` and `melba:nextIndices`; album and duration are known only
  for the current track (`xesam:album`, `mpris:length`), so other rows carry
  no duration and the queue total counts only what is known.
- Events: snapshot diffs map to `Player` (state, track id), `Playlist`
  (queue rows), `Options` (shuffle, loop) and `Mixer` (volume).
- Transport: `Play`/`Pause`/`PlayPause`/`Stop`/`Next`/`Previous`; absolute
  seek `SetPosition(trackid, us)`, relative seek `Seek(us)`; `Volume`,
  `Shuffle`, `LoopStatus` properties. Playing a row: `MelbaPlayQueued(row,
  uri)` takes `row` as a position in the upcoming plan (`melba:nextIndices`,
  `queued_position` in `src/player.rs`), not a queue index, so an upcoming
  row goes through it (stale rows are refused); any other row (played, or
  outside the plan) goes through `MelbaGoTo(index)`.
- The daemon applies every queue method on its playback thread after the
  D-Bus call returns. Commands stay ordered, but a read right after a call
  can predate it, so each length-changing edit waits (bounded) until a
  snapshot shows the expected length before the next one is computed.
  Queue entries are normalized with the daemon's `track_uri` (bare paths
  become `file://`), so a row can be sent back to the daemon as is.
- Queue: append `MelbaEnqueue`; positioned add = append then
  `MelbaQueueReorder(last, target)`; move = `MelbaQueueReorder`; swap = two
  reorders; clear = `MelbaQueueEmpty` (falls back to `Stop` +
  `MelbaQueueClear` when the daemon does not introspect it).
- Row delete has no daemon verb, and the GUI's answer is clear-and-re-add.
  Stopped: `MelbaLoadQueue(remaining, adjusted idx, 0, false)`, exact.
  Playing or paused: `MelbaQueueClear` (keeps the playing song) then
  `MelbaEnqueue(upcoming minus deleted)`, so the song keeps playing; rows
  above it are dropped as a consequence. Deleting the playing row while
  playing or paused is refused with a warning (Next skips it).
- No daemon or session bus: an empty stopped status, one warning per
  transition ("melbad is not running"), reconnect on later polls, commands
  fail with that message. No autostart of `melbad`.
- Library, search, playlists, favorites, lyrics and remote artwork wait for
  slice 4. Until then they fail with one `Unavailable` warning per kind per
  session (later ones only at debug level), never with empty lists that
  would read as "you have none". `file://` artwork (daemon cover cache) is
  read locally.
- Quality: the GUI's `StreamQuality::label` text plus `sink · verdict`,
  shown only when a label exists; the daemon's verdict word is shown as-is,
  never upgraded.

## License and provenance mechanics (every code PR)

- Every ported file keeps a header line naming its upstream path and the pin
  SHA; `licenses/LICENSE-rmpc.txt` is verbatim BSD-3-Clause (mierak, 2024).
- `ui/widgets/tabs.rs` additionally carries its upstream MIT header
  (Florian Dehau 2016–2022, Ratatui Developers 2023) — it is a fork of
  Ratatui's Tabs.
- `PROVENANCE.md` is the ledger; CI can diff it against `git ls-files` under
  `crates/melba-tui/src` so an unledgered port cannot slip in.
- New third-party crates get reviewed against `packaging/licenses/about.toml`
  policy (BSD/MIT/Apache/Unicode family only — rmpc's own tree is MIT-heavy
  anyway). No git dep, no new source outside crates.io without approval.
- Nothing rmpc-derived is committed before these mechanics are in the same
  changeset; release-artifact inclusion additionally waits on the third
  `licenses.py` graph regenerating real bundles.

## Slice-2 verification gates

- `cargo build -p melba-tui` (its own lock), `cargo fmt --check`, `cargo
  clippy` clean at the crate's lint level, `cargo test`.
- Ported upstream unit tests still run where they exist in imported files
  (trie, duration_format, geometry, key parsing, sort modes...).
- Headless snapshot tests: render the fixture shell on ratatui `TestBackend`,
  compare to committed expected buffers (synthetic data only).
- PTY smoke: spawn `melba-tui --fixture`, drive a few keys, assert alternate
  screen + exit restores the terminal; small-terminal render doesn't panic.
- No network access in slice 2: fixture backend must not open sockets
  (assert in test).
- Existing daemon/GUI gates unaffected — `ci/check.sh` stays green.

## Honest-scope notes

- Slice 2 proves presentation + interaction only. `SHARED`/`BITPERFECT`
  verdicts, real album art, lyrics content and queue mutations wait for
  slices 3–4 and get labeled evidence then.
- The queue pane is the largest single port (1.4k lines, deep MPD coupling):
  MPD-only affordances (stickers, server playlist save/load, add-random,
  DB-wide add) are adapted out now and re-added only where Melba supports an
  equivalent.
