#!/usr/bin/env python3
"""Build minimal native Linux packages (.deb and .rpm) from a verified Melba
portable release archive without recompiling Rust.

Layout matches packaging/aur-bin/PKGBUILD (and excludes melba-portable.txt so
the in-app portable updater recognizes system-managed installs):
  /usr/bin/{melba,melbad,melba-tui}
  /usr/share/applications/melba.desktop
  /usr/share/icons/hicolor/scalable/apps/melba.svg
  /usr/lib/systemd/user/melbad.service
  /usr/share/licenses/melba/*
  /usr/share/doc/melba/copyright   (.deb only)
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import io
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPO_URL = "https://github.com/nekomario28/melba"
LICENSE_FILES = (
    "NOTICE.md",
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "SPOTIFAST-LICENSE",
    "MELBA-TUI-LICENSE",
    "RMPC-LICENSE",
    "melba-THIRD-PARTY.txt",
    "melbad-THIRD-PARTY.txt",
    "melba-tui-THIRD-PARTY.txt",
    "receipt.json",
)
REQUIRED_BINS = ("melba", "melbad", "melba-tui")

TARGET_ARCH = {
    "x86_64-unknown-linux-gnu": ("amd64", "x86_64"),
    "aarch64-unknown-linux-gnu": ("arm64", "aarch64"),
}


def native_version(version: str) -> str:
    """Map semver prereleases (0.6.0-alpha.1) to dpkg/rpm tilde ordering."""
    if not re.match(r"^[0-9]+\.[0-9]+\.[0-9]+(-alpha\.[0-9]+)?$", version):
        raise ValueError(f"unsupported version format: {version!r}")
    return version.replace("-", "~")


def detect_target(archive: Path) -> str:
    name = archive.name
    for target in TARGET_ARCH:
        if name.endswith(f"-{target}.tar.gz"):
            return target
    raise ValueError(f"cannot infer target triple from archive name: {name}")


def deb_filename(version: str, target: str) -> str:
    deb_arch, _ = TARGET_ARCH[target]
    return f"melba_{native_version(version)}_{deb_arch}.deb"


def rpm_filename(version: str, target: str) -> str:
    _, rpm_arch = TARGET_ARCH[target]
    return f"melba-{native_version(version)}-1.{rpm_arch}.rpm"


def extract_verified_portable(archive: Path, version: str, target: str, dest: Path) -> Path:
    stem = f"melba-v{version}-{target}"
    with tarfile.open(archive, "r:gz") as tf:
        members = tf.getmembers()
        for m in members:
            norm = m.name.rstrip("/")
            if norm != stem and not norm.startswith(stem + "/"):
                raise ValueError(f"unexpected archive member: {m.name}")
            if "/../" in f"/{m.name}/" or "/./" in f"/{m.name}/":
                raise ValueError(f"unsafe archive path: {m.name}")
            if m.issym() or m.islnk() or m.isdev():
                raise ValueError(f"disallowed special member in portable archive: {m.name}")
        tf.extractall(dest)

    payload = dest / stem
    if not payload.is_dir():
        raise ValueError(f"expected directory {stem} in {archive}")
    for name in (*REQUIRED_BINS, "melba.desktop", "melba.svg", *LICENSE_FILES):
        p = payload / name
        if not p.is_file() or p.stat().st_size == 0:
            raise ValueError(f"missing or empty {name} in {archive}")
    return payload


def stage_tree(
    payload: Path,
    stage: Path,
    systemd_unit: Path,
    *,
    include_debian_copyright: bool,
) -> None:
    def put(src: Path, rel_dst: str, mode: int) -> None:
        dst = stage / rel_dst
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, dst)
        os.chmod(dst, mode)

    for b in REQUIRED_BINS:
        put(payload / b, f"usr/bin/{b}", 0o755)
    put(payload / "melba.desktop", "usr/share/applications/melba.desktop", 0o644)
    put(payload / "melba.svg", "usr/share/icons/hicolor/scalable/apps/melba.svg", 0o644)

    unit_text = re.sub(
        r"^ExecStart=.*$",
        "ExecStart=/usr/bin/melbad serve",
        systemd_unit.read_text(encoding="utf-8"),
        flags=re.M,
    )
    unit_dst = stage / "usr/lib/systemd/user/melbad.service"
    unit_dst.parent.mkdir(parents=True, exist_ok=True)
    unit_dst.write_text(unit_text, encoding="utf-8")
    os.chmod(unit_dst, 0o644)

    for lic in LICENSE_FILES:
        put(payload / lic, f"usr/share/licenses/melba/{lic}", 0o644)

    if include_debian_copyright:
        put(payload / "NOTICE.md", "usr/share/doc/melba/copyright", 0o644)


def _gzip_bytes(raw: bytes) -> bytes:
    buf = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=buf, mtime=0) as gz:
        gz.write(raw)
    return buf.getvalue()


def _tar_gz_from_entries(entries: list[tuple[str, bytes | None, int]]) -> bytes:
    """Create a deterministic tar.gz from (arcname, data_or_None_for_dir, mode)."""
    tar_buf = io.BytesIO()
    with tarfile.open(fileobj=tar_buf, mode="w", format=tarfile.GNU_FORMAT) as tf:
        for arcname, data, mode in entries:
            ti = tarfile.TarInfo(name=arcname)
            ti.uid = 0
            ti.gid = 0
            ti.uname = "root"
            ti.gname = "root"
            ti.mtime = 0
            ti.mode = mode
            if data is None:
                ti.type = tarfile.DIRTYPE
                ti.size = 0
                tf.addfile(ti)
            else:
                ti.type = tarfile.REGTYPE
                ti.size = len(data)
                tf.addfile(ti, io.BytesIO(data))
    return _gzip_bytes(tar_buf.getvalue())


def _ar_archive(members: list[tuple[str, bytes]]) -> bytes:
    out = bytearray(b"!<arch>\n")
    for name, data in members:
        if len(name) > 16:
            raise ValueError(f"ar member name too long: {name}")
        header = (
            f"{name:<16}"
            f"{'0':<12}"
            f"{'0':<6}"
            f"{'0':<6}"
            f"{'100644':<8}"
            f"{len(data):<10}"
            "`\n"
        ).encode("ascii")
        assert len(header) == 60
        out.extend(header)
        out.extend(data)
        if len(data) % 2 == 1:
            out.extend(b"\n")
    return bytes(out)


def build_deb(
    payload: Path,
    version: str,
    target: str,
    out_dir: Path,
    systemd_unit: Path,
    work_root: Path | None = None,
) -> Path:
    deb_arch, _ = TARGET_ARCH[target]
    nver = native_version(version)
    with tempfile.TemporaryDirectory(prefix="melba-deb-", dir=work_root) as td:
        stage = Path(td) / "root"
        stage_tree(payload, stage, systemd_unit, include_debian_copyright=True)

        data_entries: list[tuple[str, bytes | None, int]] = [("./", None, 0o755)]
        md5_lines: list[str] = []
        total_bytes = 0

        for path in sorted(stage.rglob("*")):
            rel = path.relative_to(stage).as_posix()
            if path.is_dir():
                data_entries.append((f"./{rel}/", None, 0o755))
            else:
                raw = path.read_bytes()
                mode = 0o755 if os.access(path, os.X_OK) else 0o644
                data_entries.append((f"./{rel}", raw, mode))
                total_bytes += len(raw)
                md5_lines.append(f"{hashlib.md5(raw).hexdigest()}  {rel}\n")

        installed_kib = max(1, (total_bytes + 1023) // 1024)
        control = (
            "Package: melba\n"
            f"Version: {nver}-1\n"
            "Section: sound\n"
            "Priority: optional\n"
            f"Architecture: {deb_arch}\n"
            f"Maintainer: nekomario28 <{REPO_URL}>\n"
            f"Homepage: {REPO_URL}\n"
            f"Installed-Size: {installed_kib}\n"
            "Depends: libc6 (>= 2.35), libwebkit2gtk-4.1-0, "
            "libasound2t64 | libasound2, libdbus-1-3, libxkbcommon0, xdg-utils\n"
            "Suggests: sqlite3\n"
            "Description: Native Linux Apple Music client (GUI, TUI, and daemon)\n"
            " Electron-free Rust Apple Music client for Linux featuring an egui desktop GUI\n"
            " (melba), Ratatui terminal UI (melba-tui), and shared playback/MPRIS daemon\n"
            " (melbad) with Hi-Res Lossless ALAC and bit-perfect ALSA support.\n"
        ).encode("utf-8")
        md5sums = "".join(md5_lines).encode("utf-8")

        control_tar = _tar_gz_from_entries(
            [
                ("./", None, 0o755),
                ("./control", control, 0o644),
                ("./md5sums", md5sums, 0o644),
            ]
        )
        data_tar = _tar_gz_from_entries(data_entries)
        deb_bytes = _ar_archive(
            [
                ("debian-binary", b"2.0\n"),
                ("control.tar.gz", control_tar),
                ("data.tar.gz", data_tar),
            ]
        )

    out_dir.mkdir(parents=True, exist_ok=True)
    out_path = out_dir / deb_filename(version, target)
    out_path.write_bytes(deb_bytes)
    return out_path


def build_rpm(
    payload: Path,
    version: str,
    target: str,
    out_dir: Path,
    systemd_unit: Path,
    work_root: Path | None = None,
) -> Path:
    if not shutil.which("rpmbuild"):
        raise RuntimeError("rpmbuild is required to build .rpm packages (install the `rpm` / `rpm-build` package)")
    _, rpm_arch = TARGET_ARCH[target]
    nver = native_version(version)

    with tempfile.TemporaryDirectory(prefix="melba-rpm-", dir=work_root) as td:
        top = Path(td) / "rpmbuild"
        stage = Path(td) / "stage"
        for sub in ("BUILD", "RPMS", "SOURCES", "SPECS", "SRPMS"):
            (top / sub).mkdir(parents=True, exist_ok=True)
        stage_tree(payload, stage, systemd_unit, include_debian_copyright=False)

        spec = top / "SPECS" / "melba.spec"
        spec.write_text(
            "%define debug_package %{nil}\n"
            "%define _build_id_links none\n"
            "%define __os_install_post %{nil}\n"
            "%define _binary_payload w6.gzdio\n"
            "\n"
            "Name:           melba\n"
            f"Version:        {nver}\n"
            "Release:        1\n"
            "Summary:        Native Linux Apple Music client (GUI, TUI, and daemon)\n"
            "License:        MIT AND Apache-2.0 AND BSD-3-Clause\n"
            f"URL:            {REPO_URL}\n"
            "AutoReqProv:    no\n"
            "Requires:       webkit2gtk4.1\n"
            "Requires:       alsa-lib\n"
            "Requires:       dbus-libs\n"
            "Requires:       libxkbcommon\n"
            "Requires:       xdg-utils\n"
            "Recommends:     sqlite\n"
            "\n"
            "%description\n"
            "Electron-free Rust Apple Music client for Linux featuring an egui desktop GUI\n"
            "(melba), Ratatui terminal UI (melba-tui), and shared playback/MPRIS daemon\n"
            "(melbad) with Hi-Res Lossless ALAC and bit-perfect ALSA support.\n"
            "\n"
            "%install\n"
            "rm -rf %{buildroot}\n"
            "mkdir -p %{buildroot}\n"
            f'cp -a "{stage}/." "%{{buildroot}}/"\n'
            "\n"
            "%files\n"
            "%attr(0755,root,root) /usr/bin/melba\n"
            "%attr(0755,root,root) /usr/bin/melbad\n"
            "%attr(0755,root,root) /usr/bin/melba-tui\n"
            "%attr(0644,root,root) /usr/share/applications/melba.desktop\n"
            "%attr(0644,root,root) /usr/share/icons/hicolor/scalable/apps/melba.svg\n"
            "%attr(0644,root,root) /usr/lib/systemd/user/melbad.service\n"
            "%dir /usr/share/licenses/melba\n"
            + "".join(
                f"%license /usr/share/licenses/melba/{lic}\n" for lic in LICENSE_FILES
            ),
            encoding="utf-8",
        )

        subprocess.run(
            [
                "rpmbuild",
                "-bb",
                "--target",
                f"{rpm_arch}-linux",
                "--define",
                f"_topdir {top}",
                str(spec),
            ],
            check=True,
        )

        built = top / "RPMS" / rpm_arch / rpm_filename(version, target)
        if not built.is_file():
            found = list((top / "RPMS").rglob("*.rpm"))
            raise RuntimeError(f"expected {built}, found {found}")

        out_dir.mkdir(parents=True, exist_ok=True)
        out_path = out_dir / built.name
        shutil.copyfile(built, out_path)
        return out_path


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Package a verified Melba portable release tarball into .deb / .rpm"
    )
    parser.add_argument("--archive", required=True, type=Path, help="Path to melba-v<ver>-<target>.tar.gz")
    parser.add_argument("--version", required=True, help="Release version without leading v (e.g. 0.5.3)")
    parser.add_argument("--out", required=True, type=Path, help="Output directory")
    parser.add_argument(
        "--format",
        choices=("deb", "rpm", "all"),
        default="all",
        help="Package format(s) to build (default: all)",
    )
    parser.add_argument(
        "--systemd-unit",
        type=Path,
        default=ROOT / "packaging" / "melbad.service",
        help="Path to melbad.service template",
    )
    args = parser.parse_args(argv)

    target = detect_target(args.archive)
    cache_root = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "melba-native-pkg"
    cache_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="extract-", dir=cache_root) as td:
        payload = extract_verified_portable(args.archive, args.version, target, Path(td))
        produced: list[Path] = []
        if args.format in ("deb", "all"):
            produced.append(
                build_deb(payload, args.version, target, args.out, args.systemd_unit, Path(td))
            )
        if args.format in ("rpm", "all"):
            produced.append(
                build_rpm(payload, args.version, target, args.out, args.systemd_unit, Path(td))
            )

    for p in produced:
        print(f"PACKAGED_NATIVE {p}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
