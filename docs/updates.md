# Signed releases and updates

[README](../README.md) · [Installation](installation.md) · [Roadmap](roadmap.md)

**Check for updates** (Settings → About and the app menu) checks the latest
GitHub Release. A newer Git tag is not installable by itself: in-app updates
require signed binary assets and a **portable** installation (`melba-portable.txt`
beside `melba` and `melbad`, created by `install-release.sh` and
`packaging/install.sh`). Ordinary `cargo install`, Arch, and Nix installations
upgrade through their own package managers.

## Paired update and signature model

- Release archives bundle matching `melba`, `melbad`, and `melba-tui` binaries.
  The update helper replaces the bundled executables together and restores the
  previous installation if startup verification fails.
- Downloads are accepted only with a valid Ed25519 signature
  (`checksums.txt.sig`) over `checksums.txt`, verified against the pinned
  publisher key in `crates/melba/assets/update-public-key.hex` (and any active
  key-rotation entry in `crates/melba/src/updates.rs`; see
  [SECURITY.md](../SECURITY.md#if-the-release-signing-key-is-exposed)). Signing
  is performed only in CI by `ci/prepare_signed_release.sh`.

## Publishing a new signed Release

1. Run `python3 ci/release.py bump X.Y.Z` to bump `Cargo.toml`,
   `crates/melba/Cargo.toml`, `crates/melba-tui/Cargo.toml`, all three
   `Cargo.lock` files, `packaging/PKGBUILD`, and `packaging/.SRCINFO` together
   and scaffold `docs/releases/vX.Y.Z.md`. Fill in the release notes honestly,
   run `./ci/verify-all.sh`, and merge to `main` with green CI.
2. Ensure the existing Ed25519 private key is stored in GitHub Actions secret
   `MELBA_SIGNING_KEY_PEM` (never rotate without a planned key transition —
   installed clients trust the pinned public key):
   ```sh
   gh secret set MELBA_SIGNING_KEY_PEM < /secure/path/to/existing-publisher-key.pem
   ```
3. Run **Actions → Publish signed portable Release** on `main` (or via CLI):
   ```sh
   gh workflow run release-publish.yml --ref main \
     -f version=X.Y.Z -F confirm_publish=true
   ```

The workflow rejects existing tags, version mismatches, invalid keys, failed
glibc-2.35 ABI checks, or failed container smoke tests. After publishing it
re-downloads and re-verifies the public assets. Only after those checks pass,
run `python3 ci/release.py pin X.Y.Z` to verify the published signature and
archive bytes and update `crates/melba/nix/paired-release.nix` and
`packaging/aur-bin/{PKGBUILD,.SRCINFO}` together (update the matrix in
[Installation](installation.md#distro-compatibility-of-published-releases)
only when the tested distro set changes).

## Release history and compatibility notes

- **Current signed release:** see
  [GitHub Releases](https://github.com/nekomario28/melba/releases/latest)
  (`x86_64` and `aarch64`, glibc 2.35+ baseline; bundles `melba`, `melbad`, and
  `melba-tui`; arm64 is build-verified on a native arm64 runner, not
  run-verified on physical arm64 hardware). Current `v0.5.x` and `v0.4.x`
  release notes live in [`docs/releases/`](releases/); older `v0.3.x` and
  pre-release notes remain on
  [GitHub Releases](https://github.com/nekomario28/melba/releases).
- **Legacy constraints:** `v0.3.12` and older required glibc 2.43; `v0.3.5` and
  older predated the complete generated third-party notice bundle; `v0.3.1` and
  older predate the current publisher key (`1e47…`) and require a manual
  reinstall.
- **2026-11-10 commit authorship rewrite:** Squash-merged `#38` was reattributed
  to its contributor (`Brian Kanya`) and subsequent commits were replayed with
  new SHAs (identical trees). Earlier release tags (e.g. `v0.3.26`) were left
  untouched, so they are not ancestors of `main`.

## Download counts and CI

GitHub Release `download_count` counts requests, not unique humans — it includes
manual release verification, weekly distro/Nix smoke workflows, and automated
clients. Melba sends no telemetry. Routine PR/main CI uses Actions artifacts
rather than public Release assets.

See [Releases](https://github.com/nekomario28/melba/releases),
[Roadmap](roadmap.md), and [PUBLICATION.md](../PUBLICATION.md).
