#!/usr/bin/env bash
# Prepare the *only* files accepted by the Melba signed portable updater.
# Run in a trusted, manual GitHub Actions release job, never on PR code.
set -euo pipefail
umask 077

if [[ $# -ne 2 ]]; then
  echo "usage: bash ci/prepare_signed_release.sh ASSETS_DIR VERSION" >&2
  exit 2
fi
assets=$1 version=$2
bash "$(dirname "$0")/release-version.sh" "$version" >/dev/null
if [[ -z "${MELBA_SIGNING_KEY_PEM:-}" ]]; then
  echo "MELBA_SIGNING_KEY_PEM is absent: no release may be signed or published" >&2
  exit 1
fi
cd "$assets"
for target in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  gui="melba-v${version}-${target}"
  daemon="melbad-v${version}-${target}"
  for stem in "$gui" "$daemon"; do
    test -s "$stem.tar.gz" || { echo "missing $stem.tar.gz" >&2; exit 1; }
    tar -tzf "$stem.tar.gz" | while IFS= read -r item; do
      case "$item" in
        "$stem"|"$stem/"|"$stem/"*) ;;
        *) echo "unsafe archive member: $item" >&2; exit 1 ;;
      esac
      case "/$item/" in
        *"/../"*|*"/./"*) echo "unsafe archive traversal: $item" >&2; exit 1 ;;
      esac
    done
    for file in melbad receipt.json NOTICE.md LICENSE-MIT LICENSE-APACHE melbad-THIRD-PARTY.txt; do
      case "$file" in
        melbad) tar -tzf "$stem.tar.gz" | grep -Fx "$stem/$file" >/dev/null ;;
        receipt.json|NOTICE.md|LICENSE-MIT|LICENSE-APACHE|melbad-THIRD-PARTY.txt)
          [[ -n "$(tar -xOf "$stem.tar.gz" "$stem/$file")" ]] ;;
      esac || { echo "missing or empty $file in $stem" >&2; exit 1; }
    done
  done
  test "$(tar -xOf "$gui.tar.gz" "$gui/melba-portable.txt")" = "melba-portable-v1"
  for file in melba melba-tui melba-THIRD-PARTY.txt melba-tui-THIRD-PARTY.txt SPOTIFAST-LICENSE MELBA-TUI-LICENSE RMPC-LICENSE melba.desktop; do
    if [[ "$file" = melba || "$file" = melba-tui ]]; then
      tar -tzf "$gui.tar.gz" | grep -Fx "$gui/$file" >/dev/null
    else
      [[ -n "$(tar -xOf "$gui.tar.gz" "$gui/$file")" ]]
    fi || { echo "missing $file in $gui" >&2; exit 1; }
  done
done

# Reject any unexpectedly carried files instead of signing an unreviewed set.
native_ver=${version//-/\~}
native_files=(
  "melba_${native_ver}_amd64.deb"
  "melba_${native_ver}_arm64.deb"
  "melba-${native_ver}-1.x86_64.rpm"
  "melba-${native_ver}-1.aarch64.rpm"
)
has_native=0
for nf in "${native_files[@]}"; do
  if [[ -s "$nf" ]]; then
    has_native=1
  fi
done
if [[ "${MELBA_REQUIRE_NATIVE_PACKAGES:-0}" = 1 || "$has_native" = 1 ]]; then
  for nf in "${native_files[@]}"; do
    test -s "$nf" || { echo "missing native package: $nf" >&2; exit 1; }
  done
  has_native=1
fi

for file in *; do
  case "$file" in
    "melba-v${version}-x86_64-unknown-linux-gnu.tar.gz"|"melba-v${version}-aarch64-unknown-linux-gnu.tar.gz"|"melbad-v${version}-x86_64-unknown-linux-gnu.tar.gz"|"melbad-v${version}-aarch64-unknown-linux-gnu.tar.gz") ;;
    "melba_${native_ver}_amd64.deb"|"melba_${native_ver}_arm64.deb"|"melba-${native_ver}-1.x86_64.rpm"|"melba-${native_ver}-1.aarch64.rpm")
      [[ "$has_native" = 1 ]] || { echo "unexpected native package: $file" >&2; exit 1; }
      ;;
    *) echo "unexpected release asset: $file" >&2; exit 1 ;;
  esac
done

key=$(mktemp)
trap 'rm -f "$key"' EXIT
printf '%s\n' "$MELBA_SIGNING_KEY_PEM" > "$key"
chmod 600 "$key"

# The signing key MUST match the public key already trusted by shipped clients.
openssl pkey -in "$key" -pubout -outform DER > public.der
test "$(wc -c < public.der)" -eq 44 || { echo "not an Ed25519 publisher public key" >&2; exit 1; }
pubhex=$(tail -c 32 public.der | od -An -tx1 | tr -d ' \n')
expected=$(tr -d ' \n' < "$GITHUB_WORKSPACE/crates/melba/assets/update-public-key.hex")
[[ "$pubhex" = "$expected" ]] || { echo "signer does not match shipped Melba verification key" >&2; exit 1; }
rm -f public.der

checksum_targets=(
  "melba-v${version}-x86_64-unknown-linux-gnu.tar.gz"
  "melbad-v${version}-x86_64-unknown-linux-gnu.tar.gz"
  "melba-v${version}-aarch64-unknown-linux-gnu.tar.gz"
  "melbad-v${version}-aarch64-unknown-linux-gnu.tar.gz"
)
if [[ "$has_native" = 1 ]]; then
  checksum_targets+=("${native_files[@]}")
fi
sha256sum "${checksum_targets[@]}" > checksums.txt
openssl pkeyutl -sign -rawin -inkey "$key" \
  -in checksums.txt -out checksums.txt.sig
openssl pkey -in "$key" -pubout > update-public-key.pem
openssl pkeyutl -verify -rawin -pubin -inkey update-public-key.pem \
  -in checksums.txt -sigfile checksums.txt.sig
cp "$GITHUB_WORKSPACE/crates/melba/assets/update-public-key.hex" update-public-key.hex
sha256sum -c checksums.txt
echo "SIGNED_RELEASE_ASSETS_READY: ${#checksum_targets[@]} verified bundles + checksum manifest + publisher signature"
