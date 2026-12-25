<p align="center">
  <img width="1000" src="docs/assets/melba-album.png" alt="Melba の全画面。アルバム、曲一覧、サイドバー、プレイヤー（デモ用ライブラリ）" />
  <br/><sub>実際のアプリ全画面 · デモ用ライブラリ</sub>
</p>

<h1 align="center">melba</h1>
<p align="center"><strong>Linux ネイティブ Apple Music クライアント — ハイレゾロスレス・bit-perfect ALSA・GUI &amp; TUI（Rust）</strong></p>
<p align="center">
  <a href="https://github.com/nekomario28/melba/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/nekomario28/melba/actions/workflows/ci.yml/badge.svg?branch=main" /></a>
  <a href="https://github.com/nekomario28/melba/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/nekomario28/melba?label=release" /></a>
</p>

[English](README.md) | **日本語**

Electron を使わない Rust 製の非公式 Apple Music クライアントです。ネイティブ egui デスクトップ GUI（`melba`）・Ratatui ターミナル UI（`melba-tui`）・共通再生デーモン（`melbad`）で構成されます。

## 主な特徴

- **Rust ネイティブ・Electron 不使用:** 軽量な egui GUI と Ratatui TUI が 1 つの `melbad` デーモンを協調共有
- **ハイレゾロスレス＆厳格な bit-perfect ALSA:** 既定の AAC-256（既存ブラウザ Widevine CDM）と任意の ALAC ロスレス（最大 192 kHz / 24-bit、別途ユーザー側復号サービス）に対応し、`hw:X,Y` 直接出力で実デバイス設定が音源と一致したときのみ `BITPERFECT` と表示
- **高速ストリーミング＆シーク:** O(1) フラグメントシーク・init＋先頭セグメント統合取得・次曲先読み
- **充実した再生体験:** カタログ検索・ライブラリ・プレイリスト・キュー・同期歌詞（TTML）・MPRIS・16 言語対応
- **安全性とプライバシー:** Ed25519 署名付きポータブル更新・テレメトリなし・プロプライエタリランタイム非同梱

<p align="center">
  <img width="880" src="docs/assets/melba-tui.png" alt="kitty 上の melba-tui: Kitty グラフィックスアートワーク・同期歌詞・キュー・トランスポート操作（オフラインデモ）" />
  <br/><sub><code>melba-tui --fixture</code>（kitty 実画面）・GUI と <code>melbad</code> やアートワークキャッシュを共有（<a href="crates/melba-tui/README.md">TUI ガイド</a>）</sub>
</p>

## インストール

Linux `x86_64` / `aarch64` 対応。**glibc 2.35 以降の環境**（Debian 12+・Ubuntu 22.04+・Fedora 43+・Arch/CachyOS など）では、Git や Rust なしで署名付き Release を導入できます：

```sh
curl -fsSL https://raw.githubusercontent.com/nekomario28/melba/main/packaging/install-release.sh | sh
```

Ed25519 署名と SHA-256 を検証し、`melba`・`melbad`・`melba-tui` を `~/.local/opt/melba` へ配置して `~/.local/bin` リンクとデスクトップエントリを作成します。不足ライブラリは `apt-get` / `dnf` / `pacman` で導入し、対話環境では任意の ALAC 導入を確認します（非対話時は `--no-alac` / `--with-alac`）。オプションや[非対応範囲](docs/installation.md#what-the-one-command-installer-does-not-cover)は [インストール詳細](docs/installation.md) を参照してください。

- **Debian / Ubuntu（`.deb`）・Fedora（`.rpm`）:** [GitHub Releases](https://github.com/nekomario28/melba/releases/latest) から署名付きパッケージを導入可能 — 詳細は [`.deb` / `.rpm` パッケージ](docs/installation.md#debian-ubuntu-deb-and-fedora-rpm)。
- **Arch Linux（AUR・コミュニティ維持）:** `yay -S melba-bin`（ビルド済み）または `yay -S melba-git`（ソース VCS） — 詳細は [Arch Linux / AUR](docs/installation.md#arch-linux-aur-and-pkgbuild)。
- **Nix / NixOS:** 署名済みアーカイブを固定した[専用 Nix パッケージ](docs/installation.md#nix-and-nixos)（`melba`・`melbad`・`melba-tui` 同梱）を使用してください。
- **ソースビルド**（開発者・glibc 2.35 未満）：

```sh
git clone https://github.com/nekomario28/melba.git
cd melba
sh packaging/install.sh
melba
```

`melba` と `melba-tui` はどちらも必要に応じて `melbad` を自動起動・共有し、最後のフロントエンド終了時に `melbad` も停止します（`melba-tui --fixture` でオフラインのデモ表示が可能）。アプリ内 GUI 自動更新はポータブル導入（`install-release.sh` / `install.sh`）で有効になり、`.deb`・`.rpm`・AUR・Nix 導入は各パッケージマネージャから更新します（同一環境では 1 系統に統一してください）。wrapper・rootfs・アカウント情報は Melba に同梱されません。

## 初回再生の確認

[初回再生とトラブルシューティング](docs/first-run.ja.md)に沿って **Sign in with Apple Music** でサインインし、AAC-256・共有出力でカタログ曲が **30 秒を超えて**再生できることを確認してください（30 秒プレビューは契約不要）。失敗時は `melbad doctor` で診断し、トークンや秘密ログは公開しないでください。

- **AAC-256（既定）:** 端末に既存の Widevine CDM を使用
- **ALAC / ロスレス（任意）:** 別途復号サービス（別条件）が必要 — 導入時に選択するか、後から [ALAC 導入手順](docs/installation.md#enable-alac-lossless) で追加（managed service は必要時に自動起動。詳細は [Wrapper の制御](docs/wrapper.ja.md)）
- **出力:** ALSA 直接出力（`hw:X,Y`）または共有システム出力（`default` / PipeWire / PulseAudio）。音源のロスレスと bit-perfect 出力は別条件です。
- **認証・診断:** [認証仕様](docs/authentication.md) · `melbad doctor` / `melbad setup`

## bit-perfect

`default` / PipeWire / PulseAudio は共有出力であり、bit-perfect とは判定しません。ソースのサンプルレート・チャンネル数・有効ビット深度に一致する `hw:` 直接オープンのみが `BITPERFECT` を返します。

```sh
melbad probe --json
melbad play <any-96khz-24bit-file.flac> --device hw:0,0 --require-bitperfect --verify
```

`hw:0,0` は実環境に合わせて置き換えてください（ソースリポジトリには検証用 `fixtures/96k-24bit.flac` を同梱しています）。判定表・注意事項・receipt 形式は [音声仕様](docs/audio.md) に記載しています。OS ミキサー（PipeWire）を使う場合の無改変パススルー条件（単独ストリーム・リサンプリングなし・音量 100%）や、サンプルレート切り替え時に HDMI AV アンプで曲頭が切れる現象の回避設定（WirePlumber `api.alsa.start-delay`）は [Shared output (PipeWire) and HDMI receivers](docs/audio.md#shared-output-pipewire-and-hdmi-receivers) を参照してください。

## 状態

Apple Inc. の非公式クライアントであり、提携・承認は受けていません。`aarch64` リリースはビルド検証済みですが、arm64 実機での動作検証は未実施です。ログイン・再生可否・出力機器・ロスレス再生は利用環境で確認してください。[更新仕様](docs/updates.md) と [ロードマップ](docs/roadmap.md) も参照してください。

## ドキュメント

- [インストール](docs/installation.md) · [音声と再生](docs/audio.md) · [認証](docs/authentication.md)
- [更新](docs/updates.md) · [外部連携](docs/integrations.md) · [開発](docs/development.md)
- [Wrapper の制御](docs/wrapper.ja.md) · [English](docs/wrapper.md) · [セキュリティと脅威モデル](docs/security.md)
- [環境変数](docs/environment.md) · [セキュリティポリシー](SECURITY.md) · [ターミナル UI (`melba-tui`)](crates/melba-tui/README.md)
- [Roadmap](docs/roadmap.md)
- [公開範囲](PUBLICATION.md) · [第三者ライセンス](NOTICE.md) · [エージェント向け入口（`AGENTS.md`）](AGENTS.md) · [設計仕様（`specs/`）](specs/README.md)

## 開発参加と Issue（Contributing）

不具合報告やプルリクエストを歓迎します。バグ報告の際はログと再現手順を添えてください。大きな機能提案は事前に Issue でご相談ください。プロジェクトの設計方針や対象外の機能（ブラウザの内蔵、Apple Music 以外の外部音源、DRM 回避などはスコープ外です）については [`CONTRIBUTING.md`](CONTRIBUTING.md) を参照してください。

## クレジット・ライセンス

デスクトップ UI は Carmine Paolino 氏の [Spotifast](https://github.com/crmne/spotifast) を基にしています（原著作権表示は [`crates/melba/LICENSE`](crates/melba/LICENSE)）。ターミナル UI（`melba-tui`）は [rmpc](https://github.com/mierak/rmpc)（BSD-3-Clause、[`crates/melba-tui/licenses/LICENSE-rmpc.txt`](crates/melba-tui/licenses/LICENSE-rmpc.txt)）を基にしています。デーモンと共通コードは **MIT または Apache-2.0**、Spotifast 由来のデスクトップ crate は **MIT のみ**です。詳しくは [NOTICE.md](NOTICE.md) を参照してください。

Apple Music などの商標は Apple Inc. に帰属します。Apple のサービス利用には同社の規約が適用されます。認証情報やトークン、サインイン用プロファイルを共有しないでください。
