# Installation and packaging

[README](../README.md) · [日本語](../README.ja.md) · [Updates](updates.md)

Melba ships a desktop app (`melba`), a playback daemon (`melbad`), and an
optional terminal UI (`melba-tui`). Signed portable releases, Nix
`melba-paired`, source builds, and Arch builds all install all three (`--no-tui`
skips `melba-tui` in `packaging/install.sh`); the default portable layout under
`~/.local/opt/melba` is compatible with the signed GUI updater.

## Recommended: signed prebuilt release

On Linux `x86_64` or `aarch64` with **glibc 2.35 or newer** (Debian 12+,
Ubuntu 22.04+, Fedora 43+, current Arch/CachyOS), no Rust toolchain or Git
checkout is required:

```sh
curl -fsSL https://raw.githubusercontent.com/nekomario28/melba/main/packaging/install-release.sh | sh
```

The installer verifies the Ed25519 signature (`checksums.txt.sig`) against the
embedded Melba publisher key, verifies the archive SHA-256, installs the paired
layout under `~/.local/opt/melba`, links `~/.local/bin`, and creates a desktop
entry with the signed icon. It provisions known missing runtime libraries via
`apt-get`, `dnf`, or `pacman` (`MELBA_INSTALL_AUTO_DEPS=0` disables automatic
package changes; `sudo` is requested only when needed).

- **First playback:** follow the [first-play checklist](first-run.md) and check
  prerequisites with `melbad doctor`.
- **Previous release / rollback:** install any published tag directly:
  ```sh
  sh packaging/install-release.sh --version v0.4.6
  ```

### What the one-command installer does not cover

- Requires `curl`, `openssl`, `tar`, `sha256sum`, and standard Unix tools (never
  installs those itself).
- Supports `x86_64` and `aarch64` on glibc distros with `apt-get`, `dnf`, or
  `pacman`. Older glibc (< 2.35), musl (Alpine), and immutable/image-based
  systems (Silverblue, MicroOS) are not supported by this route — build from
  source or use [Nix](#nix-and-nixos) on NixOS.
- Never bundles Widevine (AAC-256 needs a Widevine CDM already installed by a
  browser or `cdm_path`) or an ALAC decrypt service.

## Distro compatibility of published releases

Signed portable archives target **glibc 2.35+** (`melba` and `melba-tui` ≤
`GLIBC_2.35`, `melbad` ≤ `GLIBC_2.34`). CI executes unsigned candidates and the
signed installer in representative containers (launch and shared-library check
only — not Apple sign-in, desktop rendering, physical audio, or ALAC playback):

| Distro | glibc | Candidate executes | Signed installer |
| --- | --- | --- | --- |
| Debian 12 (bookworm) | 2.36 | — | Yes |
| Debian 13 (trixie) | 2.41 | Yes | — |
| Ubuntu 22.04 LTS | 2.35 | Yes | Yes |
| Ubuntu 24.04 LTS | 2.39 | — | Yes |
| Fedora 43 | 2.42 | — | Yes |
| Fedora 44 | 2.43 | Yes | — |
| Current Arch/CachyOS | 2.43+ | Yes | Yes |

## Enable ALAC (lossless)

ALAC is optional and **never bundled**. Interactive installs offer an opt-in
`[Y/n]` prompt (`--with-alac` / `--no-alac` for non-interactive use). To add it
later without rebuilding:

```sh
melbad wrapper setup
melbad wrapper status
```

`melbad wrapper setup` checks `bash`, `curl`, `unzip`, `file`, and `cc`
(provisioning missing tools on `apt-get`/`dnf`/`pacman` unless
`MELBA_INSTALL_AUTO_DEPS=0`), then runs the embedded copy of
[packaging/install-wrapper.sh](../packaging/install-wrapper.sh) compiled into
`melbad` (audit that file for the exact script `melbad` executes). To inspect
or run the standalone upstream bootstrap yourself instead:

```sh
git clone https://github.com/nekomario28/melba-wrapper-bootstrap.git
cd melba-wrapper-bootstrap
./install.sh --wrapper-only
```

Standalone upstream reference (`v1.2.3`):
https://raw.githubusercontent.com/nekomario28/melba-wrapper-bootstrap/v1.2.3/install.sh
(clone the repository for the full pinned workflow; inspect external runtime
terms in [Wrapper control](wrapper.md) before opting in).

After staging, launch `melba`, sign in via **Sign in with Apple Music**, and
play an ALAC track — the managed service starts on demand. If playback falls
back to AAC, run `melbad wrapper status` and `melbad doctor`. A lossless source
does not imply bit-perfect output (see [Audio and playback](audio.md)).

## Source install (developers)

```sh
git clone https://github.com/nekomario28/melba.git
cd melba
sh packaging/install.sh
melba
```

`packaging/install.sh` builds `melba`, `melbad`, and `melba-tui`, stages the
portable layout in `~/.local/opt/melba` with `melba-portable.txt` and generated
notices under `share/licenses/melba/`, links `~/.local/bin` (updating fish's
universal path automatically when run from fish), and installs the desktop
entry. On Arch, Debian/Ubuntu, and Fedora it installs missing OS build packages,
initializes Rust, and installs `cargo-about` unless `MELBA_INSTALL_AUTO_DEPS=0`.

```sh
sh packaging/install.sh               # portable (melba + melbad + melba-tui)
sh packaging/install.sh --no-tui      # skip optional melba-tui
sh packaging/install.sh --no-unit     # skip optional systemd user unit
sh packaging/install.sh --portable-dir DIR
sh packaging/install.sh --cargo       # Cargo-root layout (not GUI-updatable)
sh packaging/install.sh --no-alac     # skip ALAC prompt
sh packaging/install.sh --with-alac   # opt in to ALAC non-interactively
```

### Build requirements (source builds only)

- Linux `x86_64` or `aarch64`, Rust 1.98+ (`rust-toolchain.toml` pins `1.99.0`),
  Python 3.9+, and `cargo-about` 0.8.4 (`cargo install cargo-about --version 0.8.4 --locked`).
- C/C++ compiler, CMake, `pkg-config`, `xdg-utils`, and development headers for
  D-Bus, ALSA, and WebKitGTK 4.1 (`sqlite3` CLI if importing Firefox sessions):

```sh
# Debian / Ubuntu
sudo apt install build-essential cmake pkg-config libdbus-1-dev libasound2-dev libwebkit2gtk-4.1-dev xdg-utils python3
# Fedora
sudo dnf install gcc-c++ cmake pkgconf-pkg-config dbus-devel alsa-lib-devel webkit2gtk4.1-devel xdg-utils python3
# Arch
sudo pacman -S --needed base-devel cmake pkgconf dbus alsa-lib webkit2gtk-4.1 xdg-utils python
```

## Other packaging paths

### Debian / Ubuntu (`.deb`) and Fedora (`.rpm`)

Starting with releases built after `.deb`/`.rpm` packaging landed, each signed
[GitHub Release](https://github.com/nekomario28/melba/releases/latest) attaches
`melba_<version>_amd64.deb`, `melba_<version>_arm64.deb`,
`melba-<version>-1.x86_64.rpm`, and `melba-<version>-1.aarch64.rpm` covered by
the same Ed25519-signed `checksums.txt`:

```sh
# Debian 12+ / Ubuntu 22.04+
sudo apt install ./melba_<version>_amd64.deb

# Fedora 43+
sudo dnf install ./melba-<version>-1.x86_64.rpm
```

Both install `melba`, `melbad`, `melba-tui`, desktop entry, icon, the optional
systemd user unit (`/usr/lib/systemd/user/melbad.service`), and full
third-party license notices under `/usr/share/licenses/melba/`.

### Arch Linux (AUR and PKGBUILD)

Community-maintained packages are available on the AUR (see [#228](https://github.com/nekomario28/melba/issues/228)):

- **Prebuilt binary ([`melba-bin`](https://aur.archlinux.org/packages/melba-bin)):** installs the verified published GitHub Release archive without compiling Rust:
  ```sh
  yay -S melba-bin
  # or build directly from this repository:
  cd packaging/aur-bin && makepkg -si
  ```
- **VCS source build ([`melba-git`](https://aur.archlinux.org/packages/melba-git)):** builds the remote default branch and includes the optional systemd user unit:
  ```sh
  yay -S melba-git
  # or build directly from this repository:
  cd packaging && makepkg -si
  ```

Both install `melba`, `melbad`, `melba-tui`, desktop entry, icon, and full
third-party license notices under `/usr/share/licenses/<pkgname>`.

### Nix and NixOS

Do not run `install-release.sh` on NixOS. Use the checksum-pinned paired
derivation (upgraded via Nix, not the GUI updater):

```sh
nix build ./crates/melba#melba-paired
nix profile install ./crates/melba#melba-paired
```

`./crates/melba#melba` is GUI-only; `nix develop ./crates/melba` is a developer
shell. External ALAC wrappers are not tested on NixOS.

### Manual Cargo install

Not GUI-updatable; collect notices explicitly so license files stay complete:

```sh
cargo install --path . --bin melbad --locked
cargo install --path crates/melba --locked
cargo install --path crates/melba-tui --locked   # optional
./ci/licenses.sh
```

Required license files and generated notice bundles carried in release archives
are defined in [NOTICE.md](../NOTICE.md).

## Updates and proxies

Portable installs support signed GUI updates; see [Updates](updates.md). Both
`melba` and `melbad` honour standard `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY`,
and `NO_PROXY` environment variables.
