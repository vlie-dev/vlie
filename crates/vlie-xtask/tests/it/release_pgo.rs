// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the profile-guided optimization and BOLT release pipeline.

#![cfg(unix)]

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result};
use tempfile::TempDir;

use crate::support::{prepend_path, release_workflows, repo_root, tools_dir};
use crate::xtask;

const ELF_MAGIC: &[u8] = b"\x7fELF";

struct PgoFixture {
    _tmp: TempDir,
    dir: PathBuf,
    corpus: PathBuf,
    log: PathBuf,
}

impl PgoFixture {
    fn new() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().to_path_buf();
        let corpus = dir.join("corpus");
        let log = dir.join("log");
        let fixture = Self {
            _tmp: tmp,
            dir,
            corpus,
            log,
        };
        fixture.create_project("jsoup")?;
        Ok(fixture)
    }

    fn projects(args: &[&str]) -> Result<Vec<String>> {
        let output = Command::new(xtask())
            .args(["pgo-train", "list"])
            .args(args)
            .output()
            .context("running xtask pgo-train list")?;
        assert!(
            output.status.success(),
            "pgo-train list failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?
            .split_whitespace()
            .map(str::to_owned)
            .collect())
    }

    fn create_project(&self, name: &str) -> Result<()> {
        let root = self.corpus.join(name);
        fs::create_dir_all(&root)?;
        fs::write(
            root.join("A.java"),
            "class A {\n    void first() {\n        second();\n    }\n}\n",
        )?;
        fs::write(root.join("B.kt"), "fun third() {\n    fourth()\n}\n")?;
        let init = Command::new("git")
            .args(["init", "-q", "--template="])
            .arg(&root)
            .status()?;
        assert!(init.success(), "git init failed");
        let add = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["add", "."])
            .status()?;
        assert!(add.success(), "git add failed");
        Ok(())
    }

    fn bolt_projects(&self) -> Result<()> {
        for name in Self::projects(&["--bolt"])? {
            if name != "jsoup" {
                copy_dir_all(&self.corpus.join("jsoup"), &self.corpus.join(name))?;
            }
        }
        Ok(())
    }

    fn script(&self, name: &str, body: &str) -> Result<PathBuf> {
        let path = self.dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n"))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }

    /// A stand-in that answers as `vlied --oneshot` does, logs each run,
    /// and adds to its scenario's raw profile as the instrumented build does.
    /// `silent` names a scenario that writes no profile, `refuses` a method
    /// that gets an error.
    fn engine(&self, status: i32, silent: &str, refuses: &str) -> Result<PathBuf> {
        let path = self.dir.join("vlied");
        let log = serde_json::to_string(&self.log.to_string_lossy().into_owned())?;
        let jobs = serde_json::to_string(&self.dir.join("jobs").to_string_lossy().into_owned())?;
        let silent_json = serde_json::to_string(silent)?;
        let refuses_json = serde_json::to_string(refuses)?;
        let body = format!(
            r#"#!/usr/bin/env python3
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
with open({log}, "a") as log:
    log.write(" ".join([start, *args]) + "\n")
with open({jobs}, "a") as jobs:
    jobs.write(os.environ.get("VLIE_JOBS", "all") + "\n")
def answer(message):
    if message["method"] == {refuses_json}:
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
            sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        sys.stdout.buffer.flush()
if command == "mcp":
    for line in sys.stdin:
        message = json.loads(line)
        print(json.dumps({{"id": message["id"], **answer(message)}}), flush=True)
raw = os.environ.get("LLVM_PROFILE_FILE")
if raw and {silent_json} != pathlib.Path(raw).parent.name:
    with open(raw.replace("%m", "0"), "a") as profile:
        profile.write("raw")
sys.exit(0 if command in ("lsp", "mcp") else {status})
"#
        );
        fs::write(&path, body)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        Ok(path)
    }

    fn runs(&self) -> Result<Vec<Vec<String>>> {
        let text = fs::read_to_string(&self.log)?;
        Ok(text
            .lines()
            .map(|line| line.splitn(4, ' ').map(str::to_owned).collect())
            .collect())
    }

    fn pgo(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Result<Output> {
        let mut command = Command::new("bash");
        command
            .arg(tools_dir()?.join("pgo.sh"))
            .args(args)
            .env("VLIE_PGO_CORPUS", &self.corpus)
            .env("VLIE_XTASK", xtask());
        for &(k, v) in extra_env {
            command.env(k, v);
        }
        Ok(command.output()?)
    }

    fn train(&self, engine: &Path, project: &str) -> Result<Output> {
        let engine_str = engine.to_string_lossy();
        let raw_str = self.dir.join("raw").to_string_lossy().into_owned();
        self.pgo(
            &["train", engine_str.as_ref(), &raw_str, "--project", project],
            &[],
        )
    }

    fn bolt_tools(
        &self,
        optimized_status: i32,
        static_binary: bool,
    ) -> Result<Vec<(String, String)>> {
        let engine = self.engine(1, "", "")?;
        let static_flag = if static_binary { "1" } else { "" };
        let bolt_body = format!(
            r#"echo "$@" >> "{dir}/bolt-args"
shift
while [ "$#" -gt 0 ]; do
  case "$1" in -o) out=$2; shift ;; -instrument) instrument=1 ;;
    -instrumentation-file=*) fdata=${{1#*=}} ;; -data=*) data=${{1#*=}} ;;
    -instrumentation-sleep-time=*) sleep=1 ;; -instrumentation-file-append-pid) pid=1 ;; esac
  shift
done
if [ -n "$instrument" ]; then
  if [ -n "{static_flag}" ] && [ -z "$sleep" ]; then echo "needs sleep time" >&2; exit 1; fi
  if [ -z "{static_flag}" ] && [ -z "$pid" ]; then echo "needs append-pid" >&2; exit 1; fi
  target="$fdata"; [ -n "$pid" ] && target="$fdata.1"
  if [ -n "$sleep" ]; then
    # The static runtime's watcher process keeps the run's output open and
    # writes last, once the run has ended and its caller has reaped it.
    write='(echo cut > "%s"; while kill -0 $$ 2> /dev/null; do sleep 0.02; done; echo trained > "%s") &'
  else
    write='echo trained >> "%s"; : "%s"'
  fi
  printf '#!/bin/sh\n"%s" "$@"\nstatus=$?\n'"$write"'\nexit $status\n' \
    "{engine}" "$target" "$target" > "$out"
else
  cp "$data" "{dir}/merged"
  printf '#!/bin/sh\nexit {optimized_status}\n' > "$out"
fi
chmod +x "$out""#,
            dir = self.dir.display(),
            engine = engine.display(),
        );
        let bolt = self.script("llvm-bolt", &bolt_body)?;
        let merge = self.script("merge-fdata", r#"cat "$@""#)?;
        self.bolt_projects()?;
        let stubs = self.dir.join("stubs");
        fs::create_dir_all(&stubs)?;
        let readelf = stubs.join("readelf");
        let readelf_body = if static_binary {
            "#!/bin/sh\n"
        } else {
            "#!/bin/sh\necho '  INTERP 0x1'\n"
        };
        fs::write(&readelf, readelf_body)?;
        fs::set_permissions(&readelf, fs::Permissions::from_mode(0o755))?;
        let path = prepend_path(&stubs)?.to_string_lossy().into_owned();
        Ok(vec![
            ("LLVM_BOLT".to_owned(), bolt.to_string_lossy().into_owned()),
            (
                "MERGE_FDATA".to_owned(),
                merge.to_string_lossy().into_owned(),
            ),
            ("PATH".to_owned(), path),
        ])
    }
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[test]
fn the_training_projects_are_ten_of_each_kind_and_bolt_takes_three() -> Result<()> {
    for language in ["java", "kotlin", "mixed"] {
        assert_eq!(PgoFixture::projects(&["--language", language])?.len(), 10);
        assert_eq!(
            PgoFixture::projects(&["--language", language, "--bolt"])?.len(),
            3
        );
        assert_eq!(
            PgoFixture::projects(&["--language", language, "--half"])?.len(),
            5
        );
    }
    Ok(())
}

#[test]
fn every_training_project_is_in_the_corpus() -> Result<()> {
    let dir = repo_root()?.join("crates/vlie-corpus/src/check_corpus/projects");
    let mut known = String::new();
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            known.push_str(&fs::read_to_string(&path)?);
        }
    }
    let missing: Vec<String> = PgoFixture::projects(&[])?
        .into_iter()
        .filter(|name| !known.contains(&format!("\"{name}\"")))
        .collect();
    assert_eq!(missing, Vec::<String>::new());
    Ok(())
}

#[test]
fn training_runs_every_scenario_from_a_cold_and_a_warm_start() -> Result<()> {
    let fx = PgoFixture::new()?;
    let engine = fx.engine(1, "", "")?;
    let result = fx.train(&engine, "jsoup")?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let runs = fx.runs()?;
    for scenario in ["lsp", "mcp"] {
        let starts: Vec<&str> = runs
            .iter()
            .filter(|r| r.get(2).map(String::as_str) == Some(scenario))
            .map(|r| r[0].as_str())
            .collect();
        assert_eq!(starts, vec!["cold", "warm"]);
    }
    let checks: Vec<&Vec<String>> = runs
        .iter()
        .filter(|r| {
            r.get(2).map(String::as_str) == Some("check")
                && r.get(3).is_some_and(|rest| rest.starts_with("--all "))
        })
        .collect();
    let check_starts: Vec<&str> = checks.iter().map(|r| r[0].as_str()).collect();
    assert_eq!(check_starts, vec!["cold", "warm"]);
    assert!(checks.iter().all(|r| r[3].ends_with(" --no-sync")));

    // Every run of a scenario adds to the same profile.
    let mut scenarios = Vec::new();
    for entry in fs::read_dir(fx.dir.join("raw"))? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            for file in fs::read_dir(entry.path())? {
                let file = file?;
                if file.path().extension().and_then(|e| e.to_str()) == Some("profraw") {
                    scenarios.push(entry.file_name().to_string_lossy().into_owned());
                }
            }
        }
    }
    scenarios.sort();
    assert_eq!(scenarios, vec!["cli", "lsp", "mcp"]);

    let status = Command::new("git")
        .arg("-C")
        .arg(fx.corpus.join("jsoup"))
        .args(["status", "--porcelain"])
        .output()?;
    assert!(status.status.success());
    let status_lines: Vec<&str> = std::str::from_utf8(&status.stdout)?.lines().collect();
    assert_eq!(
        status_lines,
        vec!["A  A.java", "A  B.kt"],
        "a source changed"
    );

    let jobs: BTreeSet<String> = fs::read_to_string(fx.dir.join("jobs"))?
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    assert_eq!(
        jobs,
        BTreeSet::from(["1".to_owned()]),
        "the threads of an instrumented engine slow each other down"
    );
    Ok(())
}

#[test]
fn training_fails_on_a_crash_or_a_missing_project_or_an_empty_profile() -> Result<()> {
    let fx = PgoFixture::new()?;
    let result = fx.train(&fx.engine(3, "", "")?, "jsoup")?;
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("jsoup, cold cli: check exited 3"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    for (method, scenario) in [("textDocument/diagnostic", "lsp"), ("tools/call", "mcp")] {
        let result = fx.train(&fx.engine(1, "", method)?, "jsoup")?;
        assert_eq!(result.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(&format!("jsoup, cold {scenario}: ")),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    let result = fx.train(&fx.engine(1, "lsp", "")?, "jsoup")?;
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("the lsp training wrote no profile"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    fs::rename(fx.corpus.join("jsoup"), fx.dir.join("elsewhere"))?;
    let result = fx.train(&fx.engine(1, "", "")?, "jsoup")?;
    assert_eq!(result.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("training project jsoup is missing"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

#[test]
fn merge_gives_each_scenario_the_same_weight() -> Result<()> {
    let fx = PgoFixture::new()?;
    // The backslash is part of a Windows path.
    let raw = fx.dir.join(r"a\_temp");
    for (scenario, count) in [("cli", 9000), ("lsp", 300), ("mcp", 2000)] {
        let dir = raw.join(scenario);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("a.profraw"), format!("{count}\n"))?;
    }
    let profdata = fx.script(
        "llvm-profdata",
        &format!(
            r#"if [ "$1" = show ]; then echo "Total count: $(cat "$3")"; exit; fi
echo "$@" >> "{log}"
case "$3" in --weighted-input=*) echo merged > "${{2#--output=}}" ;; *) cat "$3" > "${{2#--output=}}" ;; esac"#,
            log = fx.log.display()
        ),
    )?;
    let out = fx.dir.join("out").join("vlie.profdata");
    let raw_str = raw.to_string_lossy().into_owned();
    let out_str = out.to_string_lossy().into_owned();
    let profdata_str = profdata.to_string_lossy().into_owned();
    let result = fx.pgo(
        &["merge", &raw_str, &out_str],
        &[("LLVM_PROFDATA", &profdata_str)],
    )?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read_to_string(&out)?, "merged\n");

    let log_text = fs::read_to_string(&fx.log)?;
    let last_line = log_text.lines().last().context("empty llvm-profdata log")?;
    let weights: Vec<&str> = last_line
        .split_whitespace()
        .skip(2)
        .map(|arg| {
            arg.rsplit_once('/')
                .map_or(arg, |(head, _)| head)
                .split(',')
                .next()
                .unwrap_or("")
        })
        .collect();
    assert_eq!(
        weights,
        vec![
            "--weighted-input=1",
            "--weighted-input=30",
            "--weighted-input=5",
        ]
    );

    fs::remove_file(raw.join("lsp").join("a.profraw"))?;
    let result = fx.pgo(
        &["merge", &raw_str, &out_str],
        &[("LLVM_PROFDATA", &profdata_str)],
    )?;
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("no .profraw files in"));
    Ok(())
}

#[test]
fn bolt_rewrites_an_elf_binary_in_place_from_an_instrumented_run() -> Result<()> {
    let fx = PgoFixture::new()?;
    let binary = fx.dir.join("vlie-elf");
    let mut bytes = ELF_MAGIC.to_vec();
    bytes.extend_from_slice(b"\0original");
    fs::write(&binary, &bytes)?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    let env_owned = fx.bolt_tools(0, false)?;
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let bin_str = binary.to_string_lossy().into_owned();
    let result = fx.pgo(&["bolt", &bin_str], &env_refs)?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(fs::read_to_string(&binary)?, "#!/bin/sh\nexit 0\n");
    let args = fs::read_to_string(fx.dir.join("bolt-args"))?;
    assert!(args.contains("-instrument"));
    assert!(args.contains("-instrumentation-file-append-pid"));
    assert!(args.contains("-reorder-blocks=ext-tsp"));
    Ok(())
}

#[test]
fn bolt_dumps_a_static_binary_profile_on_a_timer_one_file_per_process() -> Result<()> {
    let fx = PgoFixture::new()?;
    let binary = fx.dir.join("vlie-static");
    let mut bytes = ELF_MAGIC.to_vec();
    bytes.extend_from_slice(b"\0original");
    fs::write(&binary, &bytes)?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    let env_owned = fx.bolt_tools(0, true)?;
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let bin_str = binary.to_string_lossy().into_owned();
    let result = fx.pgo(&["bolt", &bin_str], &env_refs)?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let args = fs::read_to_string(fx.dir.join("bolt-args"))?;
    assert!(args.contains("-instrumentation-sleep-time=1"));
    assert!(args.contains("-instrumentation-no-counters-clear"));
    assert!(!args.contains("append-pid"));
    // Nine projects, three scenarios, two starts: a file for each process.
    assert_eq!(
        fs::read_to_string(fx.dir.join("merged"))?,
        "trained\n".repeat(54)
    );
    assert_eq!(fs::read_to_string(&binary)?, "#!/bin/sh\nexit 0\n");
    Ok(())
}

#[test]
fn bolt_keeps_the_binary_when_the_optimized_one_cannot_start() -> Result<()> {
    let fx = PgoFixture::new()?;
    let binary = fx.dir.join("vlie-elf");
    let mut bytes = ELF_MAGIC.to_vec();
    bytes.extend_from_slice(b"\0original");
    fs::write(&binary, &bytes)?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    let env_owned = fx.bolt_tools(3, false)?;
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let bin_str = binary.to_string_lossy().into_owned();
    let result = fx.pgo(&["bolt", &bin_str], &env_refs)?;
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("exited 3 on 'vlied --build-id'"));
    assert_eq!(fs::read(&binary)?, bytes);
    Ok(())
}

#[test]
fn bolt_refuses_a_binary_that_is_not_elf() -> Result<()> {
    let fx = PgoFixture::new()?;
    let binary = fx.dir.join("vlie-macho");
    fs::write(&binary, b"\xcf\xfa\xed\xfe")?;
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755))?;
    let env_owned = fx.bolt_tools(0, false)?;
    let env_refs: Vec<(&str, &str)> = env_owned
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let bin_str = binary.to_string_lossy().into_owned();
    let result = fx.pgo(&["bolt", &bin_str], &env_refs)?;
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("ELF targets only"));
    Ok(())
}

#[test]
fn compare_reports_both_binaries_and_a_ratio() -> Result<()> {
    let fx = PgoFixture::new()?;
    let fast = fx.engine(0, "", "")?;
    fx.bolt_projects()?;
    let fast_str = fast.to_string_lossy().into_owned();
    let result = fx.pgo(&["compare", &fast_str, &fast_str, "1"], &[])?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stdout.contains("| baseline `dist` |"));
    assert!(stdout.contains("Optimized / baseline wall time:"));
    Ok(())
}

#[test]
fn release_builds_with_a_collected_profile_and_bolt_on_linux_only() -> Result<()> {
    let text = release_workflows()?;
    for needle in [
        "-C profile-generate",
        "-C profile-use=$RUNNER_TEMP/vlie.profdata",
        "tools/pgo.sh train",
        "tools/pgo.sh merge",
        r#""$VLIE_XTASK" pgo-train list"#,
    ] {
        assert!(text.contains(needle), "missing {needle}");
    }
    assert!(
        !text.contains("pgo-train.py"),
        "release workflows must not reference pgo-train.py"
    );
    let prep_start = text
        .find("      - name: Prepare the training projects\n")
        .context("missing Prepare the training projects step")?;
    let prep_end = text
        .find("      - name: Build the instrumented engine")
        .context("missing Build the instrumented engine step")?;
    let prep = &text[prep_start..prep_end];
    assert!(
        !prep.contains("python"),
        "Prepare the training projects should not install or run python"
    );
    let build_start = text
        .find("      - name: Build the client and engine\n")
        .context("missing Build the client and engine step")?;
    let build_end = text
        .find("      - name: Install BOLT")
        .context("missing Install BOLT step")?;
    let build = &text[build_start..build_end];
    assert!(build.contains("--emit-relocs"));
    assert!(build.contains(r#"[ "$RUNNER_OS" = "Linux" ]"#));

    for step in ["Install BOLT", "Lay out the engine with BOLT"] {
        let marker = format!("- name: {step}");
        let start = text.find(&marker).context("missing BOLT step")?;
        let body = text[start..].split("\n      - ").next().unwrap_or("");
        assert!(
            body.contains("if: runner.os == 'Linux' && matrix.platform != 'linux-x64-musl'"),
            "{step} missing Linux/non-x64-musl guard"
        );
    }
    Ok(())
}

#[test]
fn developer_builds_never_enable_the_passes() -> Result<()> {
    let root = repo_root()?;
    for rel in [
        "Cargo.toml",
        "mise.toml",
        ".cargo/config.toml",
        "rust-toolchain.toml",
    ] {
        let file = root.join(rel);
        if file.exists() {
            let text = fs::read_to_string(&file)?.to_ascii_lowercase();
            for flag in ["profile-generate", "profile-use", "emit-relocs", "bolt"] {
                assert!(!text.contains(flag), "{rel} names {flag}");
            }
        }
    }
    Ok(())
}

#[test]
fn pgo_train_rejects_unknown_project_and_missing_merge_fdata() -> Result<()> {
    let bad_list = Command::new(xtask())
        .args(["pgo-train", "list", "--project", "nonexistent"])
        .output()?;
    assert_eq!(bad_list.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&bad_list.stderr)
            .contains("::error::pgo: nonexistent isn't a training project")
    );

    let fx = PgoFixture::new()?;
    let engine = fx.engine(0, "", "")?;
    let bad_static = Command::new(xtask())
        .args(["pgo-train", "run"])
        .arg(&engine)
        .args(["--project", "jsoup", "--static-profile"])
        .arg(fx.dir.join("profile.fdata"))
        .env("VLIE_PGO_CORPUS", &fx.corpus)
        .output()?;
    assert_eq!(bad_static.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&bad_static.stderr)
            .contains("::error::pgo: --static-profile requires --merge-fdata")
    );
    Ok(())
}

#[test]
fn training_exercises_complete_cli_lsp_and_mcp_sequences_in_order() -> Result<()> {
    let fx = PgoFixture::new()?;
    let trace_path = fx.dir.join("trace.jsonl");
    let engine = fx.dir.join("vlied-trace");
    let trace_json = serde_json::to_string(&trace_path.to_string_lossy().into_owned())?;
    let body = format!(
        r#"#!/usr/bin/env python3
import json, os, pathlib, sys
args = sys.argv[1:]
command = args[1]
cache = pathlib.Path(os.environ.get("XDG_CACHE_HOME", "/nonexistent"))
start = "warm" if (cache / "vlie").exists() else "cold"
if cache.is_dir():
    (cache / "vlie").mkdir(exist_ok=True)
events = [{{"kind": "cli", "start": start, "args": args}}]
if command == "lsp":
    while head := sys.stdin.buffer.readline():
        sys.stdin.buffer.readline()
        msg = json.loads(sys.stdin.buffer.read(int(head.split(b":")[1])))
        events.append({{"kind": "lsp", "start": start, "method": msg.get("method"), "params": msg.get("params")}})
        replies = []
        if "id" in msg:
            replies.append({{"id": msg["id"], "result": {{}}}})
        if msg.get("method") == "initialized":
            replies.append({{"method": "$/logTrace", "params": {{"message": "indexed 2 files"}}}})
        for reply in replies:
            raw = json.dumps(reply).encode()
            sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(raw) + raw)
        sys.stdout.buffer.flush()
elif command == "mcp":
    for line in sys.stdin:
        msg = json.loads(line)
        events.append({{"kind": "mcp", "start": start, "method": msg.get("method"), "params": msg.get("params")}})
        print(json.dumps({{"id": msg["id"], "result": {{}}}}), flush=True)
raw = os.environ.get("LLVM_PROFILE_FILE")
if raw:
    with open(raw.replace("%m", "0"), "a") as profile:
        profile.write("raw")
with open({trace_json}, "a") as out:
    for ev in events:
        out.write(json.dumps(ev) + "\n")
sys.exit(0 if command in ("lsp", "mcp") else 1)
"#
    );
    fs::write(&engine, body)?;
    fs::set_permissions(&engine, fs::Permissions::from_mode(0o755))?;

    let result = fx.train(&engine, "jsoup")?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );

    let events: Vec<serde_json::Value> = fs::read_to_string(&trace_path)?
        .lines()
        .map(serde_json::from_str)
        .collect::<std::result::Result<_, _>>()?;

    // Verify CLI command sequence in order across both starts: the first
    // `check --all` starts cold and populates the cache for the rest of pass 1
    // and all of pass 2.
    let cli_cmds: Vec<&str> = events
        .iter()
        .filter(|e| e["kind"] == "cli")
        .map(|e| e["args"][1].as_str().unwrap_or(""))
        .collect();
    let expected_cli_per_start = [
        "check", "check", "check", "fmt", "outline", "def", "refs", "hover", "symbols", "fmt",
        "outline", "def", "refs", "hover", "symbols",
    ];
    let mut expected_all_cli: Vec<&str> = Vec::new();
    expected_all_cli.extend_from_slice(&expected_cli_per_start);
    expected_all_cli.extend_from_slice(&expected_cli_per_start);
    expected_all_cli.extend_from_slice(&["lsp", "lsp", "mcp", "mcp"]);
    assert_eq!(cli_cmds, expected_all_cli);

    let check_all_starts: Vec<&str> = events
        .iter()
        .filter(|e| e["kind"] == "cli" && e["args"][1] == "check" && e["args"][2] == "--all")
        .map(|e| e["start"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(check_all_starts, vec!["cold", "warm"]);

    let overlay_files: Vec<&str> = events
        .iter()
        .filter(|e| e["kind"] == "cli" && e["args"][1] == "check" && e["args"][2] != "--all")
        .filter_map(|e| e["args"][2].as_str())
        .map(|p| {
            Path::new(p)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
        })
        .collect();
    assert_eq!(overlay_files, vec!["B.kt", "A.java", "B.kt", "A.java"]);

    // Verify the complete ordered LSP request/notification sequence and file order
    // for both cold and warm starts.
    let mut expected_lsp = vec!["initialize", "initialized"];
    for _file in ["A.java", "B.kt"] {
        expected_lsp.extend_from_slice(&[
            "textDocument/didOpen",
            "textDocument/diagnostic",
            "textDocument/documentSymbol",
            "textDocument/foldingRange",
            "textDocument/semanticTokens/full",
            "textDocument/codeLens",
            "textDocument/inlayHint",
            "textDocument/formatting",
        ]);
        for _word in 0..2 {
            expected_lsp.extend_from_slice(&[
                "textDocument/hover",
                "textDocument/definition",
                "textDocument/typeDefinition",
                "textDocument/implementation",
                "textDocument/documentHighlight",
                "textDocument/signatureHelp",
                "textDocument/prepareRename",
                "textDocument/references",
                "textDocument/codeAction",
                "workspace/symbol",
                "textDocument/rename",
            ]);
        }
        for _word in 0..2 {
            for _key in 0..4 {
                expected_lsp
                    .extend_from_slice(&["textDocument/didChange", "textDocument/completion"]);
            }
            expected_lsp.extend_from_slice(&[
                "textDocument/diagnostic",
                "textDocument/didChange",
                "textDocument/diagnostic",
            ]);
        }
    }
    expected_lsp.extend_from_slice(&[
        "textDocument/didClose",
        "textDocument/didClose",
        "shutdown",
        "exit",
    ]);

    for start in ["cold", "warm"] {
        let lsp_events: Vec<&serde_json::Value> = events
            .iter()
            .filter(|e| e["kind"] == "lsp" && e["start"] == start)
            .collect();
        let lsp_methods: Vec<&str> = lsp_events
            .iter()
            .filter_map(|e| e["method"].as_str())
            .collect();
        assert_eq!(lsp_methods, expected_lsp, "{start} LSP method sequence");

        let opened: Vec<&str> = lsp_events
            .iter()
            .filter(|e| e["method"] == "textDocument/didOpen")
            .filter_map(|e| e["params"]["textDocument"]["uri"].as_str())
            .map(|uri| uri.rsplit('/').next().unwrap_or(uri))
            .collect();
        assert_eq!(opened, vec!["A.java", "B.kt"], "{start} LSP didOpen order");

        let closed: Vec<&str> = lsp_events
            .iter()
            .filter(|e| e["method"] == "textDocument/didClose")
            .filter_map(|e| e["params"]["textDocument"]["uri"].as_str())
            .map(|uri| uri.rsplit('/').next().unwrap_or(uri))
            .collect();
        assert_eq!(closed, vec!["A.java", "B.kt"], "{start} LSP didClose order");
    }

    // Verify MCP tool calls, order (overview, B.kt relations/diagnostics/rename, A.java relations/diagnostics/rename/signature), and dry_run parameters.
    for start in ["cold", "warm"] {
        let mcp_calls: Vec<&serde_json::Value> = events
            .iter()
            .filter(|e| e["kind"] == "mcp" && e["start"] == start)
            .collect();
        assert_eq!(mcp_calls.len(), 8, "{start} MCP call count");
        assert!(mcp_calls.iter().all(|e| e["method"] == "tools/call"
            && e["params"]["name"] == "vlie_eval"
            && e["params"]["arguments"]["no_sync"] == true));
        // Calls 0..=7: overview, B.kt (relations, diagnostics, rename), A.java (relations, diagnostics, rename, signature).
        assert!(
            mcp_calls[1]["params"]["arguments"]["script"]
                .as_str()
                .is_some_and(|s| s.starts_with("path = \"B.kt\"\n"))
        );
        assert!(
            mcp_calls[4]["params"]["arguments"]["script"]
                .as_str()
                .is_some_and(|s| s.starts_with("path = \"A.java\"\n"))
        );
        for dry_run_idx in [3, 6, 7] {
            assert_eq!(
                mcp_calls[dry_run_idx]["params"]["arguments"]["mode"],
                "dry_run"
            );
            assert_eq!(
                mcp_calls[dry_run_idx]["params"]["arguments"]["allow_dirty"],
                true
            );
        }
        for read_only_idx in [0, 1, 2, 4, 5] {
            assert!(
                mcp_calls[read_only_idx]["params"]["arguments"]
                    .get("mode")
                    .is_none()
            );
        }
    }
    Ok(())
}

#[test]
fn pgo_sh_fallback_invokes_cargo_run_with_manifest_path_when_vlie_xtask_is_unset() -> Result<()> {
    let fx = PgoFixture::new()?;
    let engine = fx.engine(1, "", "")?;
    let repo = repo_root()?;
    let caller_dir = fx.dir.join("outside");
    fs::create_dir_all(&caller_dir)?;

    let stub_bin = fx.dir.join("stub-cargo");
    fs::create_dir_all(&stub_bin)?;
    let cargo_stub = stub_bin.join("cargo");
    fs::write(
        &cargo_stub,
        r#"#!/bin/sh
set -eu
test "$1" = "run"
test "$2" = "--manifest-path"
test "$3" = "$EXPECTED_MANIFEST"
test "$4" = "--locked"
test "$5" = "--quiet"
test "$6" = "-p"
test "$7" = "vlie-xtask"
test "$8" = "--"
test "$9" = "pgo-train"
shift 8
exec "$XTASK_BINARY" "$@"
"#,
    )?;
    fs::set_permissions(&cargo_stub, fs::Permissions::from_mode(0o755))?;

    let raw = fx.dir.join("raw-fallback");
    let result = Command::new("bash")
        .arg(repo.join("tools/pgo.sh"))
        .args(["train"])
        .arg(&engine)
        .arg(&raw)
        .args(["--project", "jsoup"])
        .current_dir(&caller_dir)
        .env("PATH", prepend_path(&stub_bin)?)
        .env("EXPECTED_MANIFEST", repo.join("Cargo.toml"))
        .env("XTASK_BINARY", xtask())
        .env("VLIE_PGO_CORPUS", &fx.corpus)
        .env_remove("VLIE_XTASK")
        .output()?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    for scenario in ["cli", "lsp", "mcp"] {
        assert!(raw.join(scenario).join("vlie-0.profraw").is_file());
    }
    Ok(())
}
