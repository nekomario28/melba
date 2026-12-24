#!/usr/bin/env python3
"""Release version, hash-pin, and consistency automation for Melba.

Subcommands:
  check             Verify all workspace versions, lockfiles, PKGBUILDs,
                    .SRCINFO files, and Nix/AUR SHA-256 pins agree.
  bump <X.Y.Z>      Bump all manifests, lockfiles, packaging/PKGBUILD,
                    packaging/.SRCINFO, and scaffold docs/releases/vX.Y.Z.md.
  pin <X.Y.Z>       Download the published vX.Y.Z GitHub Release, verify its
                    Ed25519 signature and archive bytes, then update Nix and
                    AUR melba-bin pins together.
"""

from __future__ import annotations

import argparse
import base64
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO = "nekomario28/melba"
ED25519_SPKI_PREFIX = bytes.fromhex("302a300506032b6570032100")

WORKSPACE_MANIFESTS: tuple[tuple[str, str, str], ...] = (
    ("Cargo.toml", "Cargo.lock", "melbad"),
    ("crates/melba/Cargo.toml", "crates/melba/Cargo.lock", "melba"),
    ("crates/melba-tui/Cargo.toml", "crates/melba-tui/Cargo.lock", "melba-tui"),
)


def hex_to_sri(digest_hex: str) -> str:
    raw = bytes.fromhex(digest_hex)
    if len(raw) != 32:
        raise ValueError(f"expected 32-byte SHA-256 hex, got {len(raw)} bytes")
    return "sha256-" + base64.b64encode(raw).decode("ascii")


def parse_manifest_version(manifest: Path) -> str | None:
    in_package = False
    for line in manifest.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_package = stripped == "[package]"
            continue
        if in_package:
            m = re.match(r'^version\s*=\s*"([^"]+)"', stripped)
            if m:
                return m.group(1)
    return None


def replace_manifest_version(manifest: Path, version: str) -> None:
    lines = manifest.read_text(encoding="utf-8").splitlines(keepends=True)
    in_package = False
    replaced = False
    for i, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("["):
            in_package = stripped == "[package]"
            continue
        if in_package and re.match(r'^version\s*=\s*"[^"]+"', stripped):
            lines[i] = re.sub(r'"[^"]+"', f'"{version}"', line, count=1)
            replaced = True
            break
    if not replaced:
        raise RuntimeError(f"{manifest}: could not find [package] version")
    manifest.write_text("".join(lines), encoding="utf-8")


def parse_pkgbuild_field(pkgbuild: Path, key: str) -> str | None:
    m = re.search(rf"^{re.escape(key)}=([^\s#]+)", pkgbuild.read_text(encoding="utf-8"), re.M)
    return m.group(1).strip("'\"") if m else None


def parse_pkgbuild_array_first(pkgbuild: Path, key: str) -> str | None:
    m = re.search(
        rf"^{re.escape(key)}=\(\s*['\"]([^'\"]+)['\"]",
        pkgbuild.read_text(encoding="utf-8"),
        re.M,
    )
    return m.group(1) if m else None


def parse_srcinfo_first(srcinfo: Path, key: str) -> str | None:
    m = re.search(rf"^\s*{re.escape(key)}\s*=\s*(.+)$", srcinfo.read_text(encoding="utf-8"), re.M)
    return m.group(1).strip() if m else None


def parse_nix_paired(nix_path: Path) -> tuple[str | None, str | None, str | None]:
    text = nix_path.read_text(encoding="utf-8")
    ver_m = re.search(r'^\s*version\s*=\s*"([^"]+)";', text, re.M)
    hash_m = re.search(
        r'hash\s*=\s*if\s+aarch64\s+then\s+"([^"]+)"\s+else\s+"([^"]+)";',
        text,
        re.S,
    )
    version = ver_m.group(1) if ver_m else None
    aarch64_sri = hash_m.group(1) if hash_m else None
    x86_64_sri = hash_m.group(2) if hash_m else None
    return version, x86_64_sri, aarch64_sri


def check_srcinfo_matches_pkgbuild(
    pkgbuild_dir: Path, label: str, errors: list[str]
) -> None:
    pkgbuild = pkgbuild_dir / "PKGBUILD"
    srcinfo = pkgbuild_dir / ".SRCINFO"
    if not pkgbuild.is_file():
        errors.append(f"{label}: missing PKGBUILD")
        return
    if not srcinfo.is_file():
        errors.append(f"{label}: missing .SRCINFO")
        return

    pkgver = parse_pkgbuild_field(pkgbuild, "pkgver")
    src_ver = parse_srcinfo_first(srcinfo, "pkgver")
    if pkgver != src_ver:
        errors.append(f"{label}: PKGBUILD pkgver ({pkgver}) != .SRCINFO pkgver ({src_ver})")

    if shutil.which("makepkg"):
        proc = subprocess.run(
            ["makepkg", "--printsrcinfo"],
            cwd=pkgbuild_dir,
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            errors.append(f"{label}: makepkg --printsrcinfo failed: {proc.stderr.strip()}")
        elif proc.stdout != srcinfo.read_text(encoding="utf-8"):
            errors.append(
                f"{label}: .SRCINFO is out of sync with PKGBUILD; "
                f"regenerate with `(cd {pkgbuild_dir} && makepkg --printsrcinfo > .SRCINFO)`"
            )


def check_repo(root: Path = ROOT) -> list[str]:
    errors: list[str] = []

    # 1. All Cargo manifests + VCS PKGBUILD share one source version, and every
    #    Cargo.lock matches its manifest.
    versions: dict[str, str] = {}
    for manifest_rel, lock_rel, package in WORKSPACE_MANIFESTS:
        manifest = root / manifest_rel
        lock = root / lock_rel
        ver = parse_manifest_version(manifest)
        if not ver:
            errors.append(f"{manifest_rel}: missing [package] version")
            continue
        versions[manifest_rel] = ver
        marker = f'name = "{package}"\nversion = "{ver}"'
        if not lock.is_file() or marker not in lock.read_text(encoding="utf-8"):
            errors.append(
                f"{lock_rel}: does not name {package} {ver}; "
                f"run `cargo update --workspace --offline --manifest-path {manifest_rel}`"
            )

    vcs_pkgbuild = root / "packaging" / "PKGBUILD"
    vcs_ver = parse_pkgbuild_field(vcs_pkgbuild, "pkgver")
    if not vcs_ver:
        errors.append("packaging/PKGBUILD: missing pkgver")
    else:
        versions["packaging/PKGBUILD"] = vcs_ver

    unique_versions = set(versions.values())
    if len(unique_versions) > 1:
        summary = ", ".join(f"{k}={v}" for k, v in versions.items())
        errors.append(f"source versions disagree ({summary}); run `python3 ci/release.py bump <X.Y.Z>`")

    # 2. Both PKGBUILD/.SRCINFO pairs stay in sync.
    check_srcinfo_matches_pkgbuild(root / "packaging", "packaging", errors)
    check_srcinfo_matches_pkgbuild(root / "packaging" / "aur-bin", "packaging/aur-bin", errors)

    # 3. Published binary pins: AUR melba-bin and Nix paired-release.nix agree
    #    on version and both architecture SHA-256 digests (hex <-> SRI).
    aur_bin = root / "packaging" / "aur-bin" / "PKGBUILD"
    aur_srcinfo = root / "packaging" / "aur-bin" / ".SRCINFO"
    nix_file = root / "crates" / "melba" / "nix" / "paired-release.nix"

    aur_ver = parse_pkgbuild_field(aur_bin, "pkgver")
    aur_x64 = parse_pkgbuild_array_first(aur_bin, "sha256sums_x86_64")
    aur_arm = parse_pkgbuild_array_first(aur_bin, "sha256sums_aarch64")
    nix_ver, nix_x64, nix_arm = parse_nix_paired(nix_file)

    if not aur_ver or not nix_ver:
        errors.append(f"published pin version missing (aur-bin={aur_ver}, nix={nix_ver})")
    elif aur_ver != nix_ver:
        errors.append(
            f"published pin versions disagree: packaging/aur-bin/PKGBUILD={aur_ver} "
            f"!= crates/melba/nix/paired-release.nix={nix_ver}"
        )

    for arch, aur_hex, nix_sri in (
        ("x86_64", aur_x64, nix_x64),
        ("aarch64", aur_arm, nix_arm),
    ):
        if not aur_hex or not nix_sri:
            errors.append(f"published pin hash missing for {arch} (aur={aur_hex}, nix={nix_sri})")
            continue
        try:
            expected_sri = hex_to_sri(aur_hex)
        except ValueError as exc:
            errors.append(f"packaging/aur-bin/PKGBUILD invalid {arch} sha256: {exc}")
            continue
        if expected_sri != nix_sri:
            errors.append(
                f"published {arch} hash mismatch: aur-bin ({aur_hex} -> {expected_sri}) "
                f"!= paired-release.nix ({nix_sri})"
            )
        src_hash = parse_srcinfo_first(aur_srcinfo, f"sha256sums_{arch}")
        if src_hash != aur_hex:
            errors.append(
                f"packaging/aur-bin/.SRCINFO sha256sums_{arch} ({src_hash}) "
                f"!= PKGBUILD ({aur_hex})"
            )

    # 4. Evergreen docs should not reintroduce per-release version headings that
    #    drift on every release.
    install_doc = (root / "docs" / "installation.md").read_text(encoding="utf-8")
    if re.search(r"^##\s+Distro compatibility of the published v\d+\.\d+\.\d+", install_doc, re.M):
        errors.append(
            "docs/installation.md: keep the distro compatibility heading version-free "
            "(`## Distro compatibility of published releases`)"
        )
    updates_doc = (root / "docs" / "updates.md").read_text(encoding="utf-8")
    if re.search(r"Current signed release:\*\*\s+\*\*v\d+\.\d+\.\d+\*\*", updates_doc):
        errors.append(
            "docs/updates.md: link to GitHub Releases instead of hardcoding a single release version"
        )

    return errors


def validate_release_version(root: Path, version: str) -> str:
    proc = subprocess.run(
        ["bash", str(root / "ci" / "release-version.sh"), version],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise SystemExit(proc.stderr.strip() or f"invalid release version: {version}")
    return proc.stdout.strip()


def regenerate_srcinfo(pkgbuild_dir: Path, version: str, hashes: dict[str, str] | None = None) -> None:
    srcinfo = pkgbuild_dir / ".SRCINFO"
    if shutil.which("makepkg"):
        proc = subprocess.run(
            ["makepkg", "--printsrcinfo"],
            cwd=pkgbuild_dir,
            capture_output=True,
            text=True,
            check=True,
        )
        srcinfo.write_text(proc.stdout, encoding="utf-8")
        return

    # Fallback when makepkg is absent (e.g. non-Arch hosts).
    text = srcinfo.read_text(encoding="utf-8")
    text = re.sub(r"^(\tpkgver\s*=\s*).*$", rf"\g<1>{version}", text, flags=re.M)
    if hashes:
        for arch, digest in hashes.items():
            text = re.sub(
                rf"^(\tsource_{arch}\s*=\s*https://github\.com/{re.escape(REPO)}/releases/download/)v[^/]+/melba-v[^-]+(-{arch}-unknown-linux-gnu\.tar\.gz)$",
                rf"\g<1>v{version}/melba-v{version}\g<2>",
                text,
                flags=re.M,
            )
            text = re.sub(
                rf"^(\tsha256sums_{arch}\s*=\s*).*$",
                rf"\g<1>{digest}",
                text,
                flags=re.M,
            )
    srcinfo.write_text(text, encoding="utf-8")


def scaffold_release_notes(root: Path, version: str) -> Path | None:
    notes = root / "docs" / "releases" / f"v{version}.md"
    if notes.exists():
        return None
    prev_tag = ""
    try:
        prev_tag = subprocess.run(
            ["git", "-C", str(root), "describe", "--tags", "--abbrev=0"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
    except subprocess.CalledProcessError:
        prev_tag = ""

    commits = ""
    if prev_tag:
        out = subprocess.run(
            ["git", "-C", str(root), "log", "--oneline", f"{prev_tag}..HEAD"],
            capture_output=True,
            text=True,
        )
        if out.returncode == 0 and out.stdout.strip():
            commits = "\n".join(f"- {line}" for line in out.stdout.strip().splitlines())

    compare = (
        f"[Full changelog](https://github.com/{REPO}/compare/{prev_tag}...v{version})"
        if prev_tag
        else f"[Release v{version}](https://github.com/{REPO}/releases/tag/v{version})"
    )
    notes.write_text(
        f"# Melba v{version}: <summary>\n\n"
        f"## Changes\n\n"
        f"{commits or '- <describe user-visible changes>'}\n\n"
        f"## Updating\n\n"
        f"Update through the paired installer (`packaging/install-release.sh`) or the\n"
        f"in-app portable updater (from v0.4.6 onward) so **`melba`, `melbad`, and\n"
        f"`melba-tui`** stay matched, then fully quit and relaunch Melba.\n\n"
        f"## Verification\n\n"
        f"- `./ci/verify-all.sh` passed across all three workspaces.\n"
        f"- State what was **not** run in CI honestly here.\n\n"
        f"## Limits\n\n"
        f"Linux is the runtime-tested platform. ARM64 is build-verified on a native arm64\n"
        f"runner, not run-verified on physical ARM64 audio hardware. No external DAC-side\n"
        f"rate measurements are claimed by this release.\n\n"
        f"{compare}\n",
        encoding="utf-8",
    )
    return notes


def cmd_bump(root: Path, version: str, *, skip_notes: bool) -> int:
    validate_release_version(root, version)
    for manifest_rel, _, _ in WORKSPACE_MANIFESTS:
        replace_manifest_version(root / manifest_rel, version)

    vcs_pkgbuild = root / "packaging" / "PKGBUILD"
    text = vcs_pkgbuild.read_text(encoding="utf-8")
    new_text, count = re.subn(r"^pkgver=.*$", f"pkgver={version}", text, count=1, flags=re.M)
    if count != 1:
        raise RuntimeError("packaging/PKGBUILD: could not replace pkgver")
    vcs_pkgbuild.write_text(new_text, encoding="utf-8")

    for manifest_rel, _, _ in WORKSPACE_MANIFESTS:
        cmd = ["cargo", "update", "--workspace", "--offline"]
        if manifest_rel != "Cargo.toml":
            cmd += ["--manifest-path", str(root / manifest_rel)]
        subprocess.run(cmd, cwd=root, check=True)

    regenerate_srcinfo(root / "packaging", version)

    created_notes = None if skip_notes else scaffold_release_notes(root, version)
    errors = check_repo(root)
    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    print(f"Bumped all manifests, lockfiles, and packaging/PKGBUILD (.SRCINFO) to {version}.")
    if created_notes:
        print(f"Created release notes scaffold: {created_notes.relative_to(root)}")
    return 0


def verify_ed25519_signature(root: Path, message: Path, signature: Path) -> None:
    pub_hex = (root / "crates" / "melba" / "assets" / "update-public-key.hex").read_text(
        encoding="utf-8"
    ).strip()
    pub_raw = bytes.fromhex(pub_hex)
    if len(pub_raw) != 32:
        raise RuntimeError(f"invalid Ed25519 public key length: {len(pub_raw)}")
    der = ED25519_SPKI_PREFIX + pub_raw
    pem = (
        "-----BEGIN PUBLIC KEY-----\n"
        + base64.b64encode(der).decode("ascii")
        + "\n-----END PUBLIC KEY-----\n"
    )
    key_file = message.parent / "publisher.pub.pem"
    key_file.write_text(pem, encoding="utf-8")
    proc = subprocess.run(
        [
            "openssl",
            "pkeyutl",
            "-verify",
            "-pubin",
            "-inkey",
            str(key_file),
            "-rawin",
            "-in",
            str(message),
            "-sigfile",
            str(signature),
        ],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        raise RuntimeError(
            f"Ed25519 signature verification failed for {message.name}: {proc.stderr.strip()}"
        )


def apply_published_pins(root: Path, version: str, x86_64_hex: str, aarch64_hex: str) -> None:
    x86_64_sri = hex_to_sri(x86_64_hex)
    aarch64_sri = hex_to_sri(aarch64_hex)

    # 1. crates/melba/nix/paired-release.nix
    nix_path = root / "crates" / "melba" / "nix" / "paired-release.nix"
    nix_text = nix_path.read_text(encoding="utf-8")
    nix_text, n_ver = re.subn(
        r'^(\s*version\s*=\s*)"[^"]+";',
        rf'\g<1>"{version}";',
        nix_text,
        count=1,
        flags=re.M,
    )
    nix_text, n_hash = re.subn(
        r'(hash\s*=\s*if\s+aarch64\s+then\s+)"[^"]+"(\s+else\s+)"[^"]+";',
        rf'\g<1>"{aarch64_sri}"\g<2>"{x86_64_sri}";',
        nix_text,
        count=1,
        flags=re.S,
    )
    if n_ver != 1 or n_hash != 1:
        raise RuntimeError(f"{nix_path}: unexpected format (ver={n_ver}, hash={n_hash})")
    nix_path.write_text(nix_text, encoding="utf-8")

    # 2. packaging/aur-bin/PKGBUILD + .SRCINFO
    aur_pkg = root / "packaging" / "aur-bin" / "PKGBUILD"
    aur_text = aur_pkg.read_text(encoding="utf-8")
    aur_text, c_ver = re.subn(r"^pkgver=.*$", f"pkgver={version}", aur_text, count=1, flags=re.M)
    aur_text, c_x64 = re.subn(
        r"^sha256sums_x86_64=\('[^']+'\)$",
        f"sha256sums_x86_64=('{x86_64_hex}')",
        aur_text,
        count=1,
        flags=re.M,
    )
    aur_text, c_arm = re.subn(
        r"^sha256sums_aarch64=\('[^']+'\)$",
        f"sha256sums_aarch64=('{aarch64_hex}')",
        aur_text,
        count=1,
        flags=re.M,
    )
    if c_ver != 1 or c_x64 != 1 or c_arm != 1:
        raise RuntimeError(
            f"{aur_pkg}: unexpected format (ver={c_ver}, x86_64={c_x64}, aarch64={c_arm})"
        )
    aur_pkg.write_text(aur_text, encoding="utf-8")
    regenerate_srcinfo(
        root / "packaging" / "aur-bin",
        version,
        hashes={"x86_64": x86_64_hex, "aarch64": aarch64_hex},
    )


def cmd_pin(root: Path, version: str) -> int:
    validate_release_version(root, version)
    tag = f"v{version}"
    cache_root = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "melba-release-pin"
    cache_root.mkdir(parents=True, exist_ok=True)
    x64_name = f"melba-{tag}-x86_64-unknown-linux-gnu.tar.gz"
    arm_name = f"melba-{tag}-aarch64-unknown-linux-gnu.tar.gz"

    with tempfile.TemporaryDirectory(prefix=f"pin-{tag}-", dir=cache_root) as tmp:
        work = Path(tmp)
        subprocess.run(
            [
                "gh",
                "release",
                "download",
                tag,
                "--repo",
                REPO,
                "-D",
                str(work),
                "-p",
                "checksums.txt",
                "-p",
                "checksums.txt.sig",
                "-p",
                x64_name,
                "-p",
                arm_name,
            ],
            check=True,
        )
        checksums_path = work / "checksums.txt"
        sig_path = work / "checksums.txt.sig"
        verify_ed25519_signature(root, checksums_path, sig_path)

        manifest: dict[str, str] = {}
        for line in checksums_path.read_text(encoding="utf-8").splitlines():
            parts = line.strip().split()
            if len(parts) == 2:
                manifest[parts[1]] = parts[0]

        verified: dict[str, str] = {}
        for arch, name in (("x86_64", x64_name), ("aarch64", arm_name)):
            if name not in manifest:
                raise RuntimeError(f"checksums.txt missing {name}")
            actual = hashlib.sha256((work / name).read_bytes()).hexdigest()
            if actual != manifest[name]:
                raise RuntimeError(
                    f"SHA-256 mismatch for {name}: downloaded {actual} != checksums.txt {manifest[name]}"
                )
            verified[arch] = actual

    apply_published_pins(root, version, verified["x86_64"], verified["aarch64"])
    errors = check_repo(root)
    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    print(f"Verified Ed25519 signature and archive bytes for {tag}.")
    print(f"  x86_64:  {verified['x86_64']} ({hex_to_sri(verified['x86_64'])})")
    print(f"  aarch64: {verified['aarch64']} ({hex_to_sri(verified['aarch64'])})")
    print("Updated paired-release.nix and packaging/aur-bin/{PKGBUILD,.SRCINFO}.")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Melba release version & hash-pin helper")
    sub = parser.add_subparsers(dest="cmd", required=True)

    sub.add_parser("check", help="Verify version, lockfile, PKGBUILD/.SRCINFO, and Nix/AUR pin consistency")

    p_bump = sub.add_parser("bump", help="Bump source versions, lockfiles, and packaging/PKGBUILD (.SRCINFO)")
    p_bump.add_argument("version", help="Release version without leading v (e.g. 0.5.3)")
    p_bump.add_argument("--no-notes", action="store_true", help="Do not scaffold docs/releases/vX.Y.Z.md")

    p_pin = sub.add_parser("pin", help="Verify published Release signature/bytes and pin Nix + AUR hashes")
    p_pin.add_argument("version", help="Published release version without leading v (e.g. 0.5.3)")

    args = parser.parse_args(argv)
    if args.cmd == "check":
        errors = check_repo(ROOT)
        if errors:
            for err in errors:
                print(f"ERROR: {err}", file=sys.stderr)
            return 1
        print("OK: versions, lockfiles, PKGBUILDs, .SRCINFOs, and Nix/AUR pins are consistent.")
        return 0
    if args.cmd == "bump":
        return cmd_bump(ROOT, args.version, skip_notes=args.no_notes)
    if args.cmd == "pin":
        return cmd_pin(ROOT, args.version)
    return 2


if __name__ == "__main__":
    sys.exit(main())
