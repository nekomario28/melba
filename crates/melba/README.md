<p align="center">
  <img src="packaging/icons/melba.svg" alt="Melba logo" width="88" height="88">
</p>

<h1 align="center">melba (Desktop GUI)</h1>

<p align="center">Native egui desktop frontend for <a href="../../README.md">Melba</a>, paired with the <code>melbad</code> playback daemon.</p>

This crate owns the Linux desktop interface written in Rust with
[egui](https://www.egui.rs) and [fastframe](https://fastframe.dev). It talks to
Apple's MusicKit API for browsing and library management, and delegates playback,
MPRIS, and sign-in to `melbad` at the repository root.

## Install and run

For normal installation (signed prebuilt binaries, source installer, Arch, or
Nix), see [docs/installation.md](../../docs/installation.md).

To preview the interface locally without an Apple Music account:

```sh
cargo run --manifest-path crates/melba/Cargo.toml --features demo -- --demo
```

## Contributing and packaging

- Contribution and agent rules: [CONTRIBUTING.md](../../CONTRIBUTING.md) · [AGENTS.md](../../AGENTS.md)
- Desktop packaging contract: [PACKAGING.md](PACKAGING.md)
- Custom themes: [docs/themes.md](docs/themes.md)
- Translations: `assets/i18n/` (workflow in [docs/development.md](../../docs/development.md#ui-localization))

## Acknowledgements and license

Melba's desktop interface began as a port of
[Spotifast](https://github.com/crmne/spotifast) by Carmine Paolino (MIT),
adapted for Apple Music. It uses [egui](https://www.egui.rs),
[fastframe](https://fastframe.dev), [Inter](https://rsms.me/inter/) (OFL), and
[Lucide](https://lucide.dev) icons (ISC).

Melba is an independent project not affiliated with Apple. Apple Music is a
trademark of Apple Inc. This crate is licensed under the [MIT License](LICENSE).
