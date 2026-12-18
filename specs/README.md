# Specifications and engineering contracts

[README](../README.md) · [AGENTS.md](../AGENTS.md) · [Roadmap](../docs/roadmap.md) · [Development](../docs/development.md)

This directory holds design plans and explicit boundaries for work across
`melbad`, `melba-core`, `melba`, and `melba-tui`. User-facing capability docs
live in [`docs/`](../docs/installation.md); completed plans are archived under
`specs/done/`.

## Active specs

- **[melba-tui — rmpc-derived terminal frontend](melba-tui/plan.md)** — Slices
  1–4 (`melba-core` shared crate, D-Bus/MPRIS `Melbad` backend, 4-worker
  MusicKit catalog pool, Sixel/Kitty/iTerm2/Block artwork, source & Arch
  packaging) have landed on `main`; Slice 5 tracks signed GitHub Release
  workflow inclusion.
- **[Unified sign-in](unified-signin.md)** — Scope and credential-isolation
  contract for the local managed-wrapper GUI sign-in flow.

## Completed specs (`specs/done/`)

- **[release-0.4.0](done/release-0.4.0/README.md)** — `0.4.0` release rationale
  and verification boundaries.
- **[desktop-lifecycle-update](done/desktop-lifecycle-update/plan.md)** —
  Desktop/daemon startup & close lifecycle, MPRIS forwarding, and signed paired
  updater contract.
- **[responsive-selection](done/responsive-selection/README.md)** — Direct
  queue-row selection (`MelbaPlayQueued`) and cancellable directional
  Next/Previous navigation.
- **[slices/01-bit-perfect-core](done/slices/01-bit-perfect-core.md)** —
  Original bit-perfect ALSA `hw:` core specification and verification receipt
  contract.

## Standing contracts

- **Playback and DRM boundary**: `melbad` plays local files, `preview:` (30 s
  catalog previews), `stream:` AAC-256 via a Widevine CDM already installed on
  the host (`melba-cdm`), and `stream:` ALAC via a user-supplied decrypt
  service. Melba never embeds browsers for playback, bundles proprietary
  runtimes, or pursues DRM circumvention.
- **Evidence discipline**: Hardware, audio-path (`BITPERFECT` / `PASSTHROUGH` /
  `SHARED`), and live-account claims require receipts in [`evidence/`](../evidence/README.md).
  Synthetic tests prove implementation contracts, not physical DAC output or
  live Apple sign-in acceptance.
- **Bit-perfect honesty**: Monitor/ALSA `hw_params` receipts prove samples
  reached the host sink unconverted; downstream receiver/AVR DSP and analog
  stages remain outside that claim.
- **Agent-native daemon surface**: `melbad about` (capability manifest),
  `melbad now` (JSON player state), `melbad mk search --collection` /
  `melbad mk collection` (`sone.collection/v1` JSON), and `melbad serve`
  provide machine-readable control without TTY scraping.
- **Provenance**: No binaries, Apple artifacts, or unreviewed third-party
  payloads in the repository; keep `crates/melba-tui/PROVENANCE.md` and
  `materials/README.md` accurate.
