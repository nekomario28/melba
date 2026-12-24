# AGENTS.md — Melba entry point

Start here when navigating or changing this repository. Product policy lives in
[CONTRIBUTING.md](CONTRIBUTING.md); user guides live in [README.md](README.md)
and [`docs/`](docs/installation.md).

## Map (three independent Cargo workspaces)

| Path | Owns | Read first |
|---|---|---|
| `src/`, `crates/melba-core/`, `crates/melba-auth/`, `crates/melba-cdm/` | `melbad` playback/MPRIS daemon, ALSA/PipeWire output, MusicKit auth, shared zero-dep `melba-core` | [docs/audio.md](docs/audio.md), [docs/authentication.md](docs/authentication.md) |
| `crates/melba/` | Native egui desktop frontend (`melba`, own `Cargo.lock`) | [crates/melba/README.md](crates/melba/README.md), [crates/melba/PACKAGING.md](crates/melba/PACKAGING.md) |
| `crates/melba-tui/` | Optional rmpc-derived Ratatui terminal UI (`melba-tui`, own `Cargo.lock`) | [crates/melba-tui/README.md](crates/melba-tui/README.md), [crates/melba-tui/PROVENANCE.md](crates/melba-tui/PROVENANCE.md) |
| `packaging/`, `ci/` | Installers, Arch `PKGBUILD`, portable packager, license collector, CI gates & models | [docs/installation.md](docs/installation.md), [NOTICE.md](NOTICE.md), [PUBLICATION.md](PUBLICATION.md) |
| `specs/`, `docs/` | Active/archived specs, user docs, release notes, open release-readiness items | [specs/README.md](specs/README.md), [docs/development.md](docs/development.md), [docs/roadmap.md](docs/roadmap.md) |

## Non-negotiable boundaries

- **Native Apple Music on `melbad` only.** No web-app replacement, telemetry,
  hosted backend, alternate audio sources, or DRM circumvention. Do not bundle
  Widevine, Apple/Android libraries, or ALAC wrapper runtimes.
- **No unsolicited scope or GUI settings.** Keep patches focused; new GUI
  settings require maintainer approval in an issue first
  ([CONTRIBUTING.md](CONTRIBUTING.md#settings)).
- **Secrets & state.** Settings/state stay backward-compatible and atomically
  written. Never log credentials, tokens, or auth responses; never touch live
  user state from tests.

## Crate invariants

- **Daemon (`src/`)**: recover every `.lock()` via `into_inner()` (`lock.poison`);
  resolve XDG paths via `config::xdg_dir` (`xdg.cwd-relative`); keep MPRIS /
  daemon API changes synced with `ci/models/*.py` (`gx.drift`).
- **Desktop (`crates/melba`)**: `ui/` draws and emits `Action`s; apply them in
  `app.rs`. Keep network/disk/playback off the UI thread (`fastframe_file`
  panics in debug if violated). Keep `windows-check` compiling, keep forked
  `crmne/egui` + `crmne/winit` pins moving together, pass logical text to
  `crate::bidi`, and let `eframe` handle Wayland frame pacing.
- **TUI (`crates/melba-tui`)**: attach to `melbad` over D-Bus/MPRIS and share
  `melba_core::FrontendLease` lifecycle coordination with `melba` and `melbad`,
  keep transport on `Lane::Player` and MusicKit/cache work on `Lane::Catalog`,
  and keep BSD-3-Clause headers synced with `crates/melba-tui/PROVENANCE.md`.
- **Dependencies & notices**: prefer existing crates.io deps; update
  `packaging/licenses/supplements.json` if `packaging/licenses.py` requires it.

## Verification

Run `./ci/verify-all.sh` (or the per-workspace checks below for every workspace
you touch) before pushing:

```sh
./ci/verify-all.sh
```

Individual commands if targeting a single workspace:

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
- Prefer `melba` CLI/IPC and `melbad now`; do not inject desktop mouse/keyboard
  events unless asked. A changed title is not playback proof—check negotiated
  format and advancing position.
- Never put build output or large scratch files in `/tmp`, and never commit
  review screenshots/recordings (attach them to PR descriptions instead).

## Branches

Keep `main` linear: use focused topic branches and squash-merge PRs with
contributor credit ([CONTRIBUTING.md](CONTRIBUTING.md#pull-requests)). Never
create merge commits. Local edits do not authorize `git push`, PR creation,
merges, tags, or releases. Rewriting published history requires explicit
approval and `--force-with-lease`.

- External comments: read/check is not permission to post or edit; keep replies
  short and edit your previous maintainer comment rather than double-posting.
- User-visible UI redesigns require explicit visual approval with before/after
  captures in the PR description.

## Releases

Melba publishes paired, Ed25519-signed Linux archives through
[.github/workflows/release-publish.yml](.github/workflows/release-publish.yml)
and [docs/updates.md](docs/updates.md) — never a manual tag-and-release
shortcut. [PUBLICATION.md](PUBLICATION.md) separates source exports from
binary releases.

- Publication requires explicit authorization for the current request and green
  exact-head checks on `main`. Preserve the publisher key and historical tags.
- Use `python3 ci/release.py bump X.Y.Z` to bump `Cargo.toml`,
  `crates/melba/Cargo.toml`, `crates/melba-tui/Cargo.toml`, their lockfiles,
  and `packaging/PKGBUILD` (`.SRCINFO`) together and scaffold
  `docs/releases/vX.Y.Z.md` (stating verification limits honestly). After
  `release-publish.yml` publishes `vX.Y.Z`, run `python3 ci/release.py pin X.Y.Z`
  to verify the published signature/bytes and update Nix and AUR hashes together.
