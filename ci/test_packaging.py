#!/usr/bin/env python3
"""Exercise packaging hooks; the native-LTO guard links a tiny C/Rust fixture."""
import json
import os
from pathlib import Path
import shutil
import shlex
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
PKGBUILD = ROOT / "packaging/PKGBUILD"
CANONICAL_DESKTOP = ROOT / "crates/melba/packaging/melba.desktop"


def canonical_desktop_mime_line():
    """The scheme registration every install path must carry."""
    desktop = CANONICAL_DESKTOP.read_text()
    return next(line for line in desktop.splitlines() if line.startswith("MimeType="))


def notice_tool_stub(work, fakebin, env):
    """Stub the external scanner only; run the real rendering and receipt checks."""
    dependency = work / "dependency"
    dependency.mkdir()
    (dependency / "LICENSE").write_text("Copyright fixture author — preserve me\nOriginal permission text\n")
    env["NOTICE_FIXTURE_DIR"] = str(dependency)
    tool = fakebin / "cargo-about"
    tool.write_text('''#!/usr/bin/env python3
import json, os, pathlib, sys
if "--version" in sys.argv:
    print("cargo-about 0.8.4"); sys.exit(0)
if os.environ.get("ABOUT_FAIL"):
    print("fixture: original notice is missing", file=sys.stderr); sys.exit(1)
directory = pathlib.Path(os.environ["NOTICE_FIXTURE_DIR"])
package = {"id": "registry+fixture#dependency@1.0.0", "name": "dependency", "version": "1.0.0",
           "source": "registry+fixture", "manifest_path": str(directory / "Cargo.toml")}
print(json.dumps({"crates": [{"package": package}], "licenses": [{"id": "MIT",
    "text": (directory / "LICENSE").read_text(), "source_path": str(directory / "LICENSE"),
    "used_by": [{"crate": package}]}]}))
''')
    tool.chmod(0o755)


class PackagingTests(unittest.TestCase):
    def setUp(self):
        # Keep native compiler output off the host's memory-backed /tmp.
        cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "melba-packaging-tests"
        cache.mkdir(parents=True, exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(prefix="melba-packaging-", dir=cache)
        self.addCleanup(self.tmp.cleanup)
        self.work = Path(self.tmp.name)
        self.srcdir = self.work / "src"
        self.checkout = self.srcdir / "melba"
        self.checkout.mkdir(parents=True)
        self.env = {
            **os.environ,
            "CARCH": "x86_64",
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": "/dev/null",
            "GIT_AUTHOR_NAME": "Packaging test",
            "GIT_AUTHOR_EMAIL": "test@example.invalid",
            "GIT_COMMITTER_NAME": "Packaging test",
            "GIT_COMMITTER_EMAIL": "test@example.invalid",
        }
        self.git("init", "-q")
        self.commit()

    def git(self, *args):
        return subprocess.run(
            ["git", "-C", str(self.checkout), *args], env=self.env,
            check=True, text=True, capture_output=True,
        ).stdout.strip()

    def commit(self):
        self.git("-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "fixture")

    def hook(self, name, *, pipefail=False):
        # Do not rely on makepkg (or a developer's shell) enabling pipefail.
        return subprocess.run(
            ["bash", "-c", 'set -e; ' + ('set -o pipefail; ' if pipefail else '')
             + 'source "$1"; srcdir=$2; pkgdir=$3; ' + name,
             "bash", str(PKGBUILD), str(self.srcdir), str(self.work / "pkg")],
            env=self.env, text=True, capture_output=True,
        )

    @unittest.skipUnless(
        shutil.which("gcc") and shutil.which("ar") and shutil.which("rustc")
        and Path("/usr/share/makepkg/buildenv/lto.sh").is_file(),
        "native-LTO integration requires GCC, Rust and makepkg's buildenv helpers",
    )
    def test_native_archive_links_with_rust_under_makepkg_lto_defaults(self):
        # Rust's lld needs native machine code, not GCC-LTO-only archives.
        flags = subprocess.run(
            ["bash", "-c", 'set -e; CARCH=x86_64; CFLAGS=-O2; CXXFLAGS=-O2; LDFLAGS=; '
             'LTOFLAGS=-flto; OPTIONS=(lto); options=(); source "$1"; '
             'source /usr/share/makepkg/buildenv/lto.sh; buildenv_lto; printf "%s" "$CFLAGS"',
             "bash", str(PKGBUILD)], check=True, text=True, capture_output=True,
        ).stdout
        (self.work / "native.c").write_text("int native_sentinel(void) { return 42; }\n")
        (self.work / "main.rs").write_text(
            'extern "C" { fn native_sentinel() -> i32; }\n'
            'fn main() { println!("{}", unsafe { native_sentinel() }); }\n')
        subprocess.run(["gcc", *shlex.split(flags), "-c", "native.c", "-o", "native.o"],
                       cwd=self.work, check=True, capture_output=True)
        subprocess.run(["ar", "crs", "libnative.a", "native.o"],
                       cwd=self.work, check=True, capture_output=True)
        linked = subprocess.run(
            ["rustc", "--edition=2021", "-C", "link-arg=-fuse-ld=lld", "main.rs",
             "-L", "native=.", "-l", "static=native", "-o", "roundtrip"],
            cwd=self.work, text=True, capture_output=True,
        )
        self.assertEqual(linked.returncode, 0, linked.stderr)
        result = subprocess.run([str(self.work / "roundtrip")], check=True,
                                text=True, capture_output=True)
        self.assertEqual(result.stdout, "42\n")

    def test_makepkg_vcs_alias_matches_hook_checkout_directory(self):
        # makepkg picks the repository basename ("melba") unless the source
        # uses an explicit VCS alias so the checkout directory is predictable.
        result = subprocess.run(
            ["bash", "-c", 'source "$1"; printf "%s\\n" "${source[@]}"',
             "bash", str(PKGBUILD)],
            env=self.env, capture_output=True, text=True, check=True,
        )
        sources = result.stdout.splitlines()
        self.assertEqual(len(sources), 1)
        self.assertEqual(
            sources[0], "melba::git+https://github.com/nekomario28/melba",
        )
        self.assertEqual(sources[0].split("::", 1)[0], self.checkout.name)

    def test_pkgver_without_tags(self):
        # A git-describe pipeline once hid failure and returned an empty version.
        count = self.git("rev-list", "--count", "HEAD")
        sha = self.git("rev-parse", "--short", "HEAD")
        for pipefail in (False, True):
            with self.subTest(pipefail=pipefail):
                result = self.hook("pkgver", pipefail=pipefail)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout.strip(), f"0.3.1.r{count}.{sha}")

    def test_pkgver_tracks_tags_and_commits(self):
        for tag, annotated in (("v0.3.0", False), ("v0.4.0", True)):
            with self.subTest(annotated=annotated):
                self.git("-c", "tag.gpgsign=false", "tag",
                         *(["-a", "-m", "release"] if annotated else []), tag)
                for count in (0, 1):
                    if count:
                        self.commit()
                    sha = self.git("rev-parse", "--short", "HEAD")
                    result = self.hook("pkgver")
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(result.stdout.strip(), f"{tag[1:]}.{count}.g{sha}")

    def test_package_stages_build_outputs_even_with_custom_cargo_target(self):
        # Stub only Cargo, the external build boundary; run the real hooks/install/sed.
        fakebin = self.work / "bin"
        fakebin.mkdir()
        cargo = fakebin / "cargo"
        cargo.write_text('''#!/usr/bin/env python3
import json, os, pathlib, sys
args = sys.argv[1:]
with open(os.environ["CARGO_TRACE"], "a") as log:
    log.write(json.dumps(args) + "\\n")
if args[0] == "build":
    name = args[args.index("--bin") + 1] if "--bin" in args else "melba"
    triple = args[args.index("--target") + 1] if "--target" in args else os.environ.get("CARGO_BUILD_TARGET", "")
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", "target")) / triple / "release"
    target.mkdir(parents=True, exist_ok=True)
    (target / name).write_text(f"#!/bin/sh\\n# {name}\\nexit 0\\n")
''')
        cargo.chmod(0o755)
        notice_tool_stub(self.work, fakebin, self.env)
        self.env.update(
            PATH=f"{fakebin}:{os.environ['PATH']}",
            CARGO_TARGET_DIR=str(self.work / "external-target"),
            CARGO_BUILD_TARGET="aarch64-unknown-linux-gnu",
            CARGO_TRACE=str(self.work / "cargo.jsonl"),
        )
        license_dir = "usr/share/licenses/melba-git"
        assets = {
            "LICENSE-MIT": f"{license_dir}/LICENSE-MIT",
            "LICENSE-APACHE": f"{license_dir}/LICENSE-APACHE",
            "NOTICE.md": f"{license_dir}/NOTICE.md",
            "crates/melba/LICENSE": f"{license_dir}/melba-LICENSE",
            "crates/melba-tui/LICENSE": f"{license_dir}/melba-tui-LICENSE",
            "crates/melba-tui/licenses/LICENSE-rmpc.txt": f"{license_dir}/RMPC-LICENSE",
            "crates/melba-cdm/third_party/cdm-api/LICENSE": f"{license_dir}/cdm-api-LICENSE",
            "crates/melba/assets/fonts/Inter-LICENSE.txt": f"{license_dir}/Inter-LICENSE.txt",
            "crates/melba/assets/fonts/NotoEmoji-LICENSE.txt": f"{license_dir}/NotoEmoji-LICENSE.txt",
            "crates/melba/assets/icons/LICENSE.txt": f"{license_dir}/lucide-LICENSE.txt",
            "crates/melba/packaging/melba.desktop": "usr/share/applications/melba.desktop",
            "crates/melba/packaging/icons/melba.svg": "usr/share/icons/hicolor/scalable/apps/melba.svg",
        }
        for name in ["packaging/melbad.service", *assets, "packaging/licenses.py",
                     "Cargo.toml", "Cargo.lock", "crates/melba/Cargo.toml",
                     "crates/melba/Cargo.lock", "crates/melba-tui/Cargo.toml",
                     "crates/melba-tui/Cargo.lock", "crates/melba-cdm/Cargo.toml"]:
            dest = self.checkout / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, dest)
        shutil.copytree(ROOT / "packaging/licenses", self.checkout / "packaging/licenses")
        result = self.hook("prepare; build; check; package")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        pkg = self.work / "pkg"
        for name in ("melba", "melbad", "melba-tui"):
            binary = pkg / "usr/bin" / name
            self.assertEqual(binary.read_text(), f"#!/bin/sh\n# {name}\nexit 0\n")
            self.assertEqual(binary.stat().st_mode & 0o777, 0o755)
        for source, dest in assets.items():
            self.assertEqual((pkg / dest).read_bytes(), (ROOT / source).read_bytes())
        unit = (pkg / "usr/lib/systemd/user/melbad.service").read_text()
        self.assertIn("\nExecStart=/usr/bin/melbad serve\n", unit)
        self.assertNotIn(str(ROOT), unit)
        self.assertNotIn(".cargo/bin", unit)
        for name in ("melbad-THIRD-PARTY.txt", "melba-THIRD-PARTY.txt",
                     "melba-tui-THIRD-PARTY.txt", "receipt.json"):
            self.assertTrue((pkg / license_dir / name).is_file(), name)
        text = (pkg / license_dir / "melba-THIRD-PARTY.txt").read_text()
        self.assertIn("Copyright fixture author — preserve me", text)
        self.assertNotIn(str(self.work), text)
        # Repackaging must not bypass missing/corrupted/stale license artifacts.
        notice = self.srcdir / "third-party/melba-THIRD-PARTY.txt"
        lock = self.checkout / "Cargo.lock"
        for fault in ("missing", "corrupt", "stale"):
            with self.subTest(fault=fault):
                path = lock if fault == "stale" else notice
                original = path.read_bytes()
                if fault == "missing":
                    path.unlink()
                else:
                    path.write_bytes(b"changed")
                try:
                    rejected = self.hook("package")
                    self.assertNotEqual(rejected.returncode, 0, rejected.stdout + rejected.stderr)
                    self.assertIn("licenses:", rejected.stderr)
                finally:
                    path.write_bytes(original)
        commands = [json.loads(line) for line in (self.work / "cargo.jsonl").read_text().splitlines()]
        tests = [args for args in commands if args[0] == "test"]
        self.assertTrue(any("melbad" in args for args in tests), commands)
        self.assertTrue(any("crates/melba/Cargo.toml" in args for args in tests), commands)
        self.assertTrue(any("crates/melba-tui/Cargo.toml" in args for args in tests), commands)


class LicensesTests(unittest.TestCase):
    """`licenses.py --graphs` keeps the shipped graphs and the in-development
    melba-tui graph separate, so release inputs never require the TUI crate."""

    GRAPHS = {
        "melbad": ["Cargo.toml", "Cargo.lock", "LICENSE-MIT", "LICENSE-APACHE",
                   "crates/melba-cdm/third_party/cdm-api/LICENSE"],
        "melba": ["crates/melba/Cargo.toml", "crates/melba/LICENSE",
                  "crates/melba/assets/fonts/Inter-LICENSE.txt",
                  "crates/melba/assets/fonts/NotoEmoji-LICENSE.txt",
                  "crates/melba/assets/icons/LICENSE.txt"],
        "melba-tui": ["crates/melba-tui/Cargo.toml", "crates/melba-tui/LICENSE",
                      "crates/melba-tui/licenses/LICENSE-rmpc.txt"],
    }

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="melba-licenses-")
        self.addCleanup(self.tmp.cleanup)
        self.work = Path(self.tmp.name)
        self.fakebin = self.work / "bin"
        self.fakebin.mkdir()
        self.checkout = self.work / "checkout"
        self.env = {
            **os.environ,
            "PATH": f"{self.fakebin}:/usr/bin:/bin",
        }
        notice_tool_stub(self.work, self.fakebin, self.env)

    def licenses_checkout(self, *graphs):
        (self.checkout / "packaging").mkdir(parents=True)
        shutil.copyfile(ROOT / "packaging/licenses.py",
                        self.checkout / "packaging/licenses.py")
        shutil.copytree(ROOT / "packaging/licenses",
                        self.checkout / "packaging/licenses")
        for name in ["Cargo.toml", "Cargo.lock"]:
            shutil.copyfile(ROOT / name, self.checkout / name)
        for graph in graphs:
            for name in self.GRAPHS[graph]:
                if (self.checkout / name).exists():
                    continue
                dest = self.checkout / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(ROOT / name, dest)
        return self.checkout

    def licenses(self, checkout, *args):
        return subprocess.run(
            ["python3", "packaging/licenses.py", *args],
            cwd=checkout, env=self.env, text=True, capture_output=True,
        )

    def test_default_covers_exactly_the_shipped_graphs(self):
        # The shipped fixture has no crates/melba-tui and must not need one.
        checkout = self.licenses_checkout("melbad", "melba")
        out = self.work / "notices"
        result = self.licenses(checkout, str(out))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            sorted(path.name for path in out.iterdir()),
            ["melba-THIRD-PARTY.txt", "melbad-THIRD-PARTY.txt", "receipt.json"],
        )
        receipt = json.loads((out / "receipt.json").read_text())
        self.assertEqual(receipt["graphs"], ["melbad", "melba"])

    def test_graphs_melba_tui_covers_only_the_tui_bundle(self):
        checkout = self.licenses_checkout("melba-tui")
        out = self.work / "notices-tui"
        result = self.licenses(checkout, str(out), "--graphs", "melba-tui")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            sorted(path.name for path in out.iterdir()),
            ["melba-tui-THIRD-PARTY.txt", "receipt.json"],
        )
        self.assertIn("melba-tui", result.stdout)

    def test_check_rejects_a_different_graph_set(self):
        checkout = self.licenses_checkout("melbad", "melba", "melba-tui")
        out = self.work / "notices"
        result = self.licenses(checkout, str(out))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        checked = self.licenses(checkout, str(out), "--check", "--graphs", "melba-tui")
        self.assertNotEqual(checked.returncode, 0, checked.stdout + checked.stderr)
        self.assertIn("graphs", checked.stderr)
        checked = self.licenses(checkout, str(out), "--check")
        self.assertEqual(checked.returncode, 0, checked.stdout + checked.stderr)

    def test_unknown_graph_is_rejected(self):
        checkout = self.licenses_checkout("melbad", "melba")
        result = self.licenses(checkout, str(self.work / "notices"),
                               "--graphs", "melba-gtk")
        self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("unknown license graphs", result.stderr)


class InstallerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="melba-install-")
        self.addCleanup(self.tmp.cleanup)
        self.work = Path(self.tmp.name)
        self.fakebin = self.work / "bin"
        self.fakebin.mkdir()
        self.root = self.work / "cargo home"
        self.env = {
            **os.environ,
            "PATH": f"{self.fakebin}:/usr/bin:/bin",
            "HOME": str(self.work / "home"),
            "CARGO_HOME": str(self.root),
            "CARGO_INSTALL_ROOT": str(self.root),
            "XDG_DATA_HOME": str(self.work / "data"),
            "XDG_CONFIG_HOME": str(self.work / "config"),
            "XDG_BIN_HOME": str(self.work / "bin"),
            "CARGO_TRACE": str(self.work / "cargo.log"),
            "SYSTEMCTL_TRACE": str(self.work / "systemctl.log"),
            "MELBA_INSTALL_AUTO_DEPS": "0",
        }
        notice_tool_stub(self.work, self.fakebin, self.env)
        self.stub("pkg-config", '#!/bin/sh\nexit 0\n')
        self.stub("rustc", '#!/bin/sh\necho "rustc 1.99.0 (fixture)"\n')
        self.stub("cmake", '#!/bin/sh\nexit 0\n')
        self.stub("xdg-open", '#!/bin/sh\nexit 0\n')
        self.stub("systemctl", '#!/bin/sh\nprintf "%s\\n" "$*" >> "$SYSTEMCTL_TRACE"\n')
        self.stub("cargo", '''#!/usr/bin/env python3
import os, pathlib, shutil, sys
args = sys.argv[1:]
with open(os.environ["CARGO_TRACE"], "a") as log:
    log.write(" ".join(args) + "\\n")
if args[0] != "install":
    sys.exit(0)
if "cargo-about" in args:
    source = os.environ.get("CARGO_ABOUT_SEED")
    if not source:
        sys.exit("fixture: cargo-about seed not provided")
    binary = pathlib.Path(os.environ["CARGO_HOME"]) / "bin" / "cargo-about"
    binary.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, binary)
    binary.chmod(0o755)
    sys.exit(0)
if os.environ.get("CARGO_FAIL_GUI") and "crates/melba" in args:
    print("fixture: GUI compilation failed", file=sys.stderr); sys.exit(1)
root = args[args.index("--root") + 1] if "--root" in args else os.environ["CARGO_INSTALL_ROOT"]
if "crates/melba-tui" in args:
    name = "melba-tui"
elif "crates/melba" in args:
    name = "melba"
else:
    name = "melbad"
binary = pathlib.Path(root) / "bin" / name
binary.parent.mkdir(parents=True, exist_ok=True)
version = os.environ.get("CARGO_FAKE_BAD_VERSION", "9.9.9") if name == "melbad" and os.environ.get("CARGO_BAD_MELBAD") else "0.0.0"
binary.write_text(f"#!/bin/sh\\nprintf '%s {version}\\n' {name}\\n")
binary.chmod(0o755)
''')

    def stub(self, name, body):
        path = self.fakebin / name
        path.write_text(body)
        path.chmod(0o755)

    def install(self, *args):
        # Existing assertions pin the Cargo development mode; the default
        # portable path has its own test below.
        return subprocess.run(
            ["/bin/sh", str(ROOT / "packaging/install.sh"), "--cargo", *args],
            cwd=self.work, env=self.env, text=True, capture_output=True,
        )

    def install_portable(self, *args):
        return subprocess.run(
            ["/bin/sh", str(ROOT / "packaging/install.sh"), "--portable", *args],
            cwd=self.work, env=self.env, text=True, capture_output=True,
        )

    def test_late_alac_setup_provisions_missing_cachyos_tools(self):
        # This same shell helper is embedded in melbad for wrapper setup.
        # Isolate PATH so an installed unzip on the CI runner does not hide
        # a missing system dependency.
        os_release = self.work / "os-release"
        os_release.write_text("ID=cachyos\nID_LIKE=arch\n")
        for program in ("bash", "curl", "file", "cc", "sed", "tr", "id"):
            self.fakebin.joinpath(program).symlink_to(shutil.which(program))
        self.env.update(PATH=str(self.fakebin),
                        MELBA_INSTALL_OS_RELEASE=str(os_release),
                        MELBA_INSTALL_AUTO_DEPS="1",
                        PACMAN_TRACE=str(self.work / "pacman.log"),
                        INSTALL_TEST_UNZIP=str(shutil.which("unzip")),
                        INSTALL_TEST_FAKEBIN=str(self.fakebin))
        self.stub("sudo", '#!/bin/sh\n"$@"\n')
        self.stub("pacman", '''#!/bin/sh
printf "%s\\n" "$*" >> "$PACMAN_TRACE"
/bin/ln -s "$INSTALL_TEST_UNZIP" "$INSTALL_TEST_FAKEBIN/unzip"
''')
        result = subprocess.run(
            ["/bin/sh", str(ROOT / "packaging/install-deps.sh"), "--alac"],
            env=self.env, text=True, capture_output=True,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("-S --needed --noconfirm unzip",
                      (self.work / "pacman.log").read_text())
        self.assertIn("Installing missing ALAC staging tools", result.stdout)

    def test_late_alac_setup_can_disable_package_provisioning(self):
        self.env["MELBA_INSTALL_AUTO_DEPS"] = "0"
        for program in ("bash", "curl", "file", "cc"):
            self.fakebin.joinpath(program).symlink_to(shutil.which(program))
        self.env["PATH"] = str(self.fakebin)
        result = subprocess.run(
            ["/bin/sh", str(ROOT / "packaging/install-deps.sh"), "--alac"],
            env=self.env, text=True, capture_output=True,
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("missing optional ALAC tools: unzip", result.stderr)
        self.assertFalse((self.work / "pacman.log").exists())

    def test_missing_cargo_about_is_bootstrapped_without_changing_host(self):
        seed = self.work / "cargo-about-seed"
        installed = self.fakebin / "cargo-about"
        seed.write_bytes(installed.read_bytes())
        installed.unlink()
        self.env["CARGO_ABOUT_SEED"] = str(seed)
        self.env["MELBA_INSTALL_AUTO_DEPS"] = "1"
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("Install cargo-about 0.8.4", result.stdout)
        self.assertTrue((self.root / "bin/cargo-about").is_file())
        self.assertIn("install cargo-about --version 0.8.4 --locked",
                      (self.work / "cargo.log").read_text())

    def test_wrong_cargo_about_version_is_rejected_when_auto_disabled(self):
        self.stub("cargo-about", '#!/bin/sh\necho "cargo-about 0.8.3"\n')
        self.env["MELBA_INSTALL_AUTO_DEPS"] = "0"
        result = self.install("--no-unit")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cargo-about 0.8.4 required", result.stderr)

    def test_rustup_without_default_toolchain_initializes_stable(self):
        marker = self.work / "rust-ready"
        self.env["RUST_READY"] = str(marker)
        self.env["MELBA_INSTALL_AUTO_DEPS"] = "1"
        self.stub("rustc", '#!/bin/sh\n[ -f "$RUST_READY" ] || exit 1\necho "rustc 1.99.0 (fixture)"\n')
        self.stub("rustup", '#!/bin/sh\n[ "$1" = default ] && [ "$2" = stable ] && touch "$RUST_READY"\n')
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(marker.is_file())
        self.assertIn("Configure Rust stable toolchain", result.stdout)

    def test_cachyos_missing_webkit_is_installed_with_pacman(self):
        os_release = self.work / "os-release"
        os_release.write_text("ID=cachyos\nID_LIKE=arch\n")
        marker = self.work / "webkit-ready"
        self.env.update(MELBA_INSTALL_AUTO_DEPS="1",
                        MELBA_INSTALL_OS_RELEASE=str(os_release),
                        WEBKIT_READY=str(marker),
                        PACMAN_TRACE=str(self.work / "pacman.log"))
        self.stub("pkg-config", '#!/bin/sh\n[ "$2" != webkit2gtk-4.1 ] || [ -f "$WEBKIT_READY" ]\n')
        self.stub("sudo", '#!/bin/sh\n"$@"\n')
        self.stub("pacman", '#!/bin/sh\nprintf "%s\n" "$*" >> "$PACMAN_TRACE"\ntouch "$WEBKIT_READY"\n')
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("Installing pacman packages: webkit2gtk-4.1", result.stdout)
        self.assertIn("-S --needed --noconfirm webkit2gtk-4.1",
                      (self.work / "pacman.log").read_text())

    def test_missing_webkit_fails_before_installing_anything(self):
        # An incomplete host must fail before Cargo spends minutes compiling.
        self.stub("pkg-config", '#!/bin/sh\n[ "$2" != webkit2gtk-4.1 ]\n')
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("missing system dev packages for: webkit2gtk-4.1", result.stderr)
        self.assertFalse((self.work / "cargo.log").exists())
        self.assertFalse((self.work / "config").exists())
        self.assertFalse((self.work / "data").exists())

    def test_missing_browser_launcher_fails_before_installing_anything(self):
        # Restrict PATH so a host's xdg-utils cannot hide a fresh-machine failure.
        (self.fakebin / "xdg-open").unlink()
        for program in ("dirname", "mkdir", "sed", "install", "python3"):
            (self.fakebin / program).symlink_to(shutil.which(program))
        self.env["PATH"] = str(self.fakebin)
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("xdg-open not found", result.stderr)
        self.assertFalse((self.work / "cargo.log").exists())
        self.assertFalse((self.work / "config").exists())
        self.assertFalse((self.work / "data").exists())

    def test_failed_notice_collection_does_not_replace_binaries(self):
        binary = self.root / "bin/melba"
        binary.parent.mkdir(parents=True)
        binary.write_text("old binary")
        self.env["ABOUT_FAIL"] = "1"
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("original notice is missing", result.stderr)
        self.assertEqual(binary.read_text(), "old binary")
        self.assertFalse((self.root / "bin/melbad").exists())
        self.assertTrue(all(line.startswith("fetch ") or line == "--version"
                            for line in (self.work / "cargo.log").read_text().splitlines()))
        self.assertFalse((self.work / "data").exists())
        self.assertFalse((self.work / "systemctl.log").exists())

    def test_gui_build_failure_keeps_notices_for_the_successful_daemon_install(self):
        gui = self.root / "bin/melba"
        gui.parent.mkdir(parents=True)
        gui.write_text("old GUI")
        old_notice = self.root / "share/licenses/melba/melba-THIRD-PARTY.txt"
        old_notice.parent.mkdir(parents=True)
        old_notice.write_text("old GUI copyright")
        self.env["CARGO_FAIL_GUI"] = "1"
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn("GUI compilation failed", result.stderr)
        self.assertTrue((self.root / "bin/melbad").is_file())
        notice = self.root / "share/licenses/melba/melbad-THIRD-PARTY.txt"
        self.assertIn("Copyright fixture author — preserve me", notice.read_text())
        self.assertEqual(gui.read_text(), "old GUI")
        self.assertEqual(old_notice.read_text(), "old GUI copyright")
        self.assertFalse((self.work / "systemctl.log").exists())

    def test_install_pairs_binaries_without_starting_an_independent_daemon(self):
        # A stale executable on PATH must never win over the just-installed one.
        self.stub("melbad", '#!/bin/sh\nexit 99\n')
        for _ in range(2):
            result = self.install()
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            unit = (self.work / "config/systemd/user/melbad.service").read_text()
            execstart = next(line.removeprefix("ExecStart=") for line in unit.splitlines()
                             if line.startswith("ExecStart="))
            self.assertEqual(shlex.split(execstart), ["/usr/bin/env", str(self.root / "bin/melbad"), "serve"])
            desktop = (self.work / "data/applications/melba.desktop").read_text()
            command = next(line.removeprefix("Exec=") for line in desktop.splitlines() if line.startswith("Exec="))
            self.assertEqual(shlex.split(command), ["/usr/bin/env", str(self.root / "bin/melba"), "%u"])
        calls = (self.work / "systemctl.log").read_text().splitlines()
        self.assertEqual(calls, ["--user daemon-reload"] * 2, "the desktop owns daemon startup; installation must not autoplay or create a login player")

    def test_default_portable_install_writes_marker_and_paths(self):
        portable = self.work / "portable"
        self.env["MELBA_PORTABLE_DIR"] = str(portable)
        result = self.install_portable("--no-unit")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        for name in ("melba", "melbad", "melba-tui", "melba-portable.txt"):
            self.assertTrue((portable / name).exists(), name)
        self.assertEqual((portable / "melba-portable.txt").read_text(), "melba-portable-v1\n")
        desktop = (self.work / "data/applications/melba.desktop").read_text()
        command = next(line.removeprefix("Exec=") for line in desktop.splitlines() if line.startswith("Exec="))
        self.assertEqual(shlex.split(command), ["/usr/bin/env", str(portable / "melba"), "%u"])
        self.assertEqual((self.work / "bin/melba").resolve(), portable / "melba")
        self.assertEqual((self.work / "bin/melbad").resolve(), portable / "melbad")
        self.assertEqual((self.work / "bin/melba-tui").resolve(), portable / "melba-tui")
        self.assertTrue((portable / "share/licenses/melba/melba-tui-THIRD-PARTY.txt").is_file())
        self.assertTrue((portable / "share/licenses/melba/RMPC-LICENSE").is_file())

    def test_no_tui_skips_tui_install(self):
        portable = self.work / "portable-no-tui"
        self.env["MELBA_PORTABLE_DIR"] = str(portable)
        result = self.install_portable("--no-unit", "--no-tui")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue((portable / "melba").exists())
        self.assertTrue((portable / "melbad").exists())
        self.assertFalse((portable / "melba-tui").exists())
        self.assertFalse((self.work / "bin/melba-tui").exists())

    def test_fish_portable_install_registers_universal_path(self):
        self.env["SHELL"] = "/usr/bin/fish"
        self.env["FISH_TRACE"] = str(self.work / "fish.log")
        self.stub("fish", '#!/bin/sh\nprintf "%s\n" "$*" >> "$FISH_TRACE"\n')
        result = self.install_portable("--no-unit")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("fish_add_path -U --",
                      (self.work / "fish.log").read_text())

    def test_portable_install_rolls_back_both_on_version_mismatch(self):
        portable = self.work / "portable"
        portable.mkdir()
        (portable / "melba").write_text("old melba\n")
        (portable / "melbad").write_text("old melbad\n")
        (portable / "melba-portable.txt").write_text("melba-portable-v1\n")
        self.env["MELBA_PORTABLE_DIR"] = str(portable)
        self.env["CARGO_BAD_MELBAD"] = "1"
        result = self.install_portable("--no-unit")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual((portable / "melba").read_text(), "old melba\n")
        self.assertEqual((portable / "melbad").read_text(), "old melbad\n")
        self.assertEqual((portable / "melba-portable.txt").read_text(), "melba-portable-v1\n")

    def test_invalid_options_fail_before_build(self):
        for args in (("--unknown",), ("--no-unit", "extra")):
            with self.subTest(args=args):
                result = self.install(*args)
                self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
                self.assertFalse((self.work / "cargo.log").exists())

    @unittest.skipUnless(shutil.which("gio"), "gio (libglib2.0-bin) is required")
    def test_desktop_launch_handles_special_install_paths(self):
        # Feed the generated Exec line to its real consumer, not a shell approximation.
        self.root = self.work / 'cargo space % $dollar "quote" \\ slash & | `tick`'
        marker = self.work / "launched"
        self.env.update(CARGO_HOME=str(self.root), CARGO_INSTALL_ROOT=str(self.root),
                        LAUNCH_MARKER=str(marker))
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        (self.root / "bin/melba").write_text('#!/bin/sh\nprintf launched > "$LAUNCH_MARKER"\n')
        desktop = self.work / "data/applications/melba.desktop"
        result = subprocess.run(["gio", "launch", str(desktop)], env=self.env,
                                text=True, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        deadline = time.monotonic() + 2
        while not marker.exists() and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertEqual(marker.read_text(), "launched")

    def test_no_unit_installs_desktop_without_touching_systemd(self):
        result = self.install("--no-unit")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue((self.root / "bin/melba").is_file())
        self.assertTrue((self.root / "bin/melbad").is_file())
        self.assertTrue((self.work / "data/applications/melba.desktop").is_file())
        for name in ("melbad-THIRD-PARTY.txt", "melba-THIRD-PARTY.txt"):
            text = (self.root / "share/licenses/melba" / name).read_text()
            self.assertIn("Copyright fixture author — preserve me", text)
        spotifast = self.root / "share/licenses/melba/SPOTIFAST-LICENSE"
        self.assertTrue(spotifast.is_file())
        self.assertIn("Carmine Paolino", spotifast.read_text())
        self.assertTrue((self.root / "share/licenses/melba/receipt.json").is_file())
        self.assertFalse((self.work / "systemctl.log").exists())
        self.assertFalse((self.work / "config").exists())



class ReleaseInstallerTests(unittest.TestCase):
    """The public release path must not require Cargo or git."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="melba-release-test-")
        self.addCleanup(self.tmp.cleanup)
        self.work = Path(self.tmp.name)
        self.fakebin = self.work / "fakebin"
        self.fakebin.mkdir()
        self.env = {
            **os.environ,
            "HOME": str(self.work / "home"),
            "XDG_BIN_HOME": str(self.work / "home/.local/bin"),
            "XDG_DATA_HOME": str(self.work / "data"),
            "MELBA_PORTABLE_DIR": str(self.work / "portable"),
            "MELBA_INSTALL_AUTO_DEPS": "0",
            "SHELL": "/bin/sh",
            "OPENSSL_TRACE": str(self.work / "openssl.log"),
            "PATH": f"{self.fakebin}:/usr/bin:/bin",
        }
        target = "x86_64-unknown-linux-gnu"
        self.archive = f"melba-v0.3.12-{target}.tar.gz"
        folder = self.work / self.archive.removesuffix(".tar.gz")
        self.folder = folder
        folder.mkdir()
        for name in ("melba", "melbad"):
            binary = folder / name
            binary.write_text(
                f"#!/bin/sh\nprintf '{name} 0.3.12'\n"
            )
            binary.chmod(0o755)
        (folder / "melba-portable.txt").write_text("melba-portable-v1\n")
        # New signed archives carry the icon and the canonical desktop entry;
        # the installer must derive the installed entry from the payload.
        shutil.copyfile(ROOT / "crates/melba/packaging/icons/melba.svg", folder / "melba.svg")
        shutil.copyfile(CANONICAL_DESKTOP, folder / "melba.desktop")
        for notice in ("NOTICE.md", "LICENSE-MIT", "LICENSE-APACHE",
                       "SPOTIFAST-LICENSE", "melba-THIRD-PARTY.txt",
                       "melbad-THIRD-PARTY.txt", "receipt.json"):
            (folder / notice).write_text(f"fixture {notice}\n")
        self.repack()
        (self.work / "checksums.txt.sig").write_bytes(bytes(64))
        self.env["RELEASE_FIXTURE"] = str(self.work)
        self.stub("curl", '''#!/usr/bin/env python3
import os, pathlib, shutil, sys
args = sys.argv[1:]
out = pathlib.Path(args[args.index("-o") + 1])
file = args[args.index("-o") - 1].rsplit("/", 1)[-1]
shutil.copyfile(pathlib.Path(os.environ["RELEASE_FIXTURE"]) / file, out)
''')
        self.stub("openssl", '''#!/usr/bin/env python3
import os, sys
with open(os.environ["OPENSSL_TRACE"], "a") as out:
    out.write(" ".join(sys.argv[1:]) + "\\n")
if os.environ.get("OPENSSL_FAIL"):
    sys.exit(1)
''')

    def stub(self, name, body):
        p = self.fakebin / name
        p.write_text(body)
        p.chmod(0o755)

    def repack(self):
        """Rebuild the fixture archive and its signed checksum after an edit."""
        import hashlib
        import tarfile
        with tarfile.open(self.work / self.archive, "w:gz") as tar:
            tar.add(self.folder, arcname=self.folder.name)
        digest = hashlib.sha256((self.work / self.archive).read_bytes()).hexdigest()
        (self.work / "checksums.txt").write_text(f"{digest}  {self.archive}\n")

    def install(self, *flags):
        return subprocess.run(
            ["/bin/sh", str(ROOT / "packaging/install-release.sh"), *flags],
            env=self.env, cwd=self.work, text=True, capture_output=True,
        )

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_installs_verified_pair_without_rust_or_git(self):
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        root = self.work / "portable"
        for name in ("melba", "melbad"):
            self.assertTrue((root / name).is_file())
        self.assertEqual((root / "melba-portable.txt").read_text(), "melba-portable-v1\n")
        self.assertIn("-verify -rawin -pubin", (self.work / "openssl.log").read_text())
        self.assertIn("ALAC skipped", result.stdout)
        self.assertTrue((self.work / "data/applications/melba.desktop").is_file())
        self.assertEqual((self.work / "home/.local/bin/melba").resolve(), root / "melba")

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_installs_the_payload_desktop_entry(self):
        # The installed entry must be the shipped one, not a second copy that
        # silently loses lines such as the URL scheme registration.
        root = self.work / "portable"
        canonical = CANONICAL_DESKTOP.read_text()
        exec_line = f'Exec=/usr/bin/env "{root}/melba" %u\n'
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        installed = (self.work / "data/applications/melba.desktop").read_text()
        self.assertIn(canonical_desktop_mime_line() + "\n", installed)
        self.assertIn(exec_line, installed)
        expected = canonical.replace("Exec=melba %u\n", exec_line)
        self.assertNotEqual(expected, canonical, "the Exec line must be rewritten")
        self.assertEqual(installed, expected)

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_derives_the_entry_from_the_payload(self):
        # Only an entry derived from the shipped file keeps a line the inline
        # fallback never had; the equality check above cannot tell them apart.
        entry = self.folder / "melba.desktop"
        entry.write_text(entry.read_text() + "X-Melba-Fixture=from-payload\n")
        self.repack()
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        installed = (self.work / "data/applications/melba.desktop").read_text()
        self.assertIn("X-Melba-Fixture=from-payload\n", installed)

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_old_archive_entry_still_registers_schemes(self):
        # Archives predating melba.desktop keep the inline fallback, which must
        # register the same schemes as the canonical entry.
        (self.folder / "melba.desktop").unlink()
        self.repack()
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        installed = (self.work / "data/applications/melba.desktop").read_text()
        self.assertIn(canonical_desktop_mime_line() + "\n", installed)
        self.assertIn("StartupWMClass=melba\n", installed)

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_installs_missing_cachyos_runtime_packages(self):
        os_release = self.work / "os-release"
        os_release.write_text("ID=cachyos\nID_LIKE=arch\n")
        ready = self.work / "runtime-ready"
        self.env.update(MELBA_INSTALL_AUTO_DEPS="1",
                        MELBA_INSTALL_OS_RELEASE=str(os_release),
                        RUNTIME_READY=str(ready),
                        PACMAN_TRACE=str(self.work / "pacman.log"))
        self.stub("ldd", '#!/bin/sh\n[ -f "$RUNTIME_READY" ] || echo "libwebkit2gtk-4.1.so.0 => not found"\n')
        self.stub("sudo", '#!/bin/sh\n"$@"\n')
        self.stub("pacman", '#!/bin/sh\nprintf "%s\\n" "$*" >> "$PACMAN_TRACE"\ntouch "$RUNTIME_READY"\n')
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("webki"+"t2gtk-4.1", (self.work / "pacman.log").read_text())

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_chooses_legacy_alsa_package_when_apt_has_no_t64(self):
        os_release = self.work / "os-release"
        os_release.write_text("ID=ubuntu\nID_LIKE=debian\nVERSION_ID=22.04\n")
        ready = self.work / "alsa-ready"
        self.env.update(MELBA_INSTALL_AUTO_DEPS="1",
                        MELBA_INSTALL_OS_RELEASE=str(os_release),
                        RUNTIME_READY=str(ready),
                        APT_TRACE=str(self.work / "apt.log"))
        self.stub("ldd", '#!/bin/sh\n[ -f "$RUNTIME_READY" ] || echo "libasound.so.2 => not found"\n')
        self.stub("apt-cache", '#!/bin/sh\nexit 1\n')
        self.stub("sudo", '#!/bin/sh\n"$@"\n')
        self.stub("apt-get", '#!/bin/sh\nprintf "%s\\n" "$*" >> "$APT_TRACE"\ntouch "$RUNTIME_READY"\n')
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("install -y libasound2", (self.work / "apt.log").read_text())
        self.assertNotIn("libasound2t64", (self.work / "apt.log").read_text())

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_uses_t64_alsa_package_when_available(self):
        os_release = self.work / "os-release"
        os_release.write_text("ID=debian\nID_LIKE=debian\nVERSION_ID=13\n")
        ready = self.work / "alsa-ready"
        self.env.update(MELBA_INSTALL_AUTO_DEPS="1",
                        MELBA_INSTALL_OS_RELEASE=str(os_release),
                        RUNTIME_READY=str(ready),
                        APT_TRACE=str(self.work / "apt.log"))
        self.stub("ldd", '#!/bin/sh\n[ -f "$RUNTIME_READY" ] || echo "libasound.so.2 => not found"\n')
        self.stub("apt-cache", '#!/bin/sh\nexit 0\n')
        self.stub("sudo", '#!/bin/sh\n"$@"\n')
        self.stub("apt-get", '#!/bin/sh\nprintf "%s\\n" "$*" >> "$APT_TRACE"\ntouch "$RUNTIME_READY"\n')
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("install -y libasound2t64", (self.work / "apt.log").read_text())

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_refuses_missing_runtime_with_auto_deps_disabled(self):
        self.stub("ldd", '#!/bin/sh\necho "libwebkit2gtk-4.1.so.0 => not found"\n')
        result = self.install("--no-alac")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("automatic provisioning disabled", result.stderr)
        self.assertFalse((self.work / "portable/melba").exists())

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_rejects_old_glibc_before_installing_os_packages(self):
        self.env["MELBA_INSTALL_AUTO_DEPS"] = "1"
        self.stub("ldd", '#!/bin/sh\necho "libm.so.6: version GLIBC_2.43 not found"\n')
        self.stub("sudo", '#!/bin/sh\nexit 99\n')
        result = self.install("--no-alac")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("newer glibc", result.stderr)
        self.assertIn("Build from source", result.stderr)
        self.assertFalse((self.work / "portable/melba").exists())

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_refuses_invalid_publisher_signature_before_install(self):
        self.env["OPENSSL_FAIL"] = "1"
        result = self.install("--no-alac")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("publisher signature verification failed", result.stderr)
        self.assertFalse((self.work / "portable/melba").exists())

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_refuses_modified_archive(self):
        with (self.work / self.archive).open("ab") as out:
            out.write(b"tampered")
        result = self.install("--no-alac")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("signed checksum", result.stderr)
        self.assertFalse((self.work / "portable/melba").exists())

    @unittest.skipUnless(os.uname().machine == "x86_64", "fixture is x86_64")
    def test_release_installs_optional_melba_tui_and_notices_when_present(self):
        tui = self.folder / "melba-tui"
        tui.write_text("#!/bin/sh\nprintf 'melba-tui 0.1.0'\n")
        tui.chmod(0o755)
        for notice in ("MELBA-TUI-LICENSE", "RMPC-LICENSE", "melba-tui-THIRD-PARTY.txt"):
            (self.folder / notice).write_text(f"fixture {notice}\n")
        self.repack()
        result = self.install("--no-alac")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        root = self.work / "portable"
        self.assertTrue((root / "melba-tui").is_file())
        self.assertEqual(
            (self.work / "home/.local/bin/melba-tui").resolve(),
            (root / "melba-tui").resolve(),
        )
        for notice in ("MELBA-TUI-LICENSE", "RMPC-LICENSE", "melba-tui-THIRD-PARTY.txt"):
            self.assertTrue((root / "share/licenses/melba" / notice).is_file(), notice)

    def test_release_script_is_posix_shell_syntax(self):
        result = subprocess.run(
            ["/bin/sh", "-n", str(ROOT / "packaging/install-release.sh")],
            capture_output=True, text=True,
        )
        self.assertEqual(result.returncode, 0, result.stderr)


class ReleaseDesktopEntryDriftTests(unittest.TestCase):
    """The standalone installer runs without a checkout, so it carries its own
    copy of the entry for old archives; that copy must not drift again."""

    def fallback_heredoc(self):
        script = (ROOT / "packaging/install-release.sh").read_text()
        opener = 'cat >"$desktop" <<DESKTOP\n'
        self.assertIn(opener, script, "the fallback heredoc must stay for old archives")
        body = script.split(opener, 1)[1]
        self.assertIn("\nDESKTOP\n", body, "the fallback heredoc must be terminated")
        return body.split("\nDESKTOP\n", 1)[0].splitlines()

    def test_fallback_entry_matches_the_canonical_file(self):
        # Only the machine-specific lines may differ; a missing MimeType line
        # here is what made release installs skip URL scheme registration.
        def payload(lines):
            return [line for line in lines if not line.startswith(("Exec=", "Icon="))]

        fallback = payload(self.fallback_heredoc())
        self.assertEqual(payload(CANONICAL_DESKTOP.read_text().splitlines()), fallback)
        self.assertIn(canonical_desktop_mime_line(), fallback)


class PortableArchiveTests(unittest.TestCase):
    def test_package_portable_always_includes_the_marker(self):
        with tempfile.TemporaryDirectory(prefix="melba-portable-package-") as folder:
            work = Path(folder)
            melba = work / "melba"
            melbad = work / "melbad"
            melba.write_text("#!/bin/sh\nexit 0\n")
            melbad.write_text("#!/bin/sh\nexit 0\n")
            melba.chmod(0o755)
            melbad.chmod(0o755)
            notices = work / "notices"
            notices.mkdir()
            (notices / "melba-THIRD-PARTY.txt").write_text("melba notices")
            (notices / "melbad-THIRD-PARTY.txt").write_text("melbad notices")
            (notices / "receipt.json").write_text("{}")
            out = work / "out"
            result = subprocess.run(
                ["/bin/sh", str(ROOT / "packaging/package-portable.sh"),
                 str(out), "9.9.9", str(melba), str(melbad), "x86_64-unknown-linux-gnu",
                 str(notices)],
                text=True, capture_output=True,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            archive = out / "melba-v9.9.9-x86_64-unknown-linux-gnu.tar.gz"
            names = subprocess.run(["tar", "-tzf", str(archive)], check=True,
                                   text=True, capture_output=True).stdout.splitlines()
            stem = "melba-v9.9.9-x86_64-unknown-linux-gnu"
            self.assertIn(f"{stem}/melba-portable.txt", names)
            self.assertIn(f"{stem}/melba.svg", names)
            self.assertIn(f"{stem}/melba.desktop", names)
            self.assertIn(f"{stem}/melbad", names)
            self.assertIn(f"{stem}/SPOTIFAST-LICENSE", names)
            self.assertIn(f"{stem}/melba-THIRD-PARTY.txt", names)
            self.assertIn(f"{stem}/melbad-THIRD-PARTY.txt", names)
            self.assertIn(f"{stem}/receipt.json", names)
            self.assertIn("melbad-v9.9.9-x86_64-unknown-linux-gnu.tar.gz",
                          [p.name for p in out.iterdir()])
            # The daemon archive carries its own graph's notice.
            daemon = out / "melbad-v9.9.9-x86_64-unknown-linux-gnu.tar.gz"
            daemon_names = subprocess.run(["tar", "-tzf", str(daemon)], check=True,
                                          text=True, capture_output=True).stdout.splitlines()
            daemon_stem = "melbad-v9.9.9-x86_64-unknown-linux-gnu"
            self.assertIn(f"{daemon_stem}/melbad-THIRD-PARTY.txt", daemon_names)
            self.assertIn(f"{daemon_stem}/receipt.json", daemon_names)
            self.assertIn(f"{daemon_stem}/SPOTIFAST-LICENSE", daemon_names)

    def test_package_portable_bundles_optional_melba_tui_and_notices(self):
        with tempfile.TemporaryDirectory(prefix="melba-portable-tui-") as folder:
            work = Path(folder)
            melba = work / "melba"
            melbad = work / "melbad"
            tui = work / "melba-tui"
            for bin_path in (melba, melbad, tui):
                bin_path.write_text("#!/bin/sh\nexit 0\n")
                bin_path.chmod(0o755)
            notices = work / "notices"
            notices.mkdir()
            (notices / "melba-THIRD-PARTY.txt").write_text("melba notices")
            (notices / "melbad-THIRD-PARTY.txt").write_text("melbad notices")
            (notices / "receipt.json").write_text("{}")
            tui_notices = work / "notices-tui"
            tui_notices.mkdir()
            (tui_notices / "melba-tui-THIRD-PARTY.txt").write_text("tui notices")
            out = work / "out"
            env = {
                **os.environ,
                "MELBA_TUI_BIN": str(tui),
                "MELBA_TUI_NOTICES": str(tui_notices),
            }
            result = subprocess.run(
                ["/bin/sh", str(ROOT / "packaging/package-portable.sh"),
                 str(out), "9.9.9", str(melba), str(melbad), "x86_64-unknown-linux-gnu",
                 str(notices)],
                env=env, text=True, capture_output=True,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            archive = out / "melba-v9.9.9-x86_64-unknown-linux-gnu.tar.gz"
            names = subprocess.run(["tar", "-tzf", str(archive)], check=True,
                                   text=True, capture_output=True).stdout.splitlines()
            stem = "melba-v9.9.9-x86_64-unknown-linux-gnu"
            for member in ("melba-tui", "melba-tui-THIRD-PARTY.txt",
                           "MELBA-TUI-LICENSE", "RMPC-LICENSE"):
                self.assertIn(f"{stem}/{member}", names)
            # Fail closed when MELBA_TUI_BIN is requested without its notice bundle.
            bad = subprocess.run(
                ["/bin/sh", str(ROOT / "packaging/package-portable.sh"),
                 str(work / "out-missing"), "9.9.9", str(melba), str(melbad),
                 "x86_64-unknown-linux-gnu", str(notices)],
                env={**os.environ, "MELBA_TUI_BIN": str(tui),
                     "MELBA_TUI_NOTICES": str(work / "missing-tui")},
                text=True, capture_output=True,
            )
            self.assertNotEqual(bad.returncode, 0)
            self.assertIn("melba-tui-THIRD-PARTY.txt", bad.stderr)

    def test_package_portable_refuses_missing_notices(self):
        with tempfile.TemporaryDirectory(prefix="melba-portable-package-") as folder:
            work = Path(folder)
            melba = work / "melba"
            melbad = work / "melbad"
            melba.write_text("#!/bin/sh\nexit 0\n")
            melbad.write_text("#!/bin/sh\nexit 0\n")
            melba.chmod(0o755)
            melbad.chmod(0o755)
            result = subprocess.run(
                ["/bin/sh", str(ROOT / "packaging/package-portable.sh"),
                 str(work / "out"), "9.9.9", str(melba), str(melbad), "x86_64-unknown-linux-gnu",
                 str(work / "missing")],
                text=True, capture_output=True,
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("run ./ci/licenses.sh", result.stderr)


class WrapperStagingTests(unittest.TestCase):
    def test_staging_does_not_claim_to_verify_a_running_service(self):
        # Staging used to print live FairPlay/network success without running anything.
        with tempfile.TemporaryDirectory(prefix="melba-wrapper-stage-") as directory:
            work = Path(directory)
            payload = work / "payload"
            lib = payload / "rootfs/system/lib64"
            lib.mkdir(parents=True)
            (lib / "fixture.so").write_text("synthetic library; never loaded")
            (lib / "argv-scrub.so").write_text("synthetic preload; never loaded")
            tzdata = payload / "rootfs/system/usr/share/zoneinfo/tzdata"
            tzdata.parent.mkdir(parents=True)
            tzdata.write_text("synthetic timezone data")
            fakebin = work / "bin"
            fakebin.mkdir()
            marker = work / "unexpected-execution"
            for path in (payload / "wrapper", fakebin / "curl"):
                path.write_text('#!/bin/sh\nprintf invoked > "$EXECUTION_MARKER"\nexit 97\n')
                path.chmod(0o755)
            result = subprocess.run(
                ["bash", str(ROOT / "packaging/install-wrapper.sh"),
                 "--dir", str(payload), "--arch", "x86_64"],
                env={**os.environ, "PATH": f"{fakebin}:/usr/bin:/bin",
                     "HOME": str(work / "home"), "EXECUTION_MARKER": str(marker)},
                text=True, capture_output=True, timeout=10,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertFalse(marker.exists(), "staging must not execute the payload or fetch an APK")
            self.assertTrue((payload / "run").is_file())
            self.assertIn("not executed", result.stdout)
            self.assertNotIn("verified:", result.stdout)
            self.assertNotIn("real Apple network calls", result.stdout)


class NativePackageTests(unittest.TestCase):
    @staticmethod
    def _load_module():
        import importlib.util

        spec = importlib.util.spec_from_file_location(
            "package_native", ROOT / "packaging" / "package-native.py"
        )
        assert spec and spec.loader
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod

    @staticmethod
    def _make_portable_tarball(work: Path, version: str, target: str) -> Path:
        import tarfile

        stem = f"melba-v{version}-{target}"
        src = work / "portable_src" / stem
        src.mkdir(parents=True)
        for name, mode, content in (
            ("melba", 0o755, b"#!/bin/sh\necho melba\n"),
            ("melbad", 0o755, b"#!/bin/sh\necho melbad\n"),
            ("melba-tui", 0o755, b"#!/bin/sh\necho melba-tui\n"),
            ("melba-portable.txt", 0o644, b"melba-portable-v1\n"),
            ("melba.desktop", 0o644, b"[Desktop Entry]\nName=Melba\nExec=melba %u\n"),
            ("melba.svg", 0o644, b"<svg/>\n"),
            ("NOTICE.md", 0o644, b"Melba notice\n"),
            ("LICENSE-MIT", 0o644, b"MIT\n"),
            ("LICENSE-APACHE", 0o644, b"Apache-2.0\n"),
            ("SPOTIFAST-LICENSE", 0o644, b"Spotifast MIT\n"),
            ("MELBA-TUI-LICENSE", 0o644, b"TUI MIT\n"),
            ("RMPC-LICENSE", 0o644, b"BSD-3-Clause\n"),
            ("melba-THIRD-PARTY.txt", 0o644, b"gui notices\n"),
            ("melbad-THIRD-PARTY.txt", 0o644, b"daemon notices\n"),
            ("melba-tui-THIRD-PARTY.txt", 0o644, b"tui notices\n"),
            ("receipt.json", 0o644, b'{"schema":1}\n'),
        ):
            p = src / name
            p.write_bytes(content)
            p.chmod(mode)

        archive = work / f"{stem}.tar.gz"
        with tarfile.open(archive, "w:gz") as tf:
            tf.add(src, arcname=stem)
        return archive

    def test_deb_package_layout_control_and_determinism(self):
        import io
        import tarfile

        mod = self._load_module()
        cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "melba-packaging-tests"
        cache.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="native-deb-", dir=cache) as td:
            work = Path(td)
            archive = self._make_portable_tarball(work, "0.6.0-alpha.1", "x86_64-unknown-linux-gnu")
            out = work / "out"
            rc = mod.main([
                "--archive", str(archive),
                "--version", "0.6.0-alpha.1",
                "--out", str(out),
                "--format", "deb",
            ])
            self.assertEqual(rc, 0)
            deb = out / "melba_0.6.0~alpha.1_amd64.deb"
            self.assertTrue(deb.is_file())
            raw = deb.read_bytes()
            self.assertTrue(raw.startswith(b"!<arch>\n"))

            # Parse ar members
            pos = 8
            members = {}
            while pos < len(raw):
                hdr = raw[pos : pos + 60]
                self.assertEqual(hdr[58:60], b"`\n")
                name = hdr[:16].decode("ascii").strip()
                size = int(hdr[48:58].decode("ascii").strip())
                pos += 60
                members[name] = raw[pos : pos + size]
                pos += size + (size % 2)
            self.assertEqual(list(members.keys()), ["debian-binary", "control.tar.gz", "data.tar.gz"])
            self.assertEqual(members["debian-binary"], b"2.0\n")

            with tarfile.open(fileobj=io.BytesIO(members["control.tar.gz"]), mode="r:gz") as ctf:
                control = ctf.extractfile("./control").read().decode("utf-8")
                md5sums = ctf.extractfile("./md5sums").read().decode("utf-8")
            self.assertIn("Package: melba\n", control)
            self.assertIn("Version: 0.6.0~alpha.1-1\n", control)
            self.assertIn("Architecture: amd64\n", control)
            self.assertIn("libasound2t64 | libasound2", control)
            self.assertIn("usr/bin/melba\n", md5sums)
            self.assertNotIn("melba-portable.txt", md5sums)

            with tarfile.open(fileobj=io.BytesIO(members["data.tar.gz"]), mode="r:gz") as dtf:
                names = {m.name: m for m in dtf.getmembers()}
                for bin_path in ("./usr/bin/melba", "./usr/bin/melbad", "./usr/bin/melba-tui"):
                    self.assertIn(bin_path, names)
                    self.assertEqual(names[bin_path].mode, 0o755)
                self.assertIn("./usr/share/applications/melba.desktop", names)
                self.assertIn("./usr/share/icons/hicolor/scalable/apps/melba.svg", names)
                self.assertIn("./usr/share/licenses/melba/NOTICE.md", names)
                self.assertIn("./usr/share/doc/melba/copyright", names)
                unit = dtf.extractfile("./usr/lib/systemd/user/melbad.service").read().decode("utf-8")
                self.assertIn("ExecStart=/usr/bin/melbad serve", unit)
                self.assertFalse(any("melba-portable.txt" in n for n in names))

    def test_native_packager_rejects_path_traversal(self):
        import io
        import tarfile

        mod = self._load_module()
        cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "melba-packaging-tests"
        cache.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="native-bad-", dir=cache) as td:
            work = Path(td)
            bad = work / "melba-v0.5.3-x86_64-unknown-linux-gnu.tar.gz"
            with tarfile.open(bad, "w:gz") as tf:
                ti = tarfile.TarInfo("melba-v0.5.3-x86_64-unknown-linux-gnu/../../evil")
                ti.size = 3
                tf.addfile(ti, io.BytesIO(b"bad"))
            with self.assertRaisesRegex(ValueError, "unsafe archive path"):
                mod.extract_verified_portable(bad, "0.5.3", "x86_64-unknown-linux-gnu", work / "out")


if __name__ == "__main__":
    unittest.main(verbosity=2)
