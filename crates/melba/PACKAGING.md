# Packaging Melba

The Linux desktop product pairs `melba` with its playback/sign-in daemon
`melbad` (plus the optional `melba-tui` terminal frontend in source/Arch builds
and portable archives built with `MELBA_TUI_BIN`). Use the repository's
[installers or Arch package](../../docs/installation.md) for the complete
notice-carrying layout; a source-only Git tag is not an installable binary
package.

## Install layout and lifetime

- Install `melba` and `melbad` together: the desktop resolves a sibling `melbad`
  first, then `PATH`, starts it paused when needed, and communicates over
  MPRIS/D-Bus. Sign-in delegates to `melbad auth gui`.
- Installing does not enable a standalone login daemon. Normal window close/Quit
  stops playback unless background/tray mode is enabled
  ([desktop lifetime](../../docs/audio.md#queue-and-desktop-control)).
- `nix build ./crates/melba#melba` is GUI-only; use `./crates/melba#melba-paired`
  on NixOS. `crates/melba/contrib/omarchy/` contains optional theme integration
  assets, not staged by the default installer.

## Licenses and runtime boundaries

- This desktop crate is **MIT-only** (Spotifast ancestry); retain its
  [`LICENSE`](LICENSE) alongside the root MIT/Apache-2.0 licenses and generated
  third-party dependency bundles ([`NOTICE.md`](../../NOTICE.md)).
- Never bundle Widevine binaries, Apple/Android client libraries, or external
  decrypt runtimes in any Melba package.

## Updates and user state

- The in-app updater verifies `checksums.txt.sig` (Ed25519) against the pinned
  publisher key in `assets/update-public-key.hex`, replaces `melba` and `melbad`
  together, and restores the previous pair if the new GUI fails to start
  ([Updates](../../docs/updates.md)).
- Configuration, queue state, and credentials live under XDG directories and
  must never be packaged or touched by installer tests.
