<p align="center">
  <img width="1000" src="docs/assets/melba-album.png" alt="Melba full window: album view, track list, sidebar and player controls (demo library)" />
  <br/><sub>Actual app capture · full demo window</sub>
</p>

<h1 align="center">melba</h1>
<p align="center"><strong>Native Linux Apple Music client — Hi-Res Lossless, bit-perfect ALSA, GUI &amp; TUI.</strong></p>
<p align="center">
  <a href="https://github.com/nekomario28/melba/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/nekomario28/melba/actions/workflows/ci.yml/badge.svg?branch=main" /></a>
  <a href="https://github.com/nekomario28/melba/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/nekomario28/melba?label=release" /></a>
  <a href="README.ja.md">日本語</a>
</p>

Melba is an unofficial, Rust-based Apple Music client for Linux with no Electron shell: a native egui desktop app (`melba`), an optional Ratatui terminal UI (`melba-tui`), and a shared playback daemon (`melbad`).

## Highlights

- **Native Rust, zero Electron:** fast native egui GUI and Ratatui TUI sharing one on-demand `melbad` daemon.
- **Hi-Res Lossless & honest bit-perfect ALSA:** AAC-256 via existing browser Widevine CDM, optional ALAC lossless (up to 192 kHz / 24-bit via a user-supplied decrypt service), and direct `hw:X,Y` playback that reports `BITPERFECT` only when hardware params match the source.
- **Fast HLS playback & seeking:** O(1) fragment seeking, single-request init+first-segment streaming, and bounded next-track prefetch.
- **Full Apple Music workflow:** catalog search, library & playlists, queue, synced TTML lyrics, MPRIS media controls, and 16 languages.
- **Security & privacy:** Ed25519-signed portable releases and in-app updates, zero telemetry, and no bundled proprietary runtimes.

<p align="center">
  <img width="880" src="docs/assets/melba-tui.png" alt="melba-tui terminal UI in kitty: Kitty graphics album art, synced lyrics, queue and transport controls (offline fixture mode)" />
  <br/><sub><code>melba-tui --fixture</code> in kitty · shares <code>melbad</code> and artwork cache with the desktop GUI (<a href="crates/melba-tui/README.md">TUI guide</a>)</sub>
</p>

## Install

Linux `x86_64` and `aarch64` are supported. On **Linux with glibc 2.35+** (Debian 12+, Ubuntu 22.04+, Fedora 43+, Arch/CachyOS), install the prebuilt, publisher-signed release without Git or Rust:

```sh
curl -fsSL https://raw.githubusercontent.com/nekomario28/melba/main/packaging/install-release.sh | sh
```

The installer verifies the Ed25519 signature and SHA-256 checksum, installs `melba`, `melbad`, and `melba-tui` under `~/.local/opt/melba` with `~/.local/bin` links and a desktop entry, provisions missing runtime libraries on `apt-get`/`dnf`/`pacman`, and prompts for optional ALAC setup (`--no-alac` / `--with-alac` when non-interactive). See [Installation](docs/installation.md) for options and [limits](docs/installation.md#what-the-one-command-installer-does-not-cover).

- **Debian / Ubuntu (`.deb`) & Fedora (`.rpm`):** download the signed package from [GitHub Releases](https://github.com/nekomario28/melba/releases/latest) — see [Debian / Ubuntu and Fedora packages](docs/installation.md#debian-ubuntu-deb-and-fedora-rpm).
- **Arch Linux (AUR, community-maintained):** `yay -S melba-bin` (prebuilt) or `yay -S melba-git` (source VCS) — see [Arch Linux / AUR](docs/installation.md#arch-linux-aur-and-pkgbuild).
- **Nix / NixOS:** use the checksum-pinned [paired Nix package](docs/installation.md#nix-and-nixos) (`melba`, `melbad`, `melba-tui`).
- **Source build** (developers or glibc < 2.35):

```sh
git clone https://github.com/nekomario28/melba.git
cd melba
sh packaging/install.sh
melba
```

Both `melba` and `melba-tui` start `melbad` on demand, share one daemon while open together, and stop it once the last frontend exits (`melba-tui --fixture` runs offline demo data). In-app GUI updates work with portable installs (`install-release.sh` / `install.sh`); `.deb`, `.rpm`, AUR, and Nix installs update through their own package managers (stick to one install method per machine). Melba never bundles a decrypt service, rootfs, or account credentials.

## First play

Follow [First play on Linux](docs/first-run.md): sign in via **Sign in with Apple Music**, start on AAC-256 and shared system output, and verify a catalog track plays **past 30 seconds** (previews do not require a subscription). Run `melbad doctor` if playback fails; never share tokens or private logs.

- **AAC-256 (default):** uses an existing browser Widevine CDM on the machine.
- **ALAC / lossless (optional):** requires a separately supplied decrypt service with its own terms — opt in during install or add it later via [Enable ALAC](docs/installation.md#enable-alac-lossless) (managed service starts on demand; see [Wrapper control](docs/wrapper.md)).
- **Output:** direct ALSA (`hw:X,Y`) or shared system audio (`default` / PipeWire / PulseAudio). Lossless source audio and bit-perfect output are independent properties.
- **Auth & diagnostics:** [Authentication](docs/authentication.md) · `melbad doctor` / `melbad setup`.

## Bit-perfect

`default`, PipeWire, and PulseAudio are shared outputs and are never labeled bit-perfect. Only a direct `hw:` open whose granted rate, channel count, and valid sample bits match the source reports `BITPERFECT`.

```sh
melbad probe --json
melbad play <any-96khz-24bit-file.flac> --device hw:0,0 --require-bitperfect --verify
```

Replace `hw:0,0` with your device (source checkouts include `fixtures/96k-24bit.flac`). Verdict rules, caveats, and receipt format are in [Audio and playback](docs/audio.md). If you use the OS mixer instead, [Shared output (PipeWire) and HDMI receivers](docs/audio.md#shared-output-pipewire-and-hdmi-receivers) covers pass-through conditions (single stream, rate switching without resampling, 100% volume) and the WirePlumber start-delay fix for HDMI receivers that clip the start of a track on sample-rate changes.

## Status

Unofficial; not affiliated with or endorsed by Apple Inc. The `aarch64` release is build-verified on a native arm64 runner, not run-verified on arm64 hardware. Verify live login, track availability, output hardware, and lossless playback on your own system. See [Updating](docs/updates.md) and [Roadmap](docs/roadmap.md).

## Documentation

- [Installation](docs/installation.md) · [Audio and playback](docs/audio.md) · [Authentication](docs/authentication.md)
- [Updating](docs/updates.md) · [Integrations](docs/integrations.md) · [Development](docs/development.md)
- [Wrapper control](docs/wrapper.md) · [日本語](docs/wrapper.ja.md) · [Security and threat model](docs/security.md)
- [Environment variables](docs/environment.md) · [Security policy](SECURITY.md) · [Terminal UI (`melba-tui`)](crates/melba-tui/README.md)
- [Roadmap](docs/roadmap.md)
- [Publication scope](PUBLICATION.md) · [Third-party notices](NOTICE.md) · [Agent guide (`AGENTS.md`)](AGENTS.md) · [Specs](specs/README.md)

## Contributing and issues

Bug reports and pull requests are welcome. For bugs, include log output and reproduction steps; for feature ideas, open an issue first to discuss the workflow. Please check [`CONTRIBUTING.md`](CONTRIBUTING.md) for project principles and out-of-scope boundaries (e.g. no embedded browsers, third-party catalogues, or DRM bypasses).

## Credits and license

The desktop frontend derives from [Spotifast](https://github.com/crmne/spotifast) by Carmine Paolino; its original notice is retained in [`crates/melba/LICENSE`](crates/melba/LICENSE). The optional terminal frontend (`melba-tui`) derives from [rmpc](https://github.com/mierak/rmpc) (BSD-3-Clause, retained in [`crates/melba-tui/licenses/LICENSE-rmpc.txt`](crates/melba-tui/licenses/LICENSE-rmpc.txt)). Daemon and shared code are MIT OR Apache-2.0; the Spotifast-derived desktop crate is MIT-only. See [NOTICE.md](NOTICE.md).

Apple Music and related marks are trademarks of Apple Inc. Use of Apple's services is subject to Apple's terms. Never share account credentials, session tokens, or sign-in profiles.
