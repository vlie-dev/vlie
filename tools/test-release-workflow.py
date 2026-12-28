# SPDX-FileCopyrightText: 2026 Vlie Development Team
# SPDX-License-Identifier: Apache-2.0

"""Regression checks for the profile-guided optimization release script."""

import os
import subprocess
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
        for project in ("pmd", "vavr", "jackson-databind"):
            (self.corpus / project).mkdir(parents=True)
        self.log = self.dir / "log"

    def script(self, name, body):
        path = self.dir / name
        path.write_text(f"#!/bin/sh\n{body}\n")
        path.chmod(0o755)
        return path

    def engine(self, status=1):
        # Writes a raw profile when the instrumented build would.
        return self.script("vlied", f"""
echo "$@" >> "{self.log}"
case "$1" in --build-id) echo fixture-build; exit 0 ;; esac
if [ -n "$LLVM_PROFILE_FILE" ]; then
  echo raw > "$(echo "$LLVM_PROFILE_FILE" | sed "s/%p/$$/; s/%m/0/")"
fi
exit {status}""")

    def pgo(self, *args, **env):
        return subprocess.run(
            ["bash", TOOLS / "pgo.sh", *map(str, args)],
            capture_output=True, text=True, check=False,
            env={**os.environ, "VLIE_PGO_CORPUS": str(self.corpus), **env},
        )

    def test_training_runs_each_probe_project_and_writes_profiles(self):
        out = self.dir / "raw"
        result = self.pgo("train", self.engine(), out)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        runs = self.log.read_text().splitlines()
        self.assertEqual([r.rsplit("/", 1)[1] for r in runs], ["pmd", "vavr", "jackson-databind"])
        self.assertTrue(all(r.startswith("--oneshot check --all --no-sync --project ") for r in runs))
        self.assertEqual(len(list(out.glob("*.profraw"))), 3)

    def test_training_fails_on_a_crash_or_a_missing_project_or_an_empty_profile(self):
        result = self.pgo("train", self.engine(status=2), self.dir / "raw")
        self.assertEqual(result.returncode, 1)
        self.assertIn("exited 2 on pmd", result.stderr)
        (self.corpus / "vavr").rmdir()
        result = self.pgo("train", self.engine(), self.dir / "raw")
        self.assertEqual(result.returncode, 1)
        self.assertIn("training project vavr is missing", result.stderr)
        (self.corpus / "vavr").mkdir()
        silent = self.script("silent", "exit 0")
        result = self.pgo("train", silent, self.dir / "raw")
        self.assertEqual(result.returncode, 1)
        self.assertIn("wrote no profile", result.stderr)

    def test_merge_hands_the_raw_profiles_to_llvm_profdata(self):
        # The backslash is part of a Windows path.
        raw = self.dir / "a\\_temp"
        raw.mkdir()
        (raw / "a.profraw").write_text("a")
        profdata = self.script("llvm-profdata", f'echo "$@" > "{self.log}"; echo merged > "${{2#--output=}}"')
        out = self.dir / "out" / "vlie.profdata"
        result = self.pgo("merge", raw, out, LLVM_PROFDATA=profdata)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(out.read_text(), "merged\n")
        self.assertIn("merge --output=", self.log.read_text())
        (raw / "a.profraw").unlink()
        self.assertEqual(self.pgo("merge", raw, out, LLVM_PROFDATA=profdata).returncode, 1)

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
    # The static runtime's watcher process outlives the run and writes last.
    printf '#!/bin/sh\\n(echo cut > "%s"; sleep 0.5; echo trained > "%s") &\\nsleep 0.1\\nexit 1\\n' \\
      "$target" "$target" > "$out"
  else
    printf '#!/bin/sh\\necho trained > "%s"\\nexit 1\\n' "$target" > "$out"
  fi
else
  cp "$data" "{self.dir}/merged"
  printf '#!/bin/sh\\nexit {optimized_status}\\n' > "$out"
fi
chmod +x "$out" """)
        merge = self.script("merge-fdata", 'cat "$@"')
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

    def test_bolt_dumps_a_static_binary_profile_on_a_timer_one_file_per_project(self):
        binary = self.dir / "vlie-static"
        binary.write_bytes(self.ELF + b"\0original")
        binary.chmod(0o755)
        result = self.pgo("bolt", binary, **self.bolt_tools(static=True))
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        args = (self.dir / "bolt-args").read_text()
        self.assertIn("-instrumentation-sleep-time=1", args)
        self.assertIn("-instrumentation-no-counters-clear", args)
        self.assertNotIn("append-pid", args)
        self.assertEqual((self.dir / "merged").read_text(), "trained\n" * 3)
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
        result = self.pgo("compare", fast, fast, 2)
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
