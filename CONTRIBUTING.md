# Contributing to Melba

Melba is a native Apple Music client for Linux consisting of the `melbad`
playback daemon (`src/`), shared `melba-core` crate (`crates/melba-core`),
native egui desktop app (`crates/melba`), and optional Ratatui terminal UI
(`crates/melba-tui`). Changes should improve the native experience without
replacing it with a web frontend, fallback audio services, or another backend
beside `melbad`. The daemon has an existing sign-in-only webview; that is not
the application UI or playback engine.

## Before opening an issue

Search open and closed issues first. For a bug, include the log and the exact
steps to reproduce it. Reports without enough information to investigate may be
closed.

For a feature, explain the user problem. Discuss large changes in an issue
before writing code. Existing code does not guarantee that a feature fits the
project.

Some boundaries are deliberate:

- Playback requires an Apple Music subscription. `melbad` decodes AAC-256
  through the Widevine CDM already installed on the machine, and ALAC lossless
  through a decrypt service the user supplies and configures (see
  [audio and playback](docs/audio.md)). Proposals that bypass Apple Music's DRM
  or impersonate another client are out of scope.
- Apple Music tracks must come from Apple Music. Substituting audio from
  YouTube, Piped, `yt-dlp`, or another catalogue is out of scope.
- Keep the application UI native. Do not expand the sign-in-only webview into a
  browser or playback frontend, add telemetry, or introduce a Melba-operated
  service.

Apple's MusicKit and `/v1/me` library API define what a client can do; playlist
rename, reorder, and cover upload are not available to web-origin tokens, for
example, and the clients surface that honestly rather than silently ignoring
the action.

Duplicate, out-of-scope, or incomplete issues may be closed with a short
explanation.

A bug can be closed once its fix is on `main` and the relevant checks pass,
with the commit and release status stated. Reporter confirmation is welcome but
is not required for closure. Reopen the issue if it persists after updating.

## Design principles

1. **Native and fast.** Startup time, idle work, memory use, and binary size
   are product features. Keep UI threads free of network and disk waits.
2. **Focused.** Prefer a complete, coherent workflow over a collection of
   settings, modes, and speculative features.
3. **Honest integrations.** Use Apple's MusicKit endpoints and the `melbad`
   daemon for what they support. Do not scrape, impersonate capabilities,
   bypass technical protections, or silently replace one service with another.
4. **Small dependency surface.** Reuse the standard library and existing crates
   where practical. A new dependency needs a concrete benefit worth its build
   time, binary size, maintenance, and security cost.
5. **Visible failure, private data.** Errors should be actionable, rate limits
   should be respected, and credentials must never appear in logs. Network
   behaviour belongs in the documentation.

Linux is the tested platform today. `crates/melba` still carries macOS and
Windows paths behind `cfg` blocks; keep them compiling even though they are not
part of the verified surface.

## Pull requests

Keep each pull request to one change. Explain why it belongs in Melba, what
changed, and how you tested it. Avoid unrelated formatting, refactors,
generated prose, and large mechanical rewrites.

`main` is the default branch and has a linear history. Pull requests are
squash-merged into focused commits with contributor credit; merge commits are
not accepted. Use fast-forward-only pulls and rebase unpublished local commits
when needed. Do not rewrite published history without explicit maintainer
approval.

The same rules apply to hand-written and AI-assisted changes. The author must
understand every line and answer review comments with specific reasoning.

Code changes should include tests for behaviour that can regress. UI changes
should include before/after screenshots or a short recording in the pull
request, not in the repository, and should use demo mode where possible.
User-visible behaviour, settings, files, or network access must be documented
in the same pull request.

### Dependencies

Prefer crates.io and preserve the upstream revisions already pinned in
`Cargo.toml`. The `crmne/egui`, `crmne/winit`, and `crmne/fastframe` sources
belong to the upstream desktop author, not to the `nekomario28` maintainer of
this repository. The checked-in `vendor/fastframe-update` is an existing local
path dependency with provenance; do not replace or remove it without approval.

Adding or changing a Git source, patch, fork, or vendored dependency requires
explicit maintainer approval. Send reusable fixes upstream where appropriate
and retain their attribution and licenses.

### Settings

Do not add a setting (a new field in `Settings`, a toggle, a slider, or an
option in the Settings view) without the maintainer's approval in the issue
first. The answer is usually no: prefer a good default that serves everyone, or
a keyboard shortcut or command for the people who want something else.

### Visual reviews

Review evidence lives in the pull request, never in the repository. Attach
captures and recordings to the pull request description, or to a comment when
you update them. Do not commit screenshots, comparison pages, or recordings
under `docs/assets/` or anywhere else. Only images the project itself uses,
such as an icon or documentation figure, belong in the repository.

### Checks

Run the same checks CI runs before submitting:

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

`--all-features` on `crates/melba` builds the `demo` feature, which carries
much of the GUI coverage; keep it green too. `./ci/check.sh` fail-closes on the
real contract gates (imports, scan, transport, TUI checks, licenses, MPRIS
serve/control) and skips only what the host lacks.

Translation changes: the catalogs under `crates/melba/assets/i18n/` are
compiled at build time; `cargo test --manifest-path crates/melba/Cargo.toml --test localization`
asserts every catalog covers the template and keeps named placeholders.

Credential-handling changes must never log tokens or proxy passwords. The
`music-user-token` itself is captured and stored by `melbad`.

When changing `crates/melba/Cargo.lock` or `crates/melba/flake.nix`, also
verify `nix build ./crates/melba#default` on a Nix host when available.

By contributing, you agree that your contribution is licensed under the
applicable license for the component you modify (MIT OR Apache-2.0 for daemon
and shared code; MIT for `crates/melba` and `crates/melba-tui`). See
[NOTICE.md](NOTICE.md).
