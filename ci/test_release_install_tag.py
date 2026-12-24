"""The installer must be able to go back to a published release.

Every release stays on the Releases page, so a regression is fixed by
reinstalling the previous tag — with the same signature and checksum checks as
an install of the latest. These assertions are about the installer's *shape*:
that the option exists, that it is validated before anything is downloaded, and
that the tag actually reaches the URL it is fetched from.
"""

from __future__ import annotations

import re
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "packaging" / "install-release.sh"


def text() -> str:
    return SCRIPT.read_text()


class ReleaseInstallTag(unittest.TestCase):

    def test_the_option_is_documented_in_help(self):
        out = subprocess.run(
            ["sh", str(SCRIPT), "--help"], capture_output=True, text=True, check=True
        )
        assert "--version vX.Y.Z" in out.stdout


    def test_an_unversioned_tag_is_refused_before_downloading(self):
        # `--version 0.3.27` would otherwise build a URL from an unchecked string.
        out = subprocess.run(
            ["sh", str(SCRIPT), "--version", "0.3.27"],
            capture_output=True,
            text=True,
        )
        assert out.returncode == 2, out
        assert "expected latest or vX.Y.Z" in out.stderr


    def test_the_tag_selects_the_url_it_is_fetched_from(self):
        source = text()
        assert "tag=${MELBA_VERSION:-latest}" in source
        assert 'releases/download/$tag' in source
        # the manifest, its signature and the archive all carry the tag
        assert 'fetch "$work/checksums.txt" checksums.txt "$tag"' in source
        assert 'fetch "$work/checksums.txt.sig" checksums.txt.sig "$tag"' in source
        # signature verification stays between the download and the archive choice
        order = [
            source.index('fetch "$work/checksums.txt" checksums.txt "$tag"'),
            source.index("openssl pkeyutl -verify"),
            source.index("archive=$(awk"),
        ]
        assert order == sorted(order), "the manifest is verified before it is trusted"


    def test_no_step_declares_with_twice(self):
        """A duplicate `with:` is accepted by YAML readers and rejected by GitHub.

        It happened here: adding `toolchain:` above an existing `components:` left
        two `with:` keys, the workflow failed to start with zero jobs, and the
        required check simply never appeared.
        """
        yaml_files = [
            *sorted((ROOT / ".github" / "workflows").glob("*.yml")),
            *sorted((ROOT / ".github" / "actions").glob("*/action.yml")),
        ]
        self.assertTrue(yaml_files)
        for path in yaml_files:
            lines = path.read_text().splitlines()
            seen: list[int] = []
            for line in lines:
                indent = len(line) - len(line.lstrip())
                if line.lstrip().startswith("- "):
                    # a new list item is a new mapping; the same indent is fine there
                    seen = []
                if line.strip() == "with:":
                    assert indent not in seen, f"{path.name}: two `with:` blocks at one level"
                    seen = [i for i in seen if i < indent]
                    seen.append(indent)

    def test_desktop_toolchains_match_the_release_pin(self):
        # A stale nested override selected a different compiler after cd.
        pinned = (ROOT / "rust-toolchain.toml").read_text()
        release = re.search(r'channel\s*=\s*"([0-9.]+)"', pinned)
        self.assertIsNotNone(release)
        for path, key in (
            ("crates/melba/rust-toolchain.toml", "channel"),
            ("crates/melba/mise.toml", "version"),
            ("crates/melba-tui/rust-toolchain.toml", "channel"),
        ):
            with self.subTest(path=path):
                actual = re.search(rf'{key}\s*=\s*"([0-9.]+)"', (ROOT / path).read_text())
                self.assertIsNotNone(actual, path)
                self.assertEqual(actual.group(1), release.group(1), path)

    def test_the_release_toolchain_is_pinned(self):
        """A rebuilt tag must produce the same binaries, so the toolchain cannot float."""
        pinned = (ROOT / "rust-toolchain.toml").read_text()
        channel = re.search(r'channel\s*=\s*"([0-9.]+)"', pinned)
        assert channel, "rust-toolchain.toml must name an exact version"
        setup_action = (ROOT / ".github" / "actions" / "setup-rust" / "action.yml").read_text()
        self.assertIn("rust-toolchain.toml", setup_action)
        self.assertIn("dtolnay/rust-toolchain@", setup_action)
        self.assertIn("steps.pins.outputs.toolchain", setup_action)
        # Verify the action's version extractors resolve real semvers.
        extracted_toolchain = subprocess.run(
            ["bash", "-c", "sed -n 's/^channel = \"\\([^\"]*\\)\"/\\1/p' rust-toolchain.toml | head -1"],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
        self.assertEqual(extracted_toolchain, channel.group(1))
        extracted_about = subprocess.run(
            [
                "bash",
                "-c",
                "sed -n 's/.*cargo install cargo-about --version \\([0-9][0-9.]*\\).*/\\1/p' packaging/install-deps.sh | head -1",
            ],
            cwd=ROOT,
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
        self.assertRegex(extracted_about, r"^\d+\.\d+\.\d+$")
        for path in sorted((ROOT / ".github" / "workflows").glob("*.yml")):
            workflow = path.read_text()
            self.assertNotIn(
                "dtolnay/rust-toolchain@",
                workflow,
                f"{path.name} should use ./.github/actions/setup-rust instead of duplicating toolchain setup",
            )


if __name__ == "__main__":
    unittest.main()


class ReleaseVersionLock(unittest.TestCase):
    """A version bump has to reach every lock file the build uses.

    `crates/melba` is its own workspace with its own `Cargo.lock`; bumping only the
    outer one left that lock naming 0.3.27, and `cargo fetch --locked` failed in
    CI — on every job that fetches, which read as four unrelated failures.
    """

    def test_every_lock_file_names_the_manifest_version(self):
        root = ROOT
        pairs = [
            (root / "Cargo.toml", root / "Cargo.lock", "melbad"),
            (
                root / "crates" / "melba" / "Cargo.toml",
                root / "crates" / "melba" / "Cargo.lock",
                "melba",
            ),
            (
                root / "crates" / "melba-tui" / "Cargo.toml",
                root / "crates" / "melba-tui" / "Cargo.lock",
                "melba-tui",
            ),
        ]
        for manifest, lock, package in pairs:
            version = None
            for line in manifest.read_text().splitlines():
                if line.startswith("version = "):
                    version = line.split('"')[1]
                    break
            self.assertIsNotNone(version, f"{manifest}: no version")
            text = lock.read_text()
            marker = f'name = "{package}"\nversion = "{version}"'
            self.assertIn(
                marker,
                text,
                f"{lock.name} does not name {package} {version}; run cargo update "
                f"--manifest-path {manifest}",
            )

    def test_release_helper_check_passes_for_repo(self):
        import importlib.util

        spec = importlib.util.spec_from_file_location("ci_release", ROOT / "ci" / "release.py")
        assert spec and spec.loader
        release = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(release)

        self.assertEqual(release.check_repo(ROOT), [])

    def test_release_helper_catches_drift_and_applies_pins_consistently(self):
        import importlib.util
        import shutil
        import tempfile

        spec = importlib.util.spec_from_file_location("ci_release", ROOT / "ci" / "release.py")
        assert spec and spec.loader
        release = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(release)

        with tempfile.TemporaryDirectory(prefix="melba-release-guard-") as td:
            fake = Path(td)
            for rel in (
                "Cargo.toml",
                "Cargo.lock",
                "crates/melba/Cargo.toml",
                "crates/melba/Cargo.lock",
                "crates/melba-tui/Cargo.toml",
                "crates/melba-tui/Cargo.lock",
                "crates/melba/nix/paired-release.nix",
                "packaging/PKGBUILD",
                "packaging/.SRCINFO",
                "packaging/aur-bin/PKGBUILD",
                "packaging/aur-bin/.SRCINFO",
                "docs/installation.md",
                "docs/updates.md",
            ):
                dst = fake / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(ROOT / rel, dst)

            self.assertEqual(release.check_repo(fake), [])

            # Drift in packaging/PKGBUILD is caught.
            pkg = fake / "packaging" / "PKGBUILD"
            pkg.write_text(pkg.read_text().replace("pkgver=", "pkgver=9.9.9#", 1))
            errs = release.check_repo(fake)
            self.assertTrue(any("source versions disagree" in e for e in errs), errs)

            # Restore and verify apply_published_pins keeps AUR + Nix + .SRCINFO in lockstep.
            shutil.copy2(ROOT / "packaging" / "PKGBUILD", pkg)
            x64_hex = "11" * 32
            arm_hex = "22" * 32
            release.apply_published_pins(fake, "9.8.7", x64_hex, arm_hex)
            self.assertEqual(release.check_repo(fake), [])

            # Tampering with only the Nix hash is caught immediately.
            nix = fake / "crates" / "melba" / "nix" / "paired-release.nix"
            nix.write_text(nix.read_text().replace(release.hex_to_sri(x64_hex), "sha256-AAAA"))
            errs = release.check_repo(fake)
            self.assertTrue(any("x86_64 hash mismatch" in e for e in errs), errs)


class ReleaseChannelPublishing(unittest.TestCase):
    def test_release_version_contract_accepts_stable_and_alpha_only(self):
        script = ROOT / "ci" / "release-version.sh"
        for version, expected in (
            ("0.3.30", "stable"),
            ("0.4.0", "stable"),
            ("0.4.0-alpha.0", "alpha"),
            ("0.4.0-alpha.1", "alpha"),
            ("0.4.0-alpha.12", "alpha"),
        ):
            out = subprocess.run(
                ["bash", str(script), version],
                capture_output=True,
                text=True,
            )
            self.assertEqual(out.returncode, 0, (version, out.stderr))
            self.assertEqual(out.stdout.strip(), expected)

        for bad in (
            "v0.4.0",
            "0.4.0-beta.1",
            "0.4.0-rc.1",
            "0.4.0-alpha",
            "0.4.0-alpha.01",
            "04.0.0",
            "0.4.0+build",
            "0.4.0-alpha.1/../x",
        ):
            out = subprocess.run(
                ["bash", str(script), bad],
                capture_output=True,
                text=True,
            )
            self.assertEqual(out.returncode, 2, (bad, out.stdout, out.stderr))

    def test_prepare_signed_release_delegates_version_check_for_alpha(self):
        syntax = subprocess.run(
            ["bash", "-n", str(ROOT / "ci" / "prepare_signed_release.sh")],
            capture_output=True,
            text=True,
        )
        self.assertEqual(syntax.returncode, 0, syntax.stderr)
        env = {k: v for k, v in __import__("os").environ.items() if k != "MELBA_SIGNING_KEY_PEM"}
        out = subprocess.run(
            ["bash", str(ROOT / "ci" / "prepare_signed_release.sh"), "/tmp/does-not-exist", "0.4.0-alpha.1"],
            capture_output=True,
            text=True,
            env=env,
        )
        # Fails on missing key (exit 1), not invalid version (exit 2).
        self.assertEqual(out.returncode, 1, out.stderr)
        self.assertIn("MELBA_SIGNING_KEY_PEM is absent", out.stderr)

    def test_release_publish_keeps_alpha_off_latest_and_smokes_the_published_tag(self):
        text = (ROOT / ".github" / "workflows" / "release-publish.yml").read_text(encoding="utf-8")
        self.assertIn("bash ci/release-version.sh", text)
        self.assertIn("--prerelease", text)
        self.assertIn("--latest=false", text)
        self.assertIn('install-release.sh --no-alac --version "$TAG"', text)
        self.assertIn("checks: read", text)
        for check in ("gates", "windows-check", "cargo-audit", "gitleaks"):
            self.assertIn(f'"{check}"', text)

    def test_install_release_escapes_desktop_exec_for_special_paths(self):
        source = text()
        match = re.search(r"desktop_exec=\$\(printf '%s' \"\$root/melba\" \| (sed '[^']+')\)", source)
        self.assertIsNotNone(match, "install-release.sh must escape desktop_exec with sed")
        sed_cmd = match.group(1)

        tricky_path = r'/opt/my "melba" $dir`100%\bin/melba'
        out = subprocess.run(
            ["sh", "-c", f'printf "%s" "$1" | {sed_cmd}', "_", tricky_path],
            capture_output=True,
            text=True,
            check=True,
        )
        escaped = out.stdout
        # Reverse desktop-entry string unescaping (`\\` -> `\`), then Exec quoted-arg unescaping.
        def unescape_desktop_string(val: str) -> str:
            res, i = [], 0
            while i < len(val):
                if val[i] == "\\" and i + 1 < len(val):
                    self.assertEqual(val[i + 1], "\\", f"illegal desktop string escape in {val!r}")
                    res.append("\\")
                    i += 2
                else:
                    res.append(val[i])
                    i += 1
            return "".join(res)

        def unescape_exec_quoted(val: str) -> str:
            res, i = [], 0
            while i < len(val):
                if val[i] == "\\" and i + 1 < len(val):
                    self.assertIn(val[i + 1], '"$`\\', f"unexpected Exec escape in {val!r}")
                    res.append(val[i + 1])
                    i += 2
                else:
                    res.append(val[i])
                    i += 1
            return "".join(res)

        step1 = unescape_desktop_string(escaped)
        step2 = unescape_exec_quoted(step1).replace("%%", "%")
        self.assertEqual(step2, tricky_path)

        validator = __import__("shutil").which("desktop-file-validate")
        if validator:
            with __import__("tempfile").TemporaryDirectory() as td:
                desktop = Path(td) / "melba.desktop"
                desktop.write_text(
                    "[Desktop Entry]\n"
                    "Type=Application\n"
                    "Name=Melba\n"
                    f'Exec=/usr/bin/env "{escaped}" %u\n'
                    "Icon=melba\n",
                    encoding="utf-8",
                )
                check = subprocess.run([validator, str(desktop)], capture_output=True, text=True)
                self.assertEqual(check.returncode, 0, check.stdout + check.stderr)
