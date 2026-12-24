#!/usr/bin/env bash
# Run the full local verification suite across all three Melba workspaces.
# Usage: ./ci/verify-all.sh
set -euo pipefail
cd "$(dirname "$0")/.."

echo "==> Checking formatting (root, desktop, tui)"
cargo fmt --check
cargo fmt --check --manifest-path crates/melba/Cargo.toml
cargo fmt --check --manifest-path crates/melba-tui/Cargo.toml

echo "==> Checking clippy (root, desktop, tui)"
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --manifest-path crates/melba/Cargo.toml --all-features --all-targets -- -D warnings
cargo clippy --locked --manifest-path crates/melba-tui/Cargo.toml --all-targets -- -D warnings

echo "==> Running Rust tests (root, desktop, tui)"
cargo test --locked
cargo test --locked --manifest-path crates/melba/Cargo.toml --all-features --lib --tests
cargo test --locked --manifest-path crates/melba-tui/Cargo.toml

echo "==> Building debug binaries for integration & PTY smoke"
cargo build --locked --bin melbad
cargo build --locked --manifest-path crates/melba-tui/Cargo.toml --bin melba-tui

echo "==> Running ci/check.sh"
MELBA_SKIP_CARGO_TEST=1 MELBA_BIN=./target/debug/melbad ./ci/check.sh

echo "==> Running melba-tui PTY smoke"
python3 crates/melba-tui/tests/pty_smoke.py ./crates/melba-tui/target/debug/melba-tui

echo "==> ALL CHECKS PASSED"
