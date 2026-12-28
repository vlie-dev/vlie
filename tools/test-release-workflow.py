# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Regression checks for the profile-guided optimization release script."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parent


def release_workflows():
    """The release workflow, then the build, verify and publish workflows it calls."""
    directory = TOOLS.parent / ".github/workflows"
    names = ("release", "release-build", "release-verify", "release-publish")
    return "\n".join((directory / f"{name}.yml").read_text() for name in names)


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
