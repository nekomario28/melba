# Roadmap and project status

Current published release: see [GitHub Releases](https://github.com/nekomario28/melba/releases/latest) and the release notes under [`docs/releases/`](releases/).

This file lists what is still open, what is blocked, and what each item is waiting on. Completed work is recorded in the git history and release notes rather than repeated here.

## Open release-readiness items

- [ ] **Authentication and first-play release gate** — full-track AAC playback past 30 seconds, saved-session restore, sign-out (`auth clear`), and rejected-token detection passed on an isolated daemon with a private credential copy ([evidence/first-play-gate-20261121.md](../evidence/first-play-gate-20261121.md)). Still open: live first sign-in (embedded/browser/native-SDK paths), verification-delivery methods Apple offers, GUI sign-out/re-login on the live install, and real token-expiry recovery. Keep diagnostic credentials and SDK state isolated from live accounts; fake peers do not establish real SDK acceptance or SMS/voice delivery.
- [ ] **DAC-side hi-res reading** — `hi-res` variant selection and 192 kHz session decoding were verified ([evidence/hires-variant-selection.md](../evidence/hires-variant-selection.md)); an external DAC-side rate reading remains open.
- [ ] **Optional ALAC wrapper provisioning** — the user-supplied decrypt route is not part of this source distribution; third-party provisioning compatibility remains untested here. See [NOTICE.md](../NOTICE.md#runtime-components-and-research-materials).
- [x] **Native-package pipeline** — signed portable archives (`x86_64` / `aarch64`), source install, Arch VCS/binary `PKGBUILD`s (and community-maintained AUR packages), pinned Nix `melba-paired`, and automated `.deb` / `.rpm` packaging (`packaging/package-native.py` + `release-publish.yml` + container install smoke) are wired.
- [~] **Linux-only runtime verification** — all runtime gates run on Linux `x86_64`. `aarch64` is build-verified on a native arm64 runner, not run-verified on arm64 hardware. Windows compiles in CI (`x86_64-pc-windows-gnu`), with no Windows runtime claims; macOS is blocked by the absent Darwin SDK/toolchain.

Keep requested quality, opened-source format, and output-path properties separate. Do not expose controls for processing the daemon does not implement, or infer bit-perfect playback from an ALAC label.

## Deferred candidates

- [ ] **Optional presentation and DSP work** — an Apple-Music-native UI redesign, EQ, loudness normalization/Sound Check, crossfade, and Atmos remain deferred candidates, not implemented capabilities. Any future DSP must be opt-in, live in `melbad` before ALSA, and report a `DSP` verdict rather than `BITPERFECT`.

## Permanent boundaries

- **Download/export stays outside Melba.** Saving full tracks is out of scope; Melba remains playback-only.
- **MIT / Apache-2.0 licensing stays intact.** Risk is managed by scope (no DRM circumvention, no bundled third-party runtimes), not by stripping licenses.
