# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Offline installer regression tests using real archives and stub downloads."""

import hashlib
import io
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import tempfile
import unittest


ROOT = Path(__file__).resolve().parent.parent


class InstallerCases:
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.assets = self.root / "assets"
        self.assets.mkdir()
        self.destination = self.root / "installed pair"
        self.env = dict(os.environ, PATH=str(self.bin) + os.pathsep + os.environ["PATH"],
                        GH_TOKEN="fixture", ASSETS=str(self.assets))
        self.env.pop("GITHUB_TOKEN", None)
        self.stub("curl", '''
case "$2" in
    *api.github.com*) printf '{\n "tag_name": "v1.2.3"\n}\n' ;;
    *) cp "$ASSETS/${2##*/}" "$4" ;;
esac
''')
        self.stub("gh", '''
case "$1" in
    --version) echo "gh version ${GH_VERSION:-2.108.0}" ;;
    auth) test "${GH_UNAUTHENTICATED:-}" != yes ;;
    release) cp "$ASSETS/$7" "$9/$7" ;;
    attestation) test "${FAIL_ATTESTATION:-}" != yes ;;
    *) exit 1 ;;
esac
''')
        self.archive = self.assets / f"vlie-1.2.3-{self.archive_platform}.tar.gz"
        with tarfile.open(self.archive, "w:gz") as archive:
            for name in ("vlie", "vlied"):
                body = b"#!/bin/sh\necho 'vlie 1.2.3'\n"
                entry = tarfile.TarInfo(name)
                entry.size = len(body)
                entry.mode = 0o755
                archive.addfile(entry, io.BytesIO(body))
        digest = hashlib.sha256(self.archive.read_bytes()).hexdigest()
        (self.assets / "SHA256SUMS").write_text(f"{digest}  {self.archive.name}\n")

    def stub(self, name, body):
        script = self.bin / name
        script.write_text("#!/bin/sh\nset -eu\n" + body + "\n")
        script.chmod(0o755)

    def test_verified_pair_and_explicit_reinstall(self):
        result = self.install("--version", "1.2.3")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(subprocess.check_output([self.destination / "vlie", "version"], text=True).strip(), "vlie 1.2.3")
        self.assertTrue((self.destination / "vlied").is_file())
        self.assertEqual(self.install("--version", "1.2.3").returncode, 0)

    def test_corruption_and_attestation_failure_leave_destination_absent(self):
        self.env["FAIL_ATTESTATION"] = "yes"
        result = self.install("--version", "1.2.3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("attestation verification failed", result.stderr.lower())
        self.assertFalse(self.destination.exists())
        del self.env["FAIL_ATTESTATION"]
        with self.archive.open("ab") as archive:
            archive.write(b"corruption")
        result = self.install("--version", "1.2.3")
        self.assertIn("does not match SHA256SUMS", result.stderr)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.destination.exists())

    def test_unavailable_attestation_uses_verified_checksum(self):
        self.env["FAIL_ATTESTATION"] = "yes"
        for settings, message in (
            ({"GH_VERSION": "2.67.0"}, "2.68 or later"),
            ({"GH_UNAUTHENTICATED": "yes"}, "not authenticated"),
        ):
            with self.subTest(settings=settings):
                self.env.update(settings)
                # A logged-out installation uses ordinary HTTPS downloads.
                self.env.pop("GH_TOKEN", None)
                result = self.install("--version", "1.2.3")
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(message, result.stdout + result.stderr)
                self.assertIn("verified checksum only", (result.stdout + result.stderr).lower())
                for key in settings:
                    del self.env[key]

    def test_missing_github_cli_uses_verified_checksum(self):
        (self.bin / "gh").unlink()
        self.env.pop("GH_TOKEN", None)
        for command in ("sh", "pwsh", "grep", "sed", "awk", "tr", "mktemp", "tar", "gzip",
                        "sha256sum", "shasum", "mkdir", "chmod", "rm", "getconf"):
            executable = shutil.which(command)
            if executable and not (self.bin / command).exists():
                (self.bin / command).symlink_to(executable)
        # Keep the fixture download and file-operation stubs, but exclude the
        # host's GitHub CLI from command lookup.
        self.env["PATH"] = str(self.bin)
        result = self.install("--version", "1.2.3")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("verified checksum only", (result.stdout + result.stderr).lower())

    def test_downgrade_requires_explicit_version(self):
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        client = self.destination / "vlie"
        self.assertEqual(subprocess.check_output([client, "version"], text=True).strip(), "vlie 1.2.3")
        client.write_text("#!/bin/sh\necho 'vlie 2.0.0'\n")
        result = self.install()
        self.assertIn("refusing downgrade", result.stderr.lower())
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.install("--version", "1.2.3").returncode, 0)

    def test_linux_musl_archive_selection(self):
        if not self.archive_platform.endswith("-glibc"):
            self.skipTest("Linux host selection")
        self.stub("getconf", "exit 1")
        self.stub("ldd", "echo 'musl libc'; exit 1")
        archive = self.archive.with_name(self.archive.name.replace("-glibc", "-musl"))
        self.archive.rename(archive)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        (self.assets / "SHA256SUMS").write_text(f"{digest}  {archive.name}\n")
        result = self.install("--version", "1.2.3")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.destination / "vlied").is_file())

    def test_default_upgrade_replaces_both_old_binaries(self):
        self.destination.mkdir()
        for name in ("vlie", "vlied"):
            binary = self.destination / name
            binary.write_text("#!/bin/sh\necho 'vlie 1.0.0'\n")
            binary.chmod(0o755)
        result = self.install()
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in ("vlie", "vlied"):
            self.assertEqual(
                subprocess.check_output([self.destination / name, "version"], text=True).strip(),
                "vlie 1.2.3",
            )

    def test_failed_engine_rename_removes_new_client(self):
        self.env["FAIL_SECOND"] = "rename"
        result = self.install("--version", "1.2.3")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("vlied", result.stderr.lower())
        self.assertEqual(list(self.destination.iterdir()), [])

    def test_failed_second_copy_or_rename_preserves_old_pair(self):
        self.destination.mkdir()
        client = self.destination / "vlie"
        engine = self.destination / "vlied"
        for binary in (client, engine):
            binary.write_text("#!/bin/sh\necho 'vlie 1.0.0'\n")
            binary.chmod(0o755)
        before = (client.read_bytes(), engine.read_bytes())
        for failure in ("copy", "rename"):
            with self.subTest(failure=failure):
                self.env["FAIL_SECOND"] = failure
                result = self.install("--version", "1.2.3")
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("vlied", result.stderr.lower())
                self.assertEqual((client.read_bytes(), engine.read_bytes()), before)
                self.assertEqual(sorted(p.name for p in self.destination.iterdir()), ["vlie", "vlied"])


class ShellInstaller(InstallerCases, unittest.TestCase):
    archive_platform = "linux-x64-glibc"

    def setUp(self):
        super().setUp()
        self.stub("uname", 'case "$1" in -m) echo x86_64;; -s) echo Linux;; esac')
        self.stub("getconf", 'echo "glibc 2.35"')
        self.stub("cp", '''
if [ "${FAIL_SECOND:-}" = copy ]; then
    case "$1:$2" in */vlied:*/.vlie-install.*/vlied) echo "cannot copy vlied" >&2; exit 1;; esac
fi
exec /bin/cp "$@"
''')
        self.stub("mv", '''
if [ "${FAIL_SECOND:-}" = rename ]; then
    case "$2" in */.vlie-install.*/vlied) echo "cannot rename vlied" >&2; exit 1;; esac
fi
exec /bin/mv "$@"
''')

    def test_local_candidate_install_checks_checksum_and_installs_pair(self):
        home = self.root / "home"
        home.mkdir()
        destination = home / ".local/bin"
        self.stub("gh", "exit 1")
        self.stub("curl", "exit 1")
        env = dict(self.env, HOME=str(home))
        command = ["sh", ROOT / "install.sh", "--assets", self.assets]
        result = subprocess.run(command, env=env, text=True, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("--assets requires --version", result.stderr)
        self.assertFalse(destination.exists())

        command.extend(["--version", "1.2.3"])
        sums = self.assets / "SHA256SUMS"
        original = sums.read_text()
        sums.write_text(f"{'0' * 64}  {self.archive.name}\n")
        result = subprocess.run(command, env=env, text=True, capture_output=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("does not match SHA256SUMS", result.stderr)
        self.assertFalse(destination.exists())

        sums.write_text(original)
        result = subprocess.run(command, env=env, text=True, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in ("vlie", "vlied"):
            self.assertEqual(subprocess.check_output([destination / name], text=True).strip(), "vlie 1.2.3")

    def install(self, *args):
        return subprocess.run(
            ["sh", ROOT / "install.sh", "--dir", self.destination, *args],
            env=self.env, text=True, capture_output=True
        )


class PowerShellInstaller(InstallerCases, unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not shutil.which("pwsh"):
            if os.environ.get("CI"):
                raise RuntimeError("PowerShell 7 (pwsh) is required in CI")
            raise unittest.SkipTest("PowerShell 7 (pwsh) unavailable")
        architecture = {"aarch64": "arm64", "arm64": "arm64", "x86_64": "x64"}[platform.machine()]
        cls.archive_platform = (
            f"darwin-{architecture}" if platform.system() == "Darwin"
            else f"linux-{architecture}-glibc"
        )

    def setUp(self):
        super().setUp()
        self.wrapper = self.root / "run-installer.ps1"
        self.wrapper.write_text(r'''
function Invoke-RestMethod {
    [pscustomobject]@{ tag_name = 'v1.2.3' }
}
function Invoke-WebRequest {
    param($Uri, $OutFile)
    Microsoft.PowerShell.Management\Copy-Item -LiteralPath (Join-Path $env:ASSETS ($Uri -split '/')[-1]) -Destination $OutFile
}
function Copy-Item {
    param($LiteralPath, $Destination)
    if ($env:FAIL_SECOND -eq 'copy' -and $Destination -like '*/.vlie-install.*/vlied') {
        throw 'cannot copy vlied'
    }
    Microsoft.PowerShell.Management\Copy-Item -LiteralPath $LiteralPath -Destination $Destination
}
function Move-Item {
    param($LiteralPath, $Destination, [switch]$Force)
    if ($env:FAIL_SECOND -eq 'rename' -and $LiteralPath -like '*/.vlie-install.*/vlied') {
        throw 'cannot rename vlied'
    }
    Microsoft.PowerShell.Management\Move-Item -LiteralPath $LiteralPath -Destination $Destination -Force:$Force
}
& $env:INSTALLER_PATH @args
''')
        self.env["INSTALLER_PATH"] = str(ROOT / "install.ps1")

    def install(self, *args):
        return subprocess.run(
            ["pwsh", "-NoProfile", "-File", self.wrapper, "--dir", self.destination, *args],
            env=self.env, text=True, capture_output=True
        )


if __name__ == "__main__":
    unittest.main()
