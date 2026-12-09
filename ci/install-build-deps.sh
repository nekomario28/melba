#!/usr/bin/env bash
# Single source of truth for Debian/Ubuntu CI build dependencies.
# Usage: ci/install-build-deps.sh [extra-apt-package ...]
set -euo pipefail

cd "$(dirname "$0")/.."
bash ci/apt-transfers.sh

run_root() {
    if [ "$(id -u)" -eq 0 ]; then
        "$@"
    else
        sudo "$@"
    fi
}

if [ -n "${APT_CACHE_DIR:-}" ]; then
    run_root mkdir -p /var/cache/apt/archives
    run_root cp -a "$APT_CACHE_DIR/." /var/cache/apt/archives/ 2>/dev/null || true
fi

install_once() {
    run_root env DEBIAN_FRONTEND=noninteractive apt-get update
    run_root env DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        build-essential \
        cmake \
        pkg-config \
        libasound2-dev \
        libdbus-1-dev \
        libgtk-3-dev \
        libwebkit2gtk-4.1-dev \
        libayatana-appindicator3-dev \
        libxdo-dev \
        libsoup-3.0-dev \
        libjavascriptcoregtk-4.1-dev \
        "$@"
}

# Retry once when an upstream apt mirror rotates packages mid-fetch (HTTP 404).
if ! install_once "$@"; then
    echo "apt-get install failed; refreshing package lists and retrying once" >&2
    sleep 5
    install_once "$@"
fi

if [ -n "${APT_CACHE_DIR:-}" ]; then
    mkdir -p "$APT_CACHE_DIR"
    cp -a /var/cache/apt/archives/. "$APT_CACHE_DIR/" 2>/dev/null || true
fi
