#!/usr/bin/env bash
# One owner for license policy, source-backed notices, and both Cargo graphs.
set -euo pipefail
cd "$(dirname "$0")/.."
# The shipped release input stays the default graph set only; melba-tui is
# policy-checked in CI but is not a release input until plan slice 5.
python3 packaging/licenses.py "${1:-target/third-party}"
if [ -f crates/melba-tui/Cargo.toml ]; then
    cargo fetch --locked --offline --manifest-path crates/melba-tui/Cargo.toml >/dev/null 2>&1 \
        || cargo fetch --locked --manifest-path crates/melba-tui/Cargo.toml
    python3 packaging/licenses.py --graphs melba-tui "${2:-target/third-party-tui}"
fi
