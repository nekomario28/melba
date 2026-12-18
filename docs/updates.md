# Signed releases and updates

[README](../README.md) · [Installation](installation.md) · [Roadmap](roadmap.md)

The GUI's **Check for updates** action (Settings → About and the app menu) checks the latest GitHub release. A source tag being newer does not make it installable: installation needs suitable signed binary assets and a supported **portable** layout.

## Release download counts and CI

GitHub Release asset `download_count` reports requests, **not unique users**.
It includes package installations, GUI updates, GitHub Actions and other
automated clients. Melba does not transmit background installation or playback
telemetry to distinguish them. Do not report the raw figure as active users.

Routine PR/main CI builds and tests the source without downloading Melba's
published Release. The portable ABI workflow builds candidate archives and
passes them between jobs through GitHub Actions artifacts; these are not public
Release asset downloads. Signed published-release installations remain in the
manual release workflow, the installer-change/weekly distro smoke, and the
Nix-package-change/weekly pinned Nix smoke. These still affect Release asset
counts; the workflow logs allow estimating that known automated portion,
but cannot recover an exact unique-human count. Use opt-in tester feedback and
reported successful full-track playback instead for adoption evidence.

## Supported layout and update behaviour

The GUI updater requires `melba-portable.txt` beside the executable. The default `packaging/install.sh` installation puts this marker with `melba` and `melbad` in `~/.local/opt/melba`; an ordinary `cargo install` under `~/.cargo` does not, and cannot update through the GUI. Distribution packages and source installations should use their own upgrade procedure.

Current GUI release archives include the companion `melbad`, and the update helper replaces the pair together. If the new GUI fails to start, the helper restores the previous pair. A missing package, bad signature or failed startup is not reported as a successful update. The standalone installer also stages the pair and checks for matching versions.

## Signature boundary

The updater accepts release downloads only with a valid `checksums.txt.sig`: an Ed25519 signature over `checksums.txt` verified against publisher public keys shipped with the application. A GitHub checksum file alone does **not** provide independent publisher authentication. The default verification key is in `crates/melba/assets/update-public-key.hex` and cannot safely be removed without changing the trust model.

The published key is a verification trust anchor; it does not itself prove who controls the corresponding private key. Before releasing, the publisher must confirm provenance/control, keep the private signing key outside the repository with restricted permissions, and test a real signed archive against the key shipped in the app.

With `MELBA_SIGNING_KEY` set to the publisher's private key file, the signing operation is:

```sh
openssl pkeyutl -sign -rawin -inkey "$MELBA_SIGNING_KEY" -in checksums.txt -out checksums.txt.sig
```

Do not commit the private key or treat a signing receipt as a full legal or security audit.

## Preparing and publishing a new signed Release

The fully CI-validated v0.3.13 release preparation is at
[PR #33](https://github.com/nekomario28/melba/pull/33). The `portable-baseline`
workflow builds x86_64 and aarch64 on Ubuntu 22.04 (glibc 2.35), then tests
the **actual unsigned candidates** in eight supported Linux containers.
These are **not** public trusted Release assets until signed.

After the source version update is merged into `main`, the repository maintainer
must register the **existing** Ed25519 private publisher key in GitHub
**Settings → Secrets and variables → Actions**, as the repository secret
`MELBA_SIGNING_KEY_PEM` (or a secret with that name in the protected
`release` environment). Use the complete PEM private-key content, never a
newly generated key: already-installed clients trust the pinned public key.

To register the PEM from a private local file without printing it to a shell
history or placing it in the repository, the maintainer can use:

```sh
gh secret set MELBA_SIGNING_KEY_PEM < /secure/path/to/existing-publisher-key.pem
```

Once the secret exists, go to **Actions → Publish signed portable Release →
Run workflow**, select **main**, enter `0.3.13`, and check the explicit
publication confirmation. Alternatively:

```sh
gh workflow run release-publish.yml --ref main \
  -f version=0.3.13 -F confirm_publish=true
```

The workflow rejects existing tags, mismatched source versions, a missing or
incorrect private key, missing or malformed release assets, failed ABI tests,
or any failed distro smoke. Only after all gates succeed will it create a public
Release with both binaries for x86_64 and aarch64, the four archive SHA-256
entries, the existing publisher's Ed25519 signature, and public key files.
After publishing it downloads those assets and verifies them again. The
`release` environment can be configured with required reviewers in
GitHub's environment protection settings for an additional approval gate.

The published-release compatibility table is refreshed only after the release
is publicly visible and the workflow's `install-release.sh` jobs have installed
that signed release in real Debian, Ubuntu, Fedora and Arch containers. `crates/melba/nix/paired-release.nix` now pins the
**v0.4.4** `melba` archive hashes; the fetch is a plain HTTPS fetch of the
signed release asset, so a Nix build still depends on GitHub availability.

## Published releases and tested paths

Signed **v0.4.4** release assets are the current ones for `x86_64` and `aarch64`, from the same source tag, with a detached signed checksum manifest. v0.3.13 through v0.4.4 are built against a **glibc 2.35** baseline (v0.3.12 and older required 2.43), so Debian 12/13, Ubuntu 22.04/24.04, Fedora 43/44 and current Arch/CachyOS can run the published binaries; see [Installation](installation.md#distro-compatibility-of-the-published-v044-release) for what was actually executed on each. The arm64 binary is build-verified on a native arm64 GitHub runner but not run-verified on arm64 hardware. The native SDK presentation bridge is x86_64-only; arm64 uses browser sign-in. The optional decrypt wrapper/rootfs remains architecture-specific and user-supplied.

The stable 0.4.0 release promotes the accepted alpha playback controls and Settings layout, plus the queue-end and desktop skip-control fixes. See the [release notes](releases/v0.4.0.md) and [release rationale](../specs/done/release-0.4.0/README.md) for its verification scope, including live-account checks that were not repeated. The 0.4.1 patch release registers the Apple Music URL schemes on signed-release installs and carries routine dependency updates; see the [release notes](releases/v0.4.1.md). The 0.4.2 patch release aligns `AudioQuality::HiRes` serialization between the GUI and `melbad` (`"hi-res"` with a `"hi_res"` alias) and keeps the stream-quality test off the user's real config; see the [release notes](releases/v0.4.2.md). The 0.4.3 patch release parses bare-second TTML timestamps, resolves saved albums and followed artists through catalog IDs with full pagination and cross-page deduplication, loads artist discography views per filter, keeps MusicKit HTTP errors separate from offline states with typed errors, and clears open RustSec advisories; see the [release notes](releases/v0.4.3.md). The 0.4.4 patch release wires Apple Music playlist editability and deletion, completes Favorites and `/me/ratings` synchronization across songs, albums, artists, and playlists, restores track navigation links and similar artists, auto-detects the signed-in account's storefront, fixes Liked Songs quick-tile playback and library reachability, and updates unsound/yanked dependencies; see the [release notes](releases/v0.4.4.md). Its verification scope is the release workflow's own jobs: paired builds for both architectures, candidate and published-installer smoke tests in Debian, Ubuntu, Fedora and Arch containers.

## Commit authorship rewrite (2026-11-10)

One squash-merged commit (`#38`, the sign-in shim fix carried from `#36`) was
attributed to this repository's owner instead of the contributor. Its history was
rewritten on 2026-11-10 so the commit names `Brian Kanya
<6502571+kanya-approve@users.noreply.github.com>` as author, keeps the original
committer, and carries `Co-authored-by: Yuu <206304251+nekomario28@users.noreply.github.com>`.

Everything after it was replayed, so **every commit from that point on has a new
SHA** while the trees are identical. Tags and release assets were not touched —
they still point at the commits they were published from, which means `v0.3.26`
is not an ancestor of `main` even though its code is byte-identical to `main`'s
at that point. Old SHAs quoted in issues and pull requests remain reachable.

The v0.3.5 and older portable archives contain `NOTICE.md` and the project licences but predate the complete notice-packaging fix: they do not contain `SPOTIFAST-LICENSE` or the generated third-party bundles. v0.3.6 archives carry them. Do not treat an older archive as a complete binary notice set.

For per-release details across `v0.3.13` through `v0.4.4`, see the individual release notes in [`docs/releases/`](releases/). Key compatibility milestones before `v0.4.0`: `v0.3.6` shipped the complete binary notice set, `v0.3.7` added explicit busy-`hw:` device takeover via `org.freedesktop.ReserveDevice1.RequestRelease`, `v0.3.8` switched manual update checks to the in-place update dialog (deferring restart while playing), `v0.3.9` switched the ALSA buffer to time-based sizing, `v0.3.12` isolated test state and regenerated the gettext catalogs, and `v0.3.13` lowered the portable release baseline to glibc 2.35 with distro runtime provisioning.

The following cases were recorded on **2026-10-26**, **2026-10-27** and **2026-10-28**:

- The portable GUI v0.3.2 → v0.3.3 update was driven end to end through the GUI and restarted into v0.3.3.
- A portable v0.3.5 installation checked, downloaded and installed signed v0.3.6 through the GUI. The receipt read “Updated to 0.3.6”, both binaries reported 0.3.6, and the downloaded archive matched the signed checksum manifest.
- The v0.3.5 paired-update path moved a portable v0.3.5 installation to a test build labelled v0.3.6 with both binaries; that test release was removed afterwards.
- A deliberately broken v0.3.7 **test** release caused both executables to be restored to v0.3.6; the receipt read “Update failed; restored the previous app”.

The GUI update replaces the executables. The v0.3.6 archive carries the complete notice set, but an existing v0.3.5 installation that predates it should be reinstalled from the current source or a fresh portable archive if the local `share/licenses` tree is required.

These are path-specific tests, not a guarantee for every distro, signing setup or device. The earlier Cargo-root install is not GUI-updatable.

## Key rotation

`crates/melba/src/updates.rs` retains additional verification keys under `additional_publisher_keys`. v0.3.2 adopted publisher key `1e47…` while temporarily retaining `e44c…` for old signatures. v0.3.1 and older do not recognize the newer signing key and require a manual/package update before relying on newly signed releases. The old key's private half is unavailable, so an old-key-signed transition release cannot be generated.

This transition is a compatibility constraint, not evidence that all older versions can update automatically. See the [current releases](https://github.com/nekomario28/melba/releases), [Roadmap](roadmap.md) and [PUBLICATION.md](../PUBLICATION.md).
