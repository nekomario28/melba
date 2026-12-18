#!/bin/sh
# Build the two portable release archives with the marker the GUI updater
# requires. Signing is deliberately separate and needs the private key.
#
#   packaging/package-portable.sh OUT_DIR VERSION MELBA_BIN MELBAD_BIN [TARGET] [NOTICES_DIR]
#
# NOTICES_DIR defaults to target/third-party and must contain the generated
# bundles and receipt. Run ./ci/licenses.sh first; packaging fails closed if
# they are missing. Set MELBA_TUI_BIN (and optionally MELBA_TUI_NOTICES) to
# bundle the optional melba-tui binary and its notices inside melba-v*.tar.gz.
#
# Produces:
#   melba-vVERSION-TARGET.tar.gz   (melba + melbad [+ melba-tui] + marker + all notices)
#   melbad-vVERSION-TARGET.tar.gz  (melbad + notices)
set -eu
[ "$#" -ge 4 ] && [ "$#" -le 6 ] || {
    echo "usage: $0 OUT_DIR VERSION MELBA_BIN MELBAD_BIN [TARGET] [NOTICES_DIR]" >&2
    exit 2
}
out=$1 version=$2 melba_bin=$3 melbad_bin=$4
target=${5:-x86_64-unknown-linux-gnu}
[ -x "$melba_bin" ] || { echo "not executable: $melba_bin" >&2; exit 1; }
[ -x "$melbad_bin" ] || { echo "not executable: $melbad_bin" >&2; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd)
notices=${6:-${MELBA_NOTICES:-$root/target/third-party}}
tui_bin=${MELBA_TUI_BIN:-}
tui_notices=${MELBA_TUI_NOTICES:-}
if [ -n "$tui_bin" ]; then
    [ -x "$tui_bin" ] || { echo "not executable: $tui_bin" >&2; exit 1; }
    if [ -z "$tui_notices" ]; then
        if [ -s "$notices/melba-tui-THIRD-PARTY.txt" ]; then
            tui_notices=$notices
        else
            tui_notices=$root/target/third-party-tui
        fi
    fi
    [ -s "$tui_notices/melba-tui-THIRD-PARTY.txt" ] || {
        echo "missing $tui_notices/melba-tui-THIRD-PARTY.txt; run ./ci/licenses.sh first" >&2
        exit 1
    }
    [ -s "$root/crates/melba-tui/LICENSE" ] || { echo "missing crates/melba-tui/LICENSE" >&2; exit 1; }
    [ -s "$root/crates/melba-tui/licenses/LICENSE-rmpc.txt" ] || {
        echo "missing crates/melba-tui/licenses/LICENSE-rmpc.txt" >&2
        exit 1
    }
fi
for file in melba-THIRD-PARTY.txt melbad-THIRD-PARTY.txt receipt.json; do
    [ -s "$notices/$file" ] || {
        echo "missing $notices/$file; run ./ci/licenses.sh first" >&2
        exit 1
    }
done
[ -s "$root/crates/melba/LICENSE" ] || { echo "missing crates/melba/LICENSE" >&2; exit 1; }
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' 0
for name in melba melbad; do
    stem="$name-v$version-$target"
    mkdir -p "$stage/$stem"
    if [ "$name" = melba ]; then
        install -m755 "$melba_bin" "$stage/$stem/melba"
        # The GUI updater installs the daemon from this same archive, so the
        # pair cannot be separated by a GUI-only replacement.
        install -m755 "$melbad_bin" "$stage/$stem/melbad"
        if [ -n "$tui_bin" ]; then
            install -m755 "$tui_bin" "$stage/$stem/melba-tui"
        fi
        printf 'melba-portable-v1\n' > "$stage/$stem/melba-portable.txt"
        # The desktop icon must travel in the same signed archive as Melba.
        install -m644 "$root/crates/melba/packaging/icons/melba.svg" "$stage/$stem/melba.svg"
        # The desktop entry travels too: the release installer derives the
        # installed entry from it instead of keeping a private copy.
        install -m644 "$root/crates/melba/packaging/melba.desktop" "$stage/$stem/melba.desktop"
    else
        install -m755 "$melbad_bin" "$stage/$stem/melbad"
    fi
    install -m644 "$root/NOTICE.md" "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$stage/$stem/"
    install -m644 "$notices/receipt.json" "$stage/$stem/"
    install -m644 "$root/crates/melba/LICENSE" "$stage/$stem/SPOTIFAST-LICENSE"
    if [ "$name" = melba ]; then
        install -m644 "$notices/melba-THIRD-PARTY.txt" "$notices/melbad-THIRD-PARTY.txt" "$stage/$stem/"
        if [ -n "$tui_bin" ]; then
            install -m644 "$tui_notices/melba-tui-THIRD-PARTY.txt" "$stage/$stem/"
            install -m644 "$root/crates/melba-tui/LICENSE" "$stage/$stem/MELBA-TUI-LICENSE"
            install -m644 "$root/crates/melba-tui/licenses/LICENSE-rmpc.txt" "$stage/$stem/RMPC-LICENSE"
        fi
    else
        install -m644 "$notices/melbad-THIRD-PARTY.txt" "$stage/$stem/"
    fi
    tar -C "$stage" -czf "$out/$stem.tar.gz" "$stem"
    if [ "$name" = melba ]; then
        tar -tzf "$out/$stem.tar.gz" | grep -qx "$stem/melba-portable.txt" || {
            echo "portable marker missing from $stem.tar.gz" >&2
            exit 1
        }
    fi
done
(cd "$out" && sha256sum melba-v*.tar.gz melbad-v*.tar.gz > checksums.txt)
echo "PACKAGED $out"
