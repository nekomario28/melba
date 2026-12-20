<p align="center">
  <img width="1000" src="docs/assets/melba-album.png" alt="Melba full window: album view, track list, sidebar and player controls (demo library)" />
  <br/><sub>Actual app capture · full demo window</sub>
</p>

<h1 align="center">melba</h1>
<p align="center"><strong>A native Apple Music client for Linux.</strong></p>
<p align="center">
  <a href="https://github.com/nekomario28/melba/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/nekomario28/melba/actions/workflows/ci.yml/badge.svg?branch=main" /></a>
  <a href="https://github.com/nekomario28/melba/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/nekomario28/melba?label=release" /></a>
  <a href="README.ja.md">日本語</a>
</p>

Melba is an unofficial, Rust-based Apple Music desktop player (`melba`) paired with its own playback daemon (`melbad`), plus an optional terminal UI (`melba-tui`). It provides a native egui UI with catalog search, library and playlists, queue, synced lyrics, MPRIS media controls, 16 languages, and signed portable updates without an Electron shell.

## Install

Linux `x86_64` and `aarch64` are supported. **Recommended on any Linux with glibc 2.35+** (Debian 12+, Ubuntu 22.04+, Fedora 43+, current Arch/CachyOS): install the prebuilt, publisher-signed release without Git or Rust. Older glibc systems must build from source; NixOS has a separate paired Nix package:

```sh
curl -fsSL https://raw.githubusercontent.com/nekomario28/melba/main/packaging/install-release.sh | sh
```

The installer verifies the publisher signature and SHA-256 checksum, installs both `melba` and `melbad` with a desktop entry and `~/.local/bin` links, and offers optional ALAC setup with `[Y/n]` (default: enable) on an interactive terminal. Missing Linux runtime libraries are installed through the distro package manager where supported; `sudo` may prompt for authorization. It needs `curl`, `openssl`, `tar` and `sha256sum` already present and only provisions libraries on systems with `apt-get`, `dnf` or `pacman`; [what it does not cover](docs/installation.md#what-the-one-command-installer-does-not-cover) lists the rest, including the CDM that subscription playback still needs. ALAC can be added later without rebuilding; see the [single-command instructions](docs/installation.md#enable-alac-lossless). Use `--no-alac` to skip or `--with-alac` to explicitly opt in when non-interactive (see [options](docs/installation.md)).

**On Nix/NixOS**, use the reproducible [paired Nix package](docs/installation.md#nix-and-nixos), which includes both the GUI and daemon; do not pipe the generic Linux installer into NixOS. **For developers and distributions with older glibc**, build from source (the installer can provision missing Rust/build dependencies):

```sh
git clone https://github.com/nekomario28/melba.git
cd melba
sh packaging/install.sh
melba
```

`packaging/install.sh` installs `melba`, `melbad`, and `melba-tui` under `~/.local/opt/melba`, links them in `~/.local/bin`, and adds a desktop entry. Both `melba` and `melba-tui` automatically start `melbad` on demand, share a single daemon when open together, and stop it cleanly once the last frontend exits (run `melba-tui --fixture` for offline demo data). See [Installation](docs/installation.md) for packaging options, alternate roots (Melba never bundles the wrapper, rootfs, or account credentials).

## First play

[First-play guide and troubleshooting](docs/first-run.md): sign in, start with AAC 256 and shared audio, then verify a catalog track plays **past 30 seconds**. A 30-second preview is not successful subscription playback. If it does not work, run `melbad doctor` (or `~/.local/opt/melba/melbad doctor` on a default portable install) to check the session, CDM and output; never post private tokens or logs.

## Enable ALAC (lossless)

ALAC requires a separately supplied decrypt service with its own terms. Select **Y** during interactive installation or use the [one-command setup](docs/installation.md#enable-alac-lossless) at any later time. Current releases can provision missing staging tools on supported distributions when ALAC is added later. This optional third-party runtime is not needed to install Melba itself. No Git clone, Rust or Cargo is needed for the prebuilt path. The independently maintained [wrapper bootstrap](https://github.com/nekomario28/melba-wrapper-bootstrap) remains an alternative for people who want to inspect and run its scripts separately.

Sign in through Melba's GUI and play an ALAC track. The managed service starts on demand; no separate CLI password or manual token copying is needed. Staging does **not** guarantee ALAC playback, and source losslessness differs from bit-perfect output. Review the [full guide](docs/installation.md#enable-alac-lossless) and external runtime security notes.

## Play music

Launch `melba`, choose **Sign in with Apple Music**, and pick an output device in Settings or with `melbad setup`. Full catalog tracks require a paid subscription and a valid session; previews do not.

- **AAC-256 (default):** uses a Widevine CDM already installed on the machine.
- **ALAC / lossless (optional):** requires a separately installed service; see [Enable ALAC](#enable-alac-lossless).
- **Output:** direct ALSA (`hw:X,Y`) or shared system audio (`default` / PipeWire / PulseAudio).
- **Diagnostics:** `melbad doctor` checks token validity, CDM, wrapper reachability, and audio output.

Lossless source audio and bit-perfect **output** are separate properties. Sign-in details: [Authentication](docs/authentication.md). Service modes: [Wrapper control](docs/wrapper.md).

## Bit-perfect

`default`, PipeWire, and PulseAudio are shared outputs and are never labeled bit-perfect. Only a direct `hw:` open whose granted rate, channel count, and valid sample bits match the source reports `BITPERFECT`.

```sh
melbad probe --json
melbad play fixtures/96k-24bit.flac --device hw:0,0 --require-bitperfect --verify
```

Replace `hw:0,0` with your device. Verdict rules, caveats, and receipt format are in [Audio and playback](docs/audio.md). If you use the OS mixer instead, [Shared output (PipeWire) and HDMI receivers](docs/audio.md#shared-output-pipewire-and-hdmi-receivers) covers pass-through conditions (single stream, rate switching without resampling, 100% volume) and the WirePlumber start-delay fix for HDMI receivers that clip the start of a track on sample-rate changes.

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
