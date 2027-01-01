// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression checks for the profile-guided optimization and BOLT release pipeline.

#![cfg(unix)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::{Context, Result};
use tempfile::TempDir;

use crate::support::{prepend_path, release_workflows, repo_root};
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
        vlie_test_support::write_executable(&path, format!("#!/bin/sh\n{body}\n"))?;
        Ok(path)
    }

    /// Keep the stub's real coverage counters separate from the simulated
    /// training profiles. Only this fixture owns its raw training directory.
    fn profile_environment(&self) -> String {
        let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let coverage = std::env::var("LLVM_PROFILE_FILE").unwrap_or_else(|_| {
            self.dir
                .join("stub-coverage-%p-%m.profraw")
                .to_string_lossy()
                .into_owned()
        });
        format!(
            "VLIE_TEST_STUB_PROFILE=\"${{LLVM_PROFILE_FILE-}}\" VLIE_TEST_STUB_PROFILE_ROOT={} LLVM_PROFILE_FILE={}",
            quote(&self.dir.join("raw").to_string_lossy()),
            quote(&coverage),
        )
    }

    /// A stand-in that answers as `vlied --oneshot` does, logs each run,
    /// and adds to its scenario's raw profile as the instrumented build does.
    /// `silent` names a scenario that writes no profile, `refuses` a method
    /// that gets an error.
    fn engine(&self, status: i32, silent: &str, refuses: &str) -> Result<PathBuf> {
        let path = self.dir.join("vlied");
        let stub = crate::test_stub().to_string_lossy().into_owned();
        let sh_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let log = self.log.to_string_lossy().into_owned();
        let jobs = self.dir.join("jobs").to_string_lossy().into_owned();
        let body = format!(
            "#!/bin/sh\n{} VLIE_TEST_STUB_MODE=pgo-engine VLIE_TEST_STUB_LOG={} VLIE_TEST_STUB_JOBS={} VLIE_TEST_STUB_STATUS={} VLIE_TEST_STUB_SILENT={} VLIE_TEST_STUB_REFUSES={} exec {} \"$@\"\n",
            self.profile_environment(),
            sh_quote(&log),
            sh_quote(&jobs),
            status,
            sh_quote(silent),
            sh_quote(refuses),
            sh_quote(&stub),
        );
        vlie_test_support::write_executable(&path, body)?;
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
        let mut command = Command::new(xtask());
        command
            .arg("pgo")
            .args(args)
            .env("VLIE_PGO_CORPUS", &self.corpus)
            .env("PLATFORM", "fixture")
            .env_remove("GITHUB_STEP_SUMMARY");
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
        vlie_test_support::write_executable(&readelf, readelf_body)?;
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
    let dir = repo_root()?.join("crates/tools/vlie-real-project-corpus/src/check_corpus/projects");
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
fn a_training_stub_never_writes_to_the_callers_coverage_pattern() -> Result<()> {
    let fx = PgoFixture::new()?;
    let engine = fx.engine(0, "", "")?;
    let outer = tempfile::tempdir()?;
    let pattern = outer.path().join("vlie-%p-%4m.profraw");
    let command = |profile: &Path| {
        Command::new(&engine)
            .args(["--oneshot", "check"])
            .env("LLVM_PROFILE_FILE", profile)
            .env("XDG_CACHE_HOME", &fx.dir)
            .output()
    };
    let result = command(&pattern)?;
    assert!(result.status.success(), "{result:?}");
    assert!(
        !pattern.exists(),
        "a stub wrote to the outer profile pattern"
    );

    let scenario = fx.dir.join("raw/cli");
    fs::create_dir_all(&scenario)?;
    let result = command(&scenario.join("vlie-%m.profraw"))?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(fs::read(scenario.join("vlie-0.profraw"))?, b"raw");
    fs::write(&pattern, b"protected")?;
    let result = command(&pattern)?;
    assert!(result.status.success(), "{result:?}");
    assert_eq!(fs::read(&pattern)?, b"protected");
    let result = command(&outer.path().join("vlie-%m.profraw"))?;
    assert!(result.status.success(), "{result:?}");
    assert!(!outer.path().join("vlie-0.profraw").exists());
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

    for (method, scenario) in [
        ("textDocument/diagnostic", "lsp"),
        ("textDocument/hover", "lsp"),
        ("textDocument/completion", "lsp"),
        ("shutdown", "lsp"),
        ("tools/call", "mcp"),
        // A rename may be refused, but only by a script that ran.
        ("tools/call:dry_run", "mcp"),
    ] {
        let result = fx.train(&fx.engine(1, "", method)?, "jsoup")?;
        assert_eq!(result.status.code(), Some(1), "{method}");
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
    vlie_test_support::write_executable(&binary, &bytes)?;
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
    vlie_test_support::write_executable(&binary, &bytes)?;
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
    vlie_test_support::write_executable(&binary, &bytes)?;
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
    vlie_test_support::write_executable(&binary, b"\xcf\xfa\xed\xfe")?;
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
    let json = fx.dir.join("compare.json").to_string_lossy().into_owned();
    let result = fx.pgo(
        &["compare", &fast_str, &fast_str, "1", "--json", &json],
        &[("PGO", "false"), ("BOLT", "true")],
    )?;
    assert!(
        result.status.success(),
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(stdout.contains("| baseline `dist` |"));
    assert!(stdout.contains("| BOLT |"));
    assert!(stdout.contains("Optimized / baseline wall time:"));
    let comparison: serde_json::Value = serde_json::from_str(&fs::read_to_string(&json)?)?;
    assert_eq!(comparison["platform"], "fixture");
    assert_eq!(comparison["passes"], serde_json::json!(["BOLT"]));
    assert_eq!(comparison["runs"], 1);
    assert!(
        comparison["ratio"]
            .as_f64()
            .is_some_and(|ratio| ratio > 0.0)
    );
    let unnamed = fx.pgo(&["compare", &fast_str, &fast_str, "1"], &[])?;
    assert!(!unnamed.status.success());
    assert!(String::from_utf8_lossy(&unnamed.stderr).contains("name the passes"));
    Ok(())
}

#[test]
fn the_release_build_can_collect_a_profile_and_lay_out_the_engine() -> Result<()> {
    let text = release_workflows()?;
    for needle in [
        "-C profile-generate",
        "-C profile-use=$PROFILE",
        "mise run pgo:prepare",
        "mise run pgo:train",
        "mise run pgo:merge target/pgo-raw target/vlie.profdata",
        "echo \"PROFILE=$directory/target/vlie.profdata\"",
        "mise run pgo:bolt \"$ENGINE\"",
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
    // The unit tests of `release/passes.rs` hold which steps run.
    Ok(())
}

#[test]
fn developer_builds_never_enable_the_passes() -> Result<()> {
    let root = repo_root()?;
    let check = |place: &str, text: &str| {
        let text = text.to_ascii_lowercase();
        for flag in ["profile-generate", "profile-use", "emit-relocs", "bolt"] {
            assert!(!text.contains(flag), "{place} names {flag}");
        }
    };
    for rel in ["Cargo.toml", ".cargo/config.toml", "rust-toolchain.toml"] {
        let file = root.join(rel);
        if file.exists() {
            check(rel, &fs::read_to_string(&file)?);
        }
    }
    // The `pgo:*` tasks belong to the release build, and no other task uses one.
    let mut config: toml::Table = toml::from_str(&fs::read_to_string(root.join("mise.toml"))?)?;
    let tasks = config
        .get_mut("tasks")
        .and_then(toml::Value::as_table_mut)
        .context("the tasks of mise.toml")?;
    let all = tasks.len();
    tasks.retain(|name, _| !name.starts_with("pgo:"));
    assert_eq!(all - tasks.len(), 5);
    let text = config.to_string();
    check("mise.toml", &text);
    assert!(!text.contains("pgo"), "a task of mise.toml trains a build");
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
fn a_static_profile_is_trained_one_project_at_a_time() -> Result<()> {
    let fx = PgoFixture::new()?;
    let engine = fx.engine(1, "", "")?;
    let profiles = fx.dir.join("raw");
    for conflict in [
        vec!["--parallel".to_owned()],
        vec![
            "--profiles".to_owned(),
            profiles.to_string_lossy().into_owned(),
        ],
    ] {
        let result = Command::new(xtask())
            .args(["pgo-train", "run"])
            .arg(&engine)
            .args(["--project", "jsoup", "--merge-fdata", "true"])
            .arg("--static-profile")
            .arg(fx.dir.join("profile.fdata"))
            .args(&conflict)
            .env("VLIE_PGO_CORPUS", &fx.corpus)
            .output()?;
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert_eq!(result.status.code(), Some(2), "{conflict:?}: {stderr}");
        assert!(stderr.contains("cannot be used with"), "{stderr}");
    }
    Ok(())
}

#[test]
fn training_exercises_complete_cli_lsp_and_mcp_sequences_in_order() -> Result<()> {
    let fx = PgoFixture::new()?;
    let trace_path = fx.dir.join("trace.jsonl");
    let engine = fx.dir.join("vlied-trace");
    let stub = crate::test_stub().to_string_lossy().into_owned();
    let sh_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let trace = trace_path.to_string_lossy().into_owned();
    let body = format!(
        "#!/bin/sh\n{} VLIE_TEST_STUB_MODE=pgo-trace VLIE_TEST_STUB_TRACE={} exec {} \"$@\"\n",
        fx.profile_environment(),
        sh_quote(&trace),
        sh_quote(&stub),
    );
    vlie_test_support::write_executable(&engine, body)?;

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
