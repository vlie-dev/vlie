# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Regression checks for the release scripts."""

import hashlib
import io
import json
import os
import re
import runpy
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile
from unittest import mock
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
ACCEPTANCE = runpy.run_path(TOOLS / "acceptance/run.py")


def release_workflows():
    """The release workflow, then the build, verify and publish workflows it calls.

    A called workflow comes later, so its `build` job is the one a test finds."""
    directory = TOOLS.parent / ".github/workflows"
    names = ("release", "release-build", "release-verify", "release-publish")
    return "\n".join((directory / f"{name}.yml").read_text() for name in names)


class ReleaseSmoke(unittest.TestCase):
    # A stand-in speaks framed JSON-RPC and enforces the client's request order.
    SERVER = r"""
import json
import os
from pathlib import Path
import sys

mode = os.environ.get("SMOKE_FAILURE")
codes = {"JavaSmoke.java": "J08001", "KotlinSmoke.kt": "K08001"}
assert "VLIE_NO_DAEMON" not in os.environ and "VLIE_DAEMON_ADDR" not in os.environ
if mode != f"no-daemon-{sys.argv[1]}":
    method = "lsp" if sys.argv[1] == "lsp" else "command"
    log = Path(os.environ["VLIE_DAEMON_DIR"]) / "vlie" / "vlied.log"
    log.parent.mkdir(exist_ok=True)
    with log.open("a") as daemon:
        daemon.write(f"vlied: started process=1\nvlied: a worker runs a {method} call\n"
                     "vlied: stopped, as no client is connected\n")
if sys.argv[1] == "check":
    assert sys.argv[2:7] == ["--no-sync", "--format", "json", "--limit", "0"]
    assert Path(sys.argv[7]).resolve() == Path.cwd()
    for name, code in codes.items():
        assert Path(name).is_file()
        if mode != "missing-cli" or name != "KotlinSmoke.kt":
            print(json.dumps({"file": name, "code": code, "severity": "error"}))
    if mode == "skipped-extensions":
        print(json.dumps({"skipped_extensions": ["own"], "message": "Workspace extensions skipped"}))
    sys.exit(2 if mode == "cli-exit" else 1)

assert sys.argv[1:] == ["lsp"]
def read(method):
    stream = sys.stdin.buffer
    header = stream.readline()
    assert header.startswith(b"Content-Length: "), header
    assert stream.readline() == b"\r\n"
    request = json.loads(stream.read(int(header.split(b":", 1)[1])))
    assert request["method"] == method, request
    return request

def send(message):
    body = json.dumps({"jsonrpc": "2.0", **message}, ensure_ascii=False).encode("utf-8")
    sys.stdout.buffer.write(f"Content-Length: {len(body)}\r\n\r\n".encode() + body)
    sys.stdout.buffer.flush()

def reply(request, result):
    send({"id": request["id"], "result": result})

def fail(request, code):
    send({"id": request["id"], "error": {"code": code, "message": "injected error"}})

request = read("initialize")
if mode == "initialize-cancelled":
    fail(request, -32802)
    sys.exit(0)
if mode == "initialize-crash":
    sys.exit("injected initialize panic")
reply(request, {"capabilities": {"diagnosticProvider": {}}})
read("initialized")
send({"method": "$/logTrace", "params": {"message": "indexed café"}})
for name, code in codes.items():
    doc = read("textDocument/didOpen")["params"]["textDocument"]
    assert doc["uri"] == Path(name).resolve().as_uri()
    assert doc["languageId"] == ("java" if name.endswith(".java") else "kotlin")
    assert doc["text"] == Path(name).read_text(encoding="utf-8")
    request = read("textDocument/diagnostic")
    assert request["params"]["textDocument"]["uri"] == doc["uri"]
    if mode == "pull-error":
        fail(request, -32603)
        sys.exit(0)
    while mode == "pull-always-cancelled" or (mode == "pull-cancelled-once" and name == "JavaSmoke.java"):
        fail(request, -32802)
        retry = read("textDocument/diagnostic")
        assert retry["id"] > request["id"], retry
        assert retry["params"] == request["params"], retry
        request = retry
        if mode == "pull-cancelled-once":
            break
    items = [] if mode == "missing-lsp" else [{"code": code, "severity": 1}]
    reply(request, {"kind": "full", "items": items})
reply(read("shutdown"), None)
read("exit")
sys.exit(3 if mode == "lsp-exit" else 0)
"""

    def smoke(self, failure=""):
        with tempfile.TemporaryDirectory() as root:
            binary = Path(root) / "stand-in vlie"
            binary.write_text(f"#!/usr/bin/env python3\n{self.SERVER}", encoding="utf-8")
            binary.chmod(0o755)
            return subprocess.run(
                ["bash", TOOLS / "release-smoke.sh", binary],
                env={**os.environ, "SMOKE_FAILURE": failure,
                     "VLIE_NO_DAEMON": "1", "VLIE_DAEMON_ADDR": "elsewhere"},
                capture_output=True, text=True, timeout=10,
            )

    def test_requires_cli_diagnostics_and_an_lsp_round_trip(self):
        result = self.smoke()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("LSP initialize, diagnostics, and shutdown passed", result.stdout)

    def test_skipped_extension_notice_is_not_a_diagnostic(self):
        result = self.smoke("skipped-extensions")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_fails_when_the_daemon_did_not_run_a_call(self):
        for call, counts in (("check", "'command': 0, 'lsp': 1"), ("lsp", "'command': 1, 'lsp': 0")):
            with self.subTest(call=call):
                result = self.smoke(f"no-daemon-{call}")
                self.assertEqual(result.returncode, 1)
                self.assertIn(counts, result.stderr)

    def test_fails_when_the_binary_panics_during_initialize(self):
        result = self.smoke("initialize-crash")
        self.assertEqual(result.returncode, 1)
        self.assertIn("Java and Kotlin CLI diagnostics passed", result.stdout)
        self.assertIn("injected initialize panic", result.stderr)
        self.assertIn("initialize: server closed stdout", result.stderr)

    def test_fails_when_diagnostics_or_exit_status_are_wrong(self):
        for failure, message in (
            ("missing-cli", "check returned"),
            ("cli-exit", "check exited 2, expected 1"),
            ("missing-lsp", "diagnostic pull for JavaSmoke.java"),
            ("lsp-exit", "lsp exited 3, expected 0"),
        ):
            with self.subTest(failure=failure):
                result = self.smoke(failure)
                self.assertEqual(result.returncode, 1)
                self.assertIn(message, result.stderr)

    def test_retries_a_server_cancelled_pull_with_a_fresh_id(self):
        result = self.smoke("pull-cancelled-once")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("LSP initialize, diagnostics, and shutdown passed", result.stdout)

    def test_fails_when_the_server_keeps_cancelling_pulls(self):
        result = self.smoke("pull-always-cancelled")
        self.assertEqual(result.returncode, 1)
        self.assertIn("textDocument/diagnostic: server cancelled all 5 attempts", result.stderr)

    def test_other_lsp_errors_remain_fatal(self):
        for failure, method, code in (
            ("initialize-cancelled", "initialize", -32802),
            ("pull-error", "textDocument/diagnostic", -32603),
        ):
            with self.subTest(failure=failure):
                result = self.smoke(failure)
                self.assertEqual(result.returncode, 1)
                self.assertIn(f"{method}: unexpected response", result.stderr)
                self.assertIn(str(code), result.stderr)

    def test_build_and_download_verification_gate_publication(self):
        workflow = release_workflows()
        sections = re.split(r"^  ([a-z-]+):\n", workflow, flags=re.MULTILINE)
        jobs = dict(zip(sections[1::2], sections[2::2]))
        build = jobs["build"]
        self.assertEqual(build.count("- platform:"), 8)
        self.assertIn(
            "if: runner.os != 'Windows' && !endsWith(matrix.target, '-musl')\n"
            '        run: tools/release-smoke.sh "$BIN"',
            build,
        )
        self.assertIn(
            "if: runner.os == 'Windows'\n"
            "        shell: pwsh\n"
            "        run: ./tools/release-smoke.ps1 -Binary $env:BIN",
            build,
        )
        alpine = build.split("- name: Verify static Linux linkage and smoke test in Alpine")[1]
        alpine = alpine.split("\n      - name: ", 1)[0]
        self.assertIn("if: endsWith(matrix.target, '-musl')", alpine)
        self.assertIn("docker run --rm --network none", alpine)
        self.assertIn("python3 /smoke/release-smoke.py /usr/local/bin/vlie", alpine)
        self.assertLess(build.index("Lay out the engine with BOLT"), build.index(alpine))
        self.assertLess(build.index("tools/release-smoke.ps1"), build.index("Keep the unsigned binaries"))
        self.assertLess(build.index("tools/release-smoke.sh"), build.index("Keep the final binaries"))
        self.assertIn('tools/verify-macos-release.sh "$download"', jobs["verify-macos"])
        self.assertIn("./tools/release-smoke.ps1 -Binary", jobs["verify-windows"])
        self.assertIn("needs: [build, sign-windows, check-windows]", jobs["package"])
        self.assertIn("uses: ./.github/workflows/release-publish.yml", jobs["publish"])
        self.assertIn("needs: [meta, build, verify]\n    if: needs.meta.outputs.publish == 'true'\n", jobs["publish"])
        self.assertIn("needs: [draft, verify-installers]", jobs["release"])
        self.assertIn("tools/installer-smoke.py", jobs["verify-installers"])
        self.assertIn("cp install.sh install.ps1 dist/", jobs["bundle"])


class ReleaseAcceptance(unittest.TestCase):
    def test_only_the_matching_completed_milestone_is_accepted(self):
        milestone = ACCEPTANCE["milestone"]
        closed = {"title": "v1.0.0", "open_issues": 0}
        opened = {"title": "v1.0.0", "open_issues": 1}
        milestone("v1.0.0", [[{"title": "v2.0.0", "open_issues": 8}], [closed]])
        for pages in ([[]], [[opened]], [[closed], [closed]]):
            with self.subTest(pages=pages), self.assertRaises(ValueError):
                milestone("v1.0.0", pages)

    def test_cli_requires_trust_sync_model_and_exact_diagnostic(self):
        check_project = ACCEPTANCE["check_project"]
        diagnostic = {"code": "J08001", "severity": "error",
                      "file": "src/main/java/example/App.java", "range": {"start": {"line": 9}}}
        cases = (
            ("success", [diagnostic], None),
            ("extra", [diagnostic, {"code": "J33062", "severity": "warning"}], ValueError),
            ("wrong_code", [dict(diagnostic, code="J33009")], ValueError),
            ("wrong_line", [dict(diagnostic, range={"start": {"line": 8}})], ValueError),
            ("wrong_status", [diagnostic], ValueError),
            ("missing_model", [diagnostic], ValueError),
            ("failed_sync", [diagnostic], subprocess.CalledProcessError),
            ("failed_trust", [diagnostic], subprocess.CalledProcessError),
        )
        for name, diagnostics, error in cases:
            with self.subTest(name=name), tempfile.TemporaryDirectory() as directory:
                project = Path(directory)
                binary = project / "vlie"
                payload = "\n".join(json.dumps(item) for item in diagnostics)
                binary.write_text("#!/bin/sh\n"
                    'printf "%s\\n" "$*" >> calls\n'
                    'case "$1" in\n'
                    f'  trust) exit {2 if name == "failed_trust" else 0} ;;\n'
                    '  sync)\n'
                    + ('    mkdir -p .vlie; echo "{}" > .vlie/project.json\n'
                       if name != "missing_model" else '')
                    + f'    exit {2 if name == "failed_sync" else 0} ;;\n'
                    '  check) cat <<\'EOF\'\n' + payload + '\nEOF\n'
                    f'    exit {0 if name == "wrong_status" else 1} ;;\n'
                    '  *) exit 2 ;;\nesac\n')
                binary.chmod(0o755)
                if error is None:
                    check_project(binary, project, os.environ)
                else:
                    with self.assertRaises(error):
                        check_project(binary, project, os.environ)
                calls = [f"trust --grant {project}", f"sync --capture off --project-dir {project}",
                         f"check --no-sync --format json {project}"]
                count = {"failed_trust": 1, "failed_sync": 2, "missing_model": 2}.get(name, 3)
                self.assertEqual((project / "calls").read_text().splitlines(), calls[:count])

    def test_editor_jobs_run_the_xtask_built_before_home_is_isolated(self):
        run = ACCEPTANCE["run"]
        original_home = os.environ.get("HOME")
        calls = []

        def record(command, **kwargs):
            calls.append((list(map(str, command)), kwargs))
            return subprocess.CompletedProcess(command, 0)

        def output(command, **kwargs):
            calls.append((list(map(str, command)), kwargs))
            if command[0] == "cargo":
                return json.dumps({"reason": "compiler-artifact", "target": {
                    "name": "xtask", "kind": ["bin"]}, "executable": "/built/xtask"}) + "\n"
            return "vlie 1.2.3\n"

        with mock.patch.object(subprocess, "run", record), \
                mock.patch.object(subprocess, "check_output", output), \
                mock.patch.dict(run.__globals__, {"check_project": mock.Mock(),
                                                  "check_mcp": mock.Mock()}):
            run(Path("/assets"), "1.2.3")
        self.assertEqual(calls[0][0][:2], ["cargo", "build"])
        self.assertEqual(calls[0][1].get("env"), None)
        editor_tests = [(command, kwargs) for command, kwargs in calls
                        if command[:1] == ["/built/xtask"]]
        self.assertEqual([command[1:3] for command, _ in editor_tests],
                         [["editor-test", "prepare-e2e"], ["editor-test", "neovim-e2e"]])
        for _, kwargs in editor_tests:
            self.assertNotEqual(kwargs["env"]["HOME"], original_home)
            self.assertEqual(kwargs["cwd"], ACCEPTANCE["ROOT"])
        self.assertNotIn(["cargo", "xtask"], [command[:2] for command, _ in calls])

    def test_mcp_failure_and_wrong_callers_fail_the_scenario(self):
        check_mcp = ACCEPTANCE["check_mcp"]
        responses = [
            {"jsonrpc": "2.0", "id": 1, "result": {}},
            {"jsonrpc": "2.0", "id": 2, "result": {"tools": [{"name": "vlie_eval"}]}},
            {"jsonrpc": "2.0", "id": 3, "result": {"isError": False, "content": [
                {"text": '["example.App#caller"]'}]}},
        ]
        with tempfile.TemporaryDirectory() as directory:
            project = Path(directory)
            binary = project / "vlie"
            binary.write_text("#!/bin/sh\nexit 2\n")
            binary.chmod(0o755)
            with self.assertRaises((ValueError, BrokenPipeError)):
                check_mcp(binary, project, os.environ)
            for callers in ('["example.App#caller"]', '[]'):
                responses[2]["result"]["content"][0]["text"] = callers
                output = "\n".join("read -r request\ncat <<'EOF'\n" + json.dumps(response) + "\nEOF"
                                   for response in responses)
                binary.write_text("#!/bin/sh\n" + output + "\n")
                if callers == '[]':
                    with self.assertRaises(ValueError):
                        check_mcp(binary, project, os.environ)
                else:
                    check_mcp(binary, project, os.environ)

    def test_assembled_artifacts_and_acceptance_gate_publication(self):
        workflow = release_workflows()
        sections = re.split(r"^  ([a-z-]+):\n", workflow, flags=re.MULTILINE)
        jobs = dict(zip(sections[1::2], sections[2::2]))
        acceptance = jobs["acceptance"]
        self.assertIn("needs: [verify]", acceptance)
        self.assertIn("inputs.artifact", acceptance)
        self.assertIn("tools/acceptance/run.py", acceptance)
        self.assertIn("milestones?state=all", acceptance)
        self.assertNotIn("cargo build", acceptance)
        self.assertIn("needs: [meta, build, verify]", jobs["publish"])
        self.assertIn("needs: [draft, verify-installers]", jobs["release"])
        self.assertIn("release acceptance run", jobs["draft"])


class ServerPairVerification(unittest.TestCase):
    def test_accepts_matching_build_ids_from_native_windows_tools(self):
        with tempfile.TemporaryDirectory() as root:
            directory = Path(root)
            for name, body in {
                "vlie.exe": r"""if [ "$2" = "--json" ]; then
  printf '{"build_id":"fixture-build"}\r\n'
else
  printf 'vlie 1.2.3\r\n'
fi""",
                "vlied.exe": r"printf 'fixture-build\r\n'",
                "jq": r"""read -r json
case "$json" in
  *'"build_id":"fixture-build"'*) printf 'fixture-build\r\n' ;;
  *) exit 1 ;;
esac""",
            }.items():
                stub = directory / name
                stub.write_text(f"#!/bin/sh\n{body}\n")
                stub.chmod(0o755)
            result = subprocess.run(
                ["bash", TOOLS / "verify-server-pair.sh", directory / "vlie.exe",
                 directory / "vlied.exe", "1.2.3"],
                env={**os.environ, "PATH": f"{root}{os.pathsep}{os.environ['PATH']}"},
                capture_output=True, text=True, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)


class MacosVerification(unittest.TestCase):
    """Drives verify-macos-release.sh with stand-ins for the macOS tools."""

    SIGNATURE = (
        "CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1+0 location=embedded\n"
        "Authority=Developer ID Application: Example (TEAM123456)\n"
        "Timestamp=22 Dec 2026 at 12:00:00\n"
        "TeamIdentifier=TEAM123456\n"
    )
    STUBS = {
        "uname": 'echo "${STUB_ARCH:-arm64}"',
        "sw_vers": "echo 15.0",
        "xattr": "exit 0",
        "lipo": 'case "$2" in */vlied) echo "${STUB_FILE_ARCH:-arm64}" ;; *) echo arm64 ;; esac',
        "codesign": """
case "$*" in
  *--display*) printf '%s' "$STUB_SIGNATURE" >&2 ;;
  *--test-requirement*)
    case "$*" in */vlied) [ "${STUB_FAIL:-}" != engine_notarization ] || exit 1 ;; esac
    case "$*" in *--check-notarization*) ;; *) exit 1 ;; esac
    [ "${STUB_FAIL:-}" != notarization ] ;;
  *) [ "${STUB_FAIL:-}" != signature ] ;;
esac""",
    }

    CLIENT = """if [ "$2" = "--json" ]; then
  echo '{"build_id":"fixture-build"}'
else
  echo 'vlie 1.2.3'
fi"""

    def verify(self, *status, binary=CLIENT, engine="echo fixture-build", checksum=None, **env):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            for name, body in self.STUBS.items():
                stub = root / name
                stub.write_text(f"#!/bin/sh\n{body}\n")
                stub.chmod(0o755)
            verifier = root / "verify-macos-release.sh"
            verifier.write_bytes((TOOLS / verifier.name).read_bytes())
            pair_check = root / "verify-server-pair.sh"
            pair_check.write_bytes((TOOLS / pair_check.name).read_bytes())
            pair_check.chmod(0o755)
            smoke = root / "release-smoke.sh"
            smoke.write_text('#!/bin/sh\ntest -x "$1" && test "${STUB_FAIL:-}" != smoke\n')
            smoke.chmod(0o755)
            archive = root / "vlie-1.2.3-darwin-arm64.tar.gz"
            with tarfile.open(archive, "w:gz") as tar:
                for name, body in {
                    "LICENSE": "license",
                    "THIRD-PARTY-NOTICES.txt": "notices",
                    "vlie": f"#!/bin/sh\n{binary}\n",
                    "vlied": f"#!/bin/sh\n{engine}\n",
                }.items():
                    data = body.encode()
                    member = tarfile.TarInfo(name)
                    member.size, member.mode = len(data), 0o755
                    tar.addfile(member, io.BytesIO(data))
            digest = checksum or hashlib.sha256(archive.read_bytes()).hexdigest()
            (root / "SHA256SUMS").write_text(f"{digest}  {archive.name}\n")
            return subprocess.run(
                ["bash", verifier, root, "1.2.3", "darwin-arm64", *status],
                env={
                    **os.environ,
                    "PATH": f"{root}{os.pathsep}{os.environ['PATH']}",
                    "STUB_SIGNATURE": self.SIGNATURE,
                    **env,
                },
                capture_output=True,
                text=True,
                check=False,
            )

    def test_accepts_a_signed_and_notarized_binary(self):
        result = self.verify()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("darwin-arm64 verified on arm64", result.stdout.splitlines()[-1])

    def test_reports_every_failed_check(self):
        signature = self.SIGNATURE
        cases = {
            "does not match SHA256SUMS": {"checksum": "0" * 64},
            "can't run a darwin-arm64 binary": {"STUB_ARCH": "x86_64"},
            "the signature does not verify": {"STUB_FAIL": "signature"},
            "hardened runtime flag": {"STUB_SIGNATURE": signature.replace("(runtime)", "(none)")},
            "not signed by a Developer ID": {
                "STUB_SIGNATURE": signature.replace("Developer ID Application", "Apple Development")
            },
            "no secure timestamp": {"STUB_SIGNATURE": signature.replace("Timestamp=", "Signed=")},
            "has not notarized": {"STUB_FAIL": "notarization"},
            "release smoke test failed": {"STUB_FAIL": "smoke"},
            "printed 'vlie 9.9.9'": {"binary": "echo 'vlie 9.9.9'"},
            "vlie version failed": {"binary": "exit 2"},
        }
        for message, options in cases.items():
            with self.subTest(message):
                result = self.verify(**options)
                self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
                output = result.stdout + result.stderr
                self.assertIn("::error::", output)
                self.assertIn(message, output)

    def test_rejects_an_engine_with_the_wrong_build_architecture_or_notarization(self):
        for message, options in [
            ("expected 'fixture-build'", {"engine": "echo incompatible-build"}),
            ("vlied is not built for arm64", {"STUB_FILE_ARCH": "x86_64"}),
            ("Apple has not notarized the binary", {"STUB_FAIL": "engine_notarization"}),
        ]:
            with self.subTest(message):
                result = self.verify(**options)
                self.assertEqual(result.returncode, 1)
                self.assertIn(message, result.stdout + result.stderr)

    def test_checks_an_unsigned_binary_without_claiming_it_verified(self):
        result = self.verify("unsigned", STUB_FAIL="signature")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("darwin-arm64 not verified", result.stdout.splitlines()[-1])
        self.assertEqual(self.verify("unsigned", checksum="0" * 64).returncode, 1)
        self.assertEqual(self.verify("unsigned", binary="exit 3").returncode, 1)
        self.assertEqual(self.verify("unsigned", STUB_FAIL="smoke").returncode, 1)
        self.assertEqual(self.verify("null").returncode, 1)


class ServerArchives(unittest.TestCase):
    """Drives package-server-archive.sh on a stand-in binary without the executable bit."""

    @classmethod
    def setUpClass(cls):
        # The script generates its notices with `cargo xtask`, so the stand-in
        # Cargo below hands that call to the built dispatcher.
        messages = subprocess.run(
            ["cargo", "build", "--quiet", "--locked", "-p", "vlie-xtask", "--message-format=json"],
            cwd=TOOLS.parent, capture_output=True, text=True, check=True,
        ).stdout
        cls.xtask = next(
            message["executable"] for message in map(json.loads, messages.splitlines())
            if message.get("executable") and message["target"]["name"] == "xtask"
        )

    def package(self, platform, *, about_output="  Crate: fixture 1.0.0\ncrate license text"):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            binaries = root / "downloaded"
            binaries.mkdir()
            suffix = ".exe" if platform.startswith("win32-") else ""
            for name in ("vlie", "vlied"):
                binary = binaries / f"{name}{suffix}"
                binary.write_bytes(name.encode())
                binary.chmod(0o644)
            status = root / "status"
            status.write_text("signed and notarized\n")
            out = root / "dist"
            (root / "NOTICE").write_text("upstream attribution\n")
            metadata = {"workspace_members": [], "packages": [{
                "id": "fixture",
                "name": "fixture",
                "version": "1.0.0",
                "source": "registry+https://github.com/rust-lang/crates.io-index",
                "manifest_path": str(root / "Cargo.toml"),
            }]}
            cargo = root / "cargo"
            cargo.write_text("""#!/bin/sh
case "$1" in
  about)
    test "$3 $4 $5 $6" = "--locked --fail --target fixture-target" &&
      test "$7 $8 $9 ${10}" = "--config about.toml --manifest-path crates/vlied/Cargo.toml" &&
      test -n "$ABOUT_OUTPUT" && printf '%s\n' "$ABOUT_OUTPUT"
    ;;
  metadata)
    if [ "$5" = "--filter-platform" ]; then
      printf '%s\n' "$SBOM_METADATA_FIXTURE"
    else
      printf '%s\n' "$CARGO_METADATA_FIXTURE"
    fi ;;

  tree) printf '%s\n' 'fixture v1.0.0' ;;
  --locked) test "$2" = xtask && shift 2 && exec "$XTASK_BINARY" "$@" ;;

  *) exit 2 ;;
esac
""")
            cargo.chmod(0o755)
            result = subprocess.run(
                ["bash", TOOLS / "package-server-archive.sh", platform, "1.2.3", binaries, status, out, "fixture-target"],
                env={
                    **os.environ,
                    "PATH": f"{root}{os.pathsep}{os.environ['PATH']}",
                    "ABOUT_OUTPUT": about_output,
                    "XTASK_BINARY": self.xtask,
                    "CARGO_METADATA_FIXTURE": json.dumps(metadata),
                    "SBOM_METADATA_FIXTURE": json.dumps({
                        "packages": [
                            {"id": name, "name": name, "version": "1.2.3", "source": None}
                            for name in ("vlie", "vlied")
                        ],
                        "resolve": {"nodes": [
                            {"id": name, "deps": []} for name in ("vlie", "vlied")
                        ]},
                    }),
                },
                capture_output=True,
                text=True,
                check=False,
            )
            if result.returncode:
                self.assertFalse(out.exists(), result.stderr)
                return result.stderr
            files = sorted(path.name for path in out.iterdir())
            record = (out / f"{platform}.signing").read_text()
            archive = out / next(name for name in files if name.endswith((".zip", ".tar.gz")))
            inventory = json.loads((out / f"vlie-1.2.3-{platform}.cdx.json").read_text())
            self.assertEqual(inventory["bomFormat"], "CycloneDX")
            self.assertEqual([entry["name"] for entry in inventory["components"]], ["vlie", "vlied"])
            if archive.suffix == ".zip":
                with zipfile.ZipFile(archive) as zf:
                    entries = {info.filename: zf.read(info) for info in zf.infolist()}
                return files, record, entries, {}
            with tarfile.open(archive) as tar:
                members = tar.getmembers()
                entries = {m.name: tar.extractfile(m).read() for m in members}
                modes = {m.name: (m.mode, m.uid, m.gid) for m in members}
            return files, record, entries, modes

    def test_tar_archive_has_an_executable_binary_and_the_license_at_its_root(self):
        files, record, entries, modes = self.package("darwin-arm64")
        self.assertEqual(files, ["darwin-arm64.signing", "vlie-1.2.3-darwin-arm64.cdx.json", "vlie-1.2.3-darwin-arm64.tar.gz"])
        self.assertEqual(record, "signed and notarized\n")
        self.assertEqual(sorted(entries), ["LICENSE", "THIRD-PARTY-NOTICES.txt", "vlie", "vlied"])
        self.assertIn(b"crate license text", entries["THIRD-PARTY-NOTICES.txt"])
        self.assertIn(b"grammars/NOTICE", entries["THIRD-PARTY-NOTICES.txt"])
        self.assertIn(b"upstream attribution", entries["THIRD-PARTY-NOTICES.txt"])
        for name in ("vlie", "vlied"):
            self.assertEqual(entries[name], name.encode())
            self.assertEqual(modes[name], (0o755, 0, 0))

    def test_windows_archive_is_a_zip_of_vlie_exe_and_the_license(self):
        files, record, entries, _ = self.package("win32-arm64")
        self.assertEqual(files, ["vlie-1.2.3-win32-arm64.cdx.json", "vlie-1.2.3-win32-arm64.zip", "win32-arm64.signing"])
        self.assertEqual(record, "signed and notarized\n")
        self.assertEqual(sorted(entries), ["LICENSE", "THIRD-PARTY-NOTICES.txt", "vlie.exe", "vlied.exe"])
        self.assertEqual(entries["vlie.exe"], b"vlie")
        self.assertEqual(entries["vlied.exe"], b"vlied")

    def test_packages_the_complete_eight_target_matrix(self):
        workflow = release_workflows()
        job = workflow.split("\n  package:\n")[1].split("\n  checksums:\n")[0]
        platforms = re.findall(r"platform: ([\w-]+),", job)
        self.assertEqual(len(set(platforms)), 8)
        for platform in platforms:
            with self.subTest(platform):
                _, _, entries, modes = self.package(platform)
                suffix = ".exe" if platform.startswith("win32-") else ""
                self.assertEqual(sorted(entries), [
                    "LICENSE", "THIRD-PARTY-NOTICES.txt", f"vlie{suffix}", f"vlied{suffix}",
                ])
                if not suffix:
                    self.assertEqual(modes["vlie"], (0o755, 0, 0))
                    self.assertEqual(modes["vlied"], (0o755, 0, 0))

    def test_license_generation_failure_prevents_packaging(self):
        error = self.package("darwin-arm64", about_output="")
        self.assertIn("returned non-zero exit status", error)

    def test_missing_linked_crate_prevents_packaging(self):
        error = self.package("darwin-arm64", about_output="license for another crate")
        self.assertIn("no license text generated for fixture 1.0.0", error)

    def test_missing_original_license_prevents_packaging(self):
        error = self.package(
            "darwin-arm64", about_output="  Crate: fixture 1.0.0\n  SPDX fallback: fixture 1.0.0 MIT",
        )
        self.assertIn("missing original license text for fixture 1.0.0", error)

    def test_a_missing_binary_fails_without_an_archive(self):
        with tempfile.TemporaryDirectory() as root:
            result = subprocess.run(
                ["bash", TOOLS / "package-server-archive.sh", "darwin-x64", "1.2.3",
                 Path(root) / "none", Path(root) / "none", Path(root) / "dist", "fixture-target"],
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(result.returncode, 1)
            self.assertIn("::error::darwin-x64", result.stderr)
            self.assertFalse((Path(root) / "dist").exists())


class VerifyRelease(unittest.TestCase):
    """Runs tools/verify-release.sh against a stub `gh` and a fixture asset directory."""

    PLATFORMS = ["linux-x64-glibc", "linux-arm64-glibc", "linux-x64-musl", "linux-arm64-musl",
                 "darwin-x64", "darwin-arm64", "win32-x64", "win32-arm64"]
    TARGETS = ["linux-x64", "linux-arm64", "alpine-x64", "alpine-arm64",
               "darwin-x64", "darwin-arm64", "win32-x64", "win32-arm64"]

    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        root = Path(self._tmp.name)
        self.assets = root / "assets"
        self.assets.mkdir()
        self.bin = root / "bin"
        self.bin.mkdir()
        self.log = root / "gh.log"
        names = []
        for platform in self.PLATFORMS:
            archive = f"vlie-0.0.2-{platform}." + ("zip" if platform.startswith("win32") else "tar.gz")
            names += [archive, archive.rsplit(".tar.gz", 1)[0].rsplit(".zip", 1)[0] + ".cdx.json"]
        for target in self.TARGETS:
            names += [f"vlie-0.0.2-{target}.vsix", f"vlie-0.0.2-{target}.vsix.cdx.json"]
        for name in names:
            (self.assets / name).write_text(json.dumps({"asset": name}))
        sums = subprocess.check_output(
            ["sha256sum", *[n for n in names if not n.endswith(".json")]], cwd=self.assets, text=True
        )
        (self.assets / "SHA256SUMS").write_text(sums)
        gh = self.bin / "gh"
        gh.write_text(
            "#!/usr/bin/env bash\n"
            'echo "$*" >> "$GH_LOG"\n'
            'if [[ "$*" == *--predicate-type* ]]; then\n'
            '  if [ -n "${GH_SBOM_MISMATCH:-}" ]; then echo \'[{"verificationResult":{"statement":{"predicate":{"x":1}}}}]\'; exit 0; fi\n'
            '  asset=$3; sbom="$asset.cdx.json"\n'
            '  case "$asset" in *.vsix) ;; *) sbom="${asset%.tar.gz}"; sbom="${sbom%.zip}.cdx.json" ;; esac\n'
            '  printf \'[{"verificationResult":{"statement":{"predicate":%s}}}]\' "$(cat "$sbom")"\n'
            "  exit 0\n"
            "fi\n"
            'if [ -n "${GH_FAIL_ON:-}" ] && [[ "$3" == *"$GH_FAIL_ON"* ]]; then exit 1; fi\n'
        )
        gh.chmod(gh.stat().st_mode | stat.S_IEXEC)

    def run_script(self, ref="v0.0.2", **env):
        merged = {**os.environ, "PATH": f"{self.bin}:{os.environ['PATH']}", "GH_LOG": str(self.log), **env}
        return subprocess.run(
            [str(TOOLS / "verify-release.sh"), ref, str(self.assets), "vlie-dev/vlie"],
            capture_output=True, text=True, env=merged,
        )

    def test_accepts_a_complete_attested_release_and_pins_the_ref(self):
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.count("verified "), 16)
        self.assertIn("--source-ref refs/tags/v0.0.2", self.log.read_text())
        self.assertIn("--signer-workflow vlie-dev/vlie/.github/workflows/release.yml", self.log.read_text())

    def test_a_full_ref_is_used_as_given(self):
        self.assertEqual(self.run_script("refs/heads/work").returncode, 0)
        self.assertIn("--source-ref refs/heads/work", self.log.read_text())

    def test_rejects_a_changed_asset(self):
        (self.assets / "vlie-0.0.2-darwin-x64.vsix").write_text("tampered")
        self.assertNotEqual(self.run_script().returncode, 0)

    def test_rejects_a_missing_attestation(self):
        result = self.run_script(GH_FAIL_ON="vlie-0.0.2-win32-arm64.zip")
        self.assertNotEqual(result.returncode, 0)

    def test_rejects_an_sbom_that_differs_from_its_attestation(self):
        result = self.run_script(GH_SBOM_MISMATCH="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("differs from the SBOM attested", result.stderr)

    def test_rejects_a_wrong_asset_count(self):
        (self.assets / "vlie-0.0.2-linux-x64-musl.tar.gz").unlink()
        sums = [l for l in (self.assets / "SHA256SUMS").read_text().splitlines() if "linux-x64-musl" not in l]
        (self.assets / "SHA256SUMS").write_text("\n".join(sums) + "\n")
        result = self.run_script()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("expected 8 archives and 8 VSIX files", result.stderr)


class CocVlieJob(unittest.TestCase):
    """The release job that publishes coc-vlie."""

    def job(self):
        workflow = release_workflows()
        body = workflow.split("\n  npm-coc-vlie:\n")[1]
        return re.split(r"\n  \S", body)[0]

    def test_publishes_only_a_release_tag_once_npm_is_turned_on(self):
        job = self.job()
        self.assertIn("needs: [release]", job)
        self.assertIn("if: vars.PUBLISH_NPM == 'true'\n", job)

    def test_authenticates_without_a_stored_token(self):
        job = self.job()
        self.assertIn("id-token: write", job)
        for token in ("secrets.", "NODE_AUTH_TOKEN", "NPM_TOKEN", "registry-url:"):
            self.assertNotIn(token, job)

    def test_publishes_the_tarball_vim_tested(self):
        job = self.job()
        tested = 'run.sh "$RUNNER_TEMP/server/vlie" "$RUNNER_TEMP/coc-vlie-$VERSION.tgz"'
        published = 'publish-coc-vlie.sh "$VERSION" "$RUNNER_TEMP/coc-vlie-$VERSION.tgz"'
        self.assertLess(job.index(tested), job.index(published))
        self.assertEqual(job.count("npm run build"), 1)


class CocVliePublish(unittest.TestCase):
    """Drives publish-coc-vlie.sh with a stand-in npm and registry."""

    NPM = """#!/bin/sh
echo "$*" >> "$LOG"
case "$1" in
  view)
    case "$3" in
      version)
        if [ -n "${VIEW_ERROR:-}" ]; then echo "npm error code $VIEW_ERROR" >&2; exit 1; fi
        if [ -f "$REGISTRY" ]; then echo "${2#coc-vlie@}"; else echo "npm error code E404" >&2; exit 1; fi ;;
      *) cat "$REGISTRY.${3#dist-tags.}" ;;
    esac ;;
  publish)
    cp "$2" "$REGISTRY"
    echo "$VERSION" > "$REGISTRY.$4" ;;
  install) ;;
  pack)
    while [ "$1" != --pack-destination ]; do shift; done
    cp "$REGISTRY" "$2/served.tgz"
    echo served.tgz ;;
esac
"""

    def publish(self, version, served=None, **env):
        with tempfile.TemporaryDirectory() as root:
            root = Path(root)
            (root / "npm").write_text(self.NPM)
            (root / "npm").chmod(0o755)
            tarball = root / "coc-vlie.tgz"
            tarball.write_bytes(b"tested")
            if served is not None:
                (root / "registry").write_bytes(served)
            result = subprocess.run(
                ["bash", TOOLS / "publish-coc-vlie.sh", version, tarball],
                env={
                    **os.environ,
                    "PATH": f"{root}{os.pathsep}{os.environ['PATH']}",
                    "LOG": str(root / "log"),
                    "REGISTRY": str(root / "registry"),
                    "VERSION": version,
                    "PUBLISH_RETRY_SECONDS": "0",
                    **env,
                },
                capture_output=True,
                text=True,
                check=False,
            )
            log = (root / "log").read_text() if (root / "log").exists() else ""
            return result, [line for line in log.splitlines() if line.startswith("publish ")]

    def test_only_stable_versions_reach_latest(self):
        channels = {
            "0.0.2-pre-alpha": "next",
            "0.1.0-alpha": "next",
            "0.22.0-beta": "next",
            "1.1.0-beta": "next",
            "0.2.0": "latest",
            "1.0.0": "latest",
        }
        for version, tag in channels.items():
            with self.subTest(version):
                result, published = self.publish(version)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertEqual(len(published), 1)
                self.assertIn(f"--tag {tag} ", published[0])

    def test_a_rerun_checks_the_published_package_without_publishing(self):
        result, published = self.publish("0.2.0", served=b"tested")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(published, [])

    def test_fails_when_the_registry_serves_other_bytes(self):
        result, _ = self.publish("0.2.0", served=b"other")
        self.assertEqual(result.returncode, 1)
        self.assertIn("differs from the tested tarball", result.stderr)

    def test_a_registry_error_publishes_nothing(self):
        result, published = self.publish("0.2.0", VIEW_ERROR="E500")
        self.assertEqual(result.returncode, 1)
        self.assertEqual(published, [])


class ProfileGuidedOptimization(unittest.TestCase):
    """Drives pgo.sh with stand-ins for the binary and the LLVM tools, and
    checks that release.yml keeps both passes out of developer builds."""

    ROOT = TOOLS.parent
    ELF = b"\x7fELF"

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.dir = Path(self.tmp.name)
        self.corpus = self.dir / "corpus"
        self.project("jsoup")
        self.log = self.dir / "log"

    @staticmethod
    def projects(*args):
        return subprocess.run(
            [sys.executable, TOOLS / "pgo-train.py", "list", *args],
            capture_output=True, text=True, check=True,
        ).stdout.split()

    def project(self, name):
        root = self.corpus / name
        root.mkdir(parents=True)
        (root / "A.java").write_text("class A {\n    void first() {\n        second();\n    }\n}\n")
        (root / "B.kt").write_text("fun third() {\n    fourth()\n}\n")
        subprocess.run(["git", "init", "-q", "--template=", root], check=True)
        subprocess.run(["git", "-C", root, "add", "."], check=True)

    def bolt_projects(self):
        for name in self.projects("--bolt"):
            if name != "jsoup":
                shutil.copytree(self.corpus / "jsoup", self.corpus / name)

    def script(self, name, body):
        path = self.dir / name
        path.write_text(f"#!/bin/sh\n{body}\n")
        path.chmod(0o755)
        return path

    def engine(self, status=1, silent="", refuses=""):
        """A stand-in that answers as `vlied --oneshot` does, logs each run,
        and adds to its scenario's raw profile as the instrumented build does.
        `silent` names a scenario that writes no profile, `refuses` a method
        that gets an error."""
        path = self.dir / "vlied"
        path.write_text(f"""#!{sys.executable}
import json, os, pathlib, sys
args = sys.argv[1:]
if args == ["--build-id"]:
    print("fixture-build")
    sys.exit(0)
command = args[1]
cache = pathlib.Path(os.environ.get("XDG_CACHE_HOME", "/nonexistent"))
start = "warm" if (cache / "vlie").exists() else "cold"
if cache.is_dir():
    (cache / "vlie").mkdir(exist_ok=True)
with open({str(self.log)!r}, "a") as log:
    log.write(" ".join([start, *args]) + "\\n")
with open({str(self.dir / "jobs")!r}, "a") as jobs:
    jobs.write(os.environ.get("VLIE_JOBS", "all") + "\\n")
def answer(message):
    if message["method"] == {refuses!r}:
        return {{"error": {{"code": -32603, "message": "no"}}}}
    return {{"result": {{}}}}
if command == "lsp":
    while head := sys.stdin.buffer.readline():
        sys.stdin.buffer.readline()
        message = json.loads(sys.stdin.buffer.read(int(head.split(b":")[1])))
        replies = []
        if "id" in message:
            replies.append({{"id": message["id"], **answer(message)}})
        if message["method"] == "initialized":
            replies.append({{"method": "$/logTrace", "params": {{"message": "indexed 2 files"}}}})
        for reply in replies:
            body = json.dumps(reply).encode()
            sys.stdout.buffer.write(b"Content-Length: %d\\r\\n\\r\\n" % len(body) + body)
        sys.stdout.buffer.flush()
if command == "mcp":
    for line in sys.stdin:
        message = json.loads(line)
        print(json.dumps({{"id": message["id"], **answer(message)}}), flush=True)
raw = os.environ.get("LLVM_PROFILE_FILE")
if raw and {silent!r} != pathlib.Path(raw).parent.name:
    with open(raw.replace("%m", "0"), "a") as profile:
        profile.write("raw")
sys.exit(0 if command in ("lsp", "mcp") else {status})
""")
        path.chmod(0o755)
        return path

    def runs(self):
        return [line.split(" ", 3) for line in self.log.read_text().splitlines()]

    def pgo(self, *args, **env):
        return subprocess.run(
            ["bash", TOOLS / "pgo.sh", *map(str, args)],
            capture_output=True, text=True, check=False,
            env={**os.environ, "VLIE_PGO_CORPUS": str(self.corpus), **env},
        )

    def test_the_training_projects_are_ten_of_each_kind_and_bolt_takes_three(self):
        for language in ("java", "kotlin", "mixed"):
            self.assertEqual(len(self.projects("--language", language)), 10)
            self.assertEqual(len(self.projects("--language", language, "--bolt")), 3)
            self.assertEqual(len(self.projects("--language", language, "--half")), 5)

    def test_every_training_project_is_in_the_corpus(self):
        sources = (self.ROOT / "crates/vlie-corpus/src/check_corpus/projects").glob("*.rs")
        known = "".join(path.read_text(encoding="utf-8") for path in sources)
        self.assertEqual([name for name in self.projects() if f'"{name}"' not in known], [])

    def train(self, engine, project="jsoup"):
        return self.pgo("train", engine, self.dir / "raw", "--project", project)

    def test_training_runs_every_scenario_from_a_cold_and_a_warm_start(self):
        result = self.train(self.engine())
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        runs = self.runs()
        for scenario in ("lsp", "mcp"):
            self.assertEqual([run[0] for run in runs if run[2] == scenario], ["cold", "warm"])
        checks = [run for run in runs if run[2] == "check" and run[3].startswith("--all ")]
        self.assertEqual([run[0] for run in checks], ["cold", "warm"])
        self.assertTrue(all(run[3].endswith(" --no-sync") for run in checks))
        # Every run of a scenario adds to the same profile.
        profiles = (self.dir / "raw").glob("*/*.profraw")
        self.assertEqual(sorted(p.parent.name for p in profiles), ["cli", "lsp", "mcp"])
        status = subprocess.run(["git", "-C", self.corpus / "jsoup", "status", "--porcelain"],
                                capture_output=True, text=True, check=True).stdout
        self.assertEqual(status.splitlines(), ["A  A.java", "A  B.kt"], "a source changed")
        self.assertEqual(set((self.dir / "jobs").read_text().split()), {"1"},
                         "the threads of an instrumented engine slow each other down")

    def test_training_fails_on_a_crash_or_a_missing_project_or_an_empty_profile(self):
        result = self.train(self.engine(status=3))
        self.assertEqual(result.returncode, 1)
        self.assertIn("jsoup, cold cli: check exited 3", result.stderr)
        for method, scenario in (("textDocument/diagnostic", "lsp"), ("tools/call", "mcp")):
            result = self.train(self.engine(refuses=method))
            self.assertEqual(result.returncode, 1)
            self.assertIn(f"jsoup, cold {scenario}: ", result.stderr)
        result = self.train(self.engine(silent="lsp"))
        self.assertEqual(result.returncode, 1)
        self.assertIn("the lsp training wrote no profile", result.stderr)
        (self.corpus / "jsoup").rename(self.dir / "elsewhere")
        result = self.train(self.engine())
        self.assertEqual(result.returncode, 1)
        self.assertIn("training project jsoup is missing", result.stderr)

    def test_merge_gives_each_scenario_the_same_weight(self):
        # The backslash is part of a Windows path.
        raw = self.dir / "a\\_temp"
        for scenario, count in (("cli", 9000), ("lsp", 300), ("mcp", 2000)):
            (raw / scenario).mkdir(parents=True)
            (raw / scenario / "a.profraw").write_text(f"{count}\n")
        profdata = self.script("llvm-profdata", f"""
if [ "$1" = show ]; then echo "Total count: $(cat "$3")"; exit; fi
echo "$@" >> "{self.log}"
case "$3" in --weighted-input=*) echo merged > "${{2#--output=}}" ;; *) cat "$3" > "${{2#--output=}}" ;; esac""")
        out = self.dir / "out" / "vlie.profdata"
        result = self.pgo("merge", raw, out, LLVM_PROFDATA=profdata)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(out.read_text(), "merged\n")
        self.assertEqual(
            [arg.rsplit("/", 1)[0].split(",")[0] for arg in self.log.read_text().splitlines()[-1].split()[2:]],
            ["--weighted-input=1", "--weighted-input=30", "--weighted-input=5"],
        )
        (raw / "lsp" / "a.profraw").unlink()
        result = self.pgo("merge", raw, out, LLVM_PROFDATA=profdata)
        self.assertEqual(result.returncode, 1)
        self.assertIn("no .profraw files in", result.stderr)

    def bolt_tools(self, optimized_status=0, static=False):
        # Instrumenting writes a binary that records a profile on a run;
        # optimizing writes a binary that exits with `optimized_status`. A
        # static binary dumps to the file named, a dynamic one to `<file>.<pid>`.
        bolt = self.script("llvm-bolt", f"""
echo "$@" >> "{self.dir}/bolt-args"
shift
while [ "$#" -gt 0 ]; do
  case "$1" in -o) out=$2; shift ;; -instrument) instrument=1 ;;
    -instrumentation-file=*) fdata=${{1#*=}} ;; -data=*) data=${{1#*=}} ;;
    -instrumentation-sleep-time=*) sleep=1 ;; -instrumentation-file-append-pid) pid=1 ;; esac
  shift
done
if [ -n "$instrument" ]; then
  if [ -n "{'1' if static else ''}" ] && [ -z "$sleep" ]; then echo "needs sleep time" >&2; exit 1; fi
  if [ -z "{'1' if static else ''}" ] && [ -z "$pid" ]; then echo "needs append-pid" >&2; exit 1; fi
  target="$fdata"; [ -n "$pid" ] && target="$fdata.1"
  if [ -n "$sleep" ]; then
    # The static runtime's watcher process keeps the run's output open and
    # writes last, once the run has ended and its caller has reaped it.
    write='(echo cut > "%s"; while kill -0 $$ 2> /dev/null; do sleep 0.02; done; echo trained > "%s") &'
  else
    write='echo trained >> "%s"; : "%s"'
  fi
  printf '#!/bin/sh\\n"%s" "$@"\\nstatus=$?\\n'"$write"'\\nexit $status\\n' \\
    "{self.engine()}" "$target" "$target" > "$out"
else
  cp "$data" "{self.dir}/merged"
  printf '#!/bin/sh\\nexit {optimized_status}\\n' > "$out"
fi
chmod +x "$out" """)
        merge = self.script("merge-fdata", 'cat "$@"')
        self.bolt_projects()
        stubs = self.dir / "stubs"
        stubs.mkdir(exist_ok=True)
        readelf = stubs / "readelf"
        readelf.write_text("#!/bin/sh\n" + ("" if static else "echo '  INTERP 0x1'\n"))
        readelf.chmod(0o755)
        return {"LLVM_BOLT": bolt, "MERGE_FDATA": merge, "PATH": f"{stubs}:{os.environ['PATH']}"}

    def test_bolt_rewrites_an_elf_binary_in_place_from_an_instrumented_run(self):
        binary = self.dir / "vlie-elf"
        binary.write_bytes(self.ELF + b"\0original")
        binary.chmod(0o755)
        result = self.pgo("bolt", binary, **self.bolt_tools())
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(binary.read_text(), "#!/bin/sh\nexit 0\n")
        args = (self.dir / "bolt-args").read_text()
        self.assertIn("-instrument", args)
        self.assertIn("-instrumentation-file-append-pid", args)
        self.assertIn("-reorder-blocks=ext-tsp", args)

    def test_bolt_dumps_a_static_binary_profile_on_a_timer_one_file_per_process(self):
        binary = self.dir / "vlie-static"
        binary.write_bytes(self.ELF + b"\0original")
        binary.chmod(0o755)
        result = self.pgo("bolt", binary, **self.bolt_tools(static=True))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        args = (self.dir / "bolt-args").read_text()
        self.assertIn("-instrumentation-sleep-time=1", args)
        self.assertIn("-instrumentation-no-counters-clear", args)
        self.assertNotIn("append-pid", args)
        # Nine projects, three scenarios, two starts: a file for each process.
        self.assertEqual((self.dir / "merged").read_text(), "trained\n" * 54)
        self.assertEqual(binary.read_text(), "#!/bin/sh\nexit 0\n")

    def test_bolt_keeps_the_binary_when_the_optimized_one_cannot_start(self):
        binary = self.dir / "vlie-elf"
        binary.write_bytes(self.ELF + b"\0original")
        binary.chmod(0o755)
        result = self.pgo("bolt", binary, **self.bolt_tools(optimized_status=3))
        self.assertEqual(result.returncode, 1)
        self.assertIn("exited 3 on 'vlied --build-id'", result.stderr)
        self.assertEqual(binary.read_bytes(), self.ELF + b"\0original")

    def test_bolt_refuses_a_binary_that_is_not_elf(self):
        binary = self.dir / "vlie-macho"
        binary.write_bytes(b"\xcf\xfa\xed\xfe")
        binary.chmod(0o755)
        result = self.pgo("bolt", binary, **self.bolt_tools())
        self.assertEqual(result.returncode, 1)
        self.assertIn("ELF targets only", result.stderr)

    def test_compare_reports_both_binaries_and_a_ratio(self):
        fast = self.engine(status=0)
        self.bolt_projects()
        result = self.pgo("compare", fast, fast, 1)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("| baseline `dist` |", result.stdout)
        self.assertIn("Optimized / baseline wall time:", result.stdout)

    def workflow(self):
        return release_workflows()

    def test_release_builds_with_a_collected_profile_and_bolt_on_linux_only(self):
        text = self.workflow()
        for needle in (
            "-C profile-generate",
            "-C profile-use=$RUNNER_TEMP/vlie.profdata",
            "tools/pgo.sh train",
            "tools/pgo.sh merge",
        ):
            self.assertIn(needle, text)
        build = text[text.index("      - name: Build the client and engine\n"):text.index("      - name: Install BOLT")]
        self.assertIn("--emit-relocs", build)
        self.assertIn('[ "$RUNNER_OS" = "Linux" ]', build)
        for step in ("Install BOLT", "Lay out the engine with BOLT"):
            body = text[text.index(f"- name: {step}"):]
            self.assertIn(
                "if: runner.os == 'Linux' && matrix.platform != 'linux-x64-musl'", body.split("\n      - ")[0]
            )

    def test_developer_builds_never_enable_the_passes(self):
        for path in ("Cargo.toml", "mise.toml", ".cargo/config.toml", "rust-toolchain.toml"):
            file = self.ROOT / path
            if file.exists():
                text = file.read_text()
                for flag in ("profile-generate", "profile-use", "emit-relocs", "bolt"):
                    self.assertNotIn(flag, text.lower(), f"{path} names {flag}")


if __name__ == "__main__":
    unittest.main()
