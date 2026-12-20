# melba-tui

Optional Ratatui terminal frontend for [Melba](../../README.md), derived from
[rmpc](https://github.com/mierak/rmpc) (BSD-3-Clause) and adapted for Apple
Music on the `melbad` playback daemon.

`melba-tui` coordinates with `melbad` over D-Bus/MPRIS for transport, queue,
and honest audio-path verdicts, and uses its own synchronous MusicKit client
backed by [`melba-core`](../melba-core) and the shared artwork disk cache
(`~/.cache/melba/art/<sha1>`). On launch, `melba-tui` acquires the shared
frontend lease (`$XDG_STATE_HOME/melba/frontends.lock`), attaches to an
existing `melbad` if one is already running (including one launched by `melba`
GUI), or starts `melbad serve --paused --exit-with-frontends` in the background
when absent. When `melba-tui` exits, `melbad` stays running if `melba` GUI or
another `melba-tui` session is still active, and shuts down cleanly once the
last frontend closes. It never owns a second MPRIS bus name or embeds MPD code.

## Running

```sh
melba-tui              # attach to running melbad, or auto-start it in background
melba-tui --fixture    # offline demo using built-in synthetic data
melba-tui --clean      # ignore user config and run with built-in defaults
melba-tui --config FILE --theme FILE
melba-tui debugconfig  # print the effective keybind map
```

Sign in once with `melba` or `melbad auth open` before browsing `/v1/me`
library endpoints or synced lyrics; catalog search and browsing work with the
public developer token alone. You can still run `melbad serve` manually if you
want a standalone persistent daemon that stays up after all frontends exit.

## Default keybindings

Press `?` inside `melba-tui` at any time to view the full keybind modal.

| Keys | Action |
| --- | --- |
| `1`–`6` | Switch tabs: `Queue`, `Artists`, `Albums`, `Playlists`, `Search`, `Home` |
| `Tab` / `Shift+Tab` | Next / previous tab |
| `j` / `k` / `h` / `l` (or arrow keys) | Navigate list / collapse / expand |
| `Enter` (or double-click) | Play selected track or open item |
| `P` | Play selected playlist, album, artist, or track immediately (replace queue) |
| `Ctrl+x` (or right-click) | Context menu (`Play`, `Play next`, `Add to queue`, playlists, favorite) |
| `p` / `s` | Play/Pause / Stop |
| `<` / `>` / `f` / `b` | Previous / Next / Seek forward / Seek back |
| `,` / `.` | Volume down / Volume up |
| `x` / `z` | Toggle Shuffle / Cycle Repeat (`Off` → `All` → `One`) |
| `r` | Toggle Favorite (library + rating) |
| `a` / `A` | Append selected / all to queue |
| `d` / `D` (Queue) | Delete row / Clear queue |
| `Ctrl+s s` / `Ctrl+s c` | Save selected / current track to a playlist |
| `/` / `n` / `N` | Filter list / next / previous match |
| `?` / `q` | Help modal / Quit |

## Configuration, themes, and artwork

- Config file: `$XDG_CONFIG_HOME/melba-tui/config.ron` (RON format, hot-reloaded
  on save; debug builds read `config.debug.ron`).
- Themes: `$XDG_CONFIG_HOME/melba-tui/themes/<name>.ron`.
- Album art protocols: Kitty graphics, Sixel (6-row band encoder), iTerm2
  inline images, and Unicode block fallback — auto-detected from the terminal.
- Shared state: reads `$XDG_CONFIG_HOME/melba/music-user-token` (read-only),
  shares `$XDG_CACHE_HOME/melba/dev-token` and `~/.cache/melba/art/` with
  `melba` and `melbad`.

## Build and test

```sh
cargo test --locked --manifest-path crates/melba-tui/Cargo.toml
cargo clippy --locked --manifest-path crates/melba-tui/Cargo.toml --all-targets -- -D warnings
cargo build --locked --release --manifest-path crates/melba-tui/Cargo.toml
python3 crates/melba-tui/tests/pty_smoke.py crates/melba-tui/target/release/melba-tui
```

## License and provenance

Melba-authored code in this crate is licensed under [MIT](LICENSE). Files
ported from `rmpc` retain their BSD-3-Clause terms in
[licenses/LICENSE-rmpc.txt](licenses/LICENSE-rmpc.txt) and per-file headers
tracked in [PROVENANCE.md](PROVENANCE.md). See [NOTICE.md](../../NOTICE.md) for
third-party dependency notices.
