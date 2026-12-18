# Melba agent guide

Follow [CONTRIBUTING.md](CONTRIBUTING.md) for product and contribution policy.
These instructions add implementation constraints for coding agents working
across this repository.

## Repository layout

Three independent Cargo workspaces (each with its own `Cargo.lock` and pinned
`rust-toolchain.toml`, kept in sync with `crates/melba/mise.toml` by
`test_desktop_toolchains_match_the_release_pin`):

- Root (`Cargo.toml`, `src/`, `crates/melba-core/`, `crates/melba-auth/`,
  `crates/melba-cdm/`):
  - `src/` — `melbad` playback daemon (ALSA/PipeWire output, Symphonia
    decoding, MPRIS/D-Bus control, Apple Music auth & MusicKit session).
  - `crates/melba-core/` — zero-dependency shared library (TTML synced lyrics
    parser, storefront normalization, Apple Music URI/artwork helpers, shared
    `~/.cache/melba/` cache paths) used by `melbad`, `melba`, and `melba-tui`.
  - `crates/melba-auth/`, `crates/melba-cdm/` — auth prompt helpers and
    Widevine CDM bridge for `melbad`.
- `crates/melba/` — native egui desktop frontend (`melba`).
- `crates/melba-tui/` — optional rmpc-derived Ratatui terminal frontend
  (`melba-tui`); see [crates/melba-tui/README.md](crates/melba-tui/README.md).

Supporting directories:

- `packaging/` — installers (`install.sh`, `install-release.sh`), portable
  packager (`package-portable.sh`), Arch `PKGBUILD`, and source-backed
  third-party notice collector (`packaging/licenses.py`).
- `ci/` — contract gates (`ci/check.sh`, `ci/licenses.sh`, `ci/test_*.py`,
  `ci/models/`).
- `docs/` — user and developer guides (`installation.md`, `audio.md`,
  `updates.md`, `development.md`, `security.md`, `environment.md`,
  `releases/`).
- `specs/` — active design plans (`specs/README.md`, `specs/melba-tui/plan.md`,
  `specs/unified-signin.md`) and archived completed specs under `specs/done/`.

## Product boundaries

- Keep Melba a native Apple Music client on `melbad`. Do not replace `melba` or
  `melba-tui` with a web app, add telemetry, a hosted backend, or alternate
  audio sources. The daemon's sign-in-only webview is not a general browser or
  playback frontend.
- Playback capabilities come from `melbad` (local files, `preview:`, `stream:`
  AAC via `melba-cdm`, `stream:` ALAC via a user-supplied wrapper; see
  [README.md](README.md) and [docs/audio.md](docs/audio.md)). Never advertise
  or implement a capability merely because an API field or enum names it, and
  never pursue DRM circumvention.
- Keep changes focused; preserve existing user behaviour unless explicitly
  changed.
- Do not add a GUI setting without maintainer approval in an issue first;
  prefer a good default, shortcut, or command ([CONTRIBUTING.md](CONTRIBUTING.md#settings)).

## Architecture

### Daemon (`src/` + `crates/melba-core`)
- Every `.lock()` in `src/` must recover via `into_inner()`, never `.unwrap()`
  (enforced by `lock.poison` in `ci/check.sh`).
- Resolve XDG paths through `config::xdg_dir` (`Option`), never cwd-relative
  fallbacks (enforced by `xdg.cwd-relative` in `ci/check.sh`).
- Keep D-Bus/MPRIS methods and `ApiRequest`/`ApiResponse` variants in sync with
  `ci/models/mpris.py`, `ci/models/deps.py`, and `ci/models/daemon_api.py`
  (enforced by `gx.drift`).

### Desktop GUI (`crates/melba`)
- `crates/melba/src/ui/` draws views and emits `Action`s; apply actions after
  drawing in `crates/melba/src/app.rs`. Never mutate app state inside a
  borrowed view.
- Keep network, disk, and playback work off the UI thread (`backend.rs`,
  `daemon_worker.rs`, `fastframe_file::Writer`; `fastframe_file` panics on UI
  thread writes in debug builds).
- Keep platform integrations behind target-specific modules or `cfg` blocks so
  Linux and Windows targets stay compiling (`windows-check` in CI).
- Preserve the pinned `crmne/egui`, `crmne/winit`, `crmne/fastframe` revisions
  and `vendor/fastframe-update` path dependency; move forked `egui`/`winit`
  crates together, and do not add forks or vendor new code without approval.
- On Wayland, `eframe` paces frames via compositor frame callbacks; do not add
  a custom vsync decision. Pass logical text to `crate::bidi` rather than
  reordering strings before layout.
- Read `crates/melba/src/daemon_worker.rs` and `crates/melba/src/mk.rs` before
  changing auth, MusicKit requests, or daemon IPC, and read the queue tests in
  `crates/melba/src/app.rs` before touching the queue.

### Terminal UI (`crates/melba-tui`)
- `melba-tui` attaches to `melbad` over D-Bus/MPRIS and reads Apple Music data
  through its own MusicKit client using `melba-core` and the shared artwork
  cache (`~/.cache/melba/art/<sha1>`). It never owns a second bus name,
  autostarts `melbad`, or embeds MPD code.
- Keep `crates/melba-tui/PROVENANCE.md` and BSD-3-Clause headers on
  rmpc-derived files in sync (`provenance_ledger_matches_derived_headers`).
- Keep playback/transport on `Lane::Player` and Apple Music HTTP/cache work on
  the parallel `Lane::Catalog` pool (`ctx.catalog_then`, never `query_sync` in
  `src/ui/`) so transport and seeking stay instant.

### Shared rules
- Settings and state files must stay readable, backward compatible, and
  atomically written. Never log credentials, tokens, or authorization
  responses.
- Keep UI interactions optimistic: reflect user actions immediately and hold
  optimistic state against lagging backend snapshots so controls never flicker.
- Prefer existing dependencies and crates.io. Explain non-obvious new crates in
  `Cargo.toml`, and update pinned license supplements in
  `packaging/licenses/supplements.json` when `packaging/licenses.py` requires
  one.

## Verification

Run the checks covering every workspace you touched (note that each of the
three Cargo workspaces has its own `rustfmt`, `clippy`, and `Cargo.lock`):

```sh
cargo fmt --check
cargo fmt --check --manifest-path crates/melba/Cargo.toml
cargo fmt --check --manifest-path crates/melba-tui/Cargo.toml
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --manifest-path crates/melba/Cargo.toml --all-features --all-targets -- -D warnings
cargo clippy --locked --manifest-path crates/melba-tui/Cargo.toml --all-targets -- -D warnings
cargo test --locked
cargo test --locked --manifest-path crates/melba/Cargo.toml --all-features --lib --tests
cargo test --locked --manifest-path crates/melba-tui/Cargo.toml
MELBA_BIN=./target/debug/melbad ./ci/check.sh
```

- For `melba-tui`, also run `python3 crates/melba-tui/tests/pty_smoke.py <binary>`.
- Documentation links, EN/JA parity, and publication scope are enforced by
  `ci/test_readme_docs.py` and `ci/test_publication_scope.py` (run inside
  `./ci/check.sh`).
- Use `melba` CLI/IPC and `melbad now` for runtime verification; do not inject
  desktop mouse/keyboard events unless explicitly asked.
- A successful command or changed title is not playback proof; check the opened
  source format and advancing position. Report platform coverage honestly.
- Never put build output or large scratch files in `/tmp`. Keep review
  screenshots/recordings in the PR description or comments, never committed in
  the repository.

## Branches

The default branch is `main`; keep its history linear. Follow
[CONTRIBUTING.md](CONTRIBUTING.md#pull-requests): use a focused topic branch
and PR, squash-merging with contributor credit. Never create merge commits to
bypass linear history. A request to edit locally is not authorization to push,
create a PR, merge, tag, or publish a release. Use fast-forward-only pulls and
rebase unpublished local commits when needed; rewriting published history
requires explicit approval and `--force-with-lease`. Note that HTTPS pushes
cannot modify `.github/workflows/*.yml` unless the token carries `workflow`
scope (use SSH when workflow edits are required).

## Issue and PR communication

- Read/check is not permission to post, edit, close, or upload externally.
- Keep public replies short, direct, and written for the reporter. Never post
  two maintainer comments in a row without a reply; edit the previous comment
  instead.
- Call out any user-visible interface redesign at the top of a PR and require
  explicit visual approval with before/after captures in the PR description
  (never committed in-repo).

## Releases

Melba publishes paired, publisher-signed Linux executable archives. Follow
[docs/updates.md](docs/updates.md) and
[.github/workflows/release-publish.yml](.github/workflows/release-publish.yml),
not a manual tag-and-release shortcut. [PUBLICATION.md](PUBLICATION.md)
separates the source-export workflow from binary distribution.

- Publication requires explicit authorization for the current request. Trigger
  the signed workflow on `main` only after exact-head checks pass; preserve the
  publisher key and historical releases.
- Update both application manifests (`Cargo.toml`, `crates/melba/Cargo.toml`)
  and their lockfiles together. Leave independently versioned support crates
  alone unless their own version changes.
- Write release notes under `docs/releases/vX.Y.Z.md` matching recent stable
  releases and stating verification limits honestly.
- Advance published-install documentation and Nix hashes only after verifying
  the published archives, signature, and installer results.
