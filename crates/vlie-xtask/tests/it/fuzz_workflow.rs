// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the fuzzing workflow against the fuzz workspace and the workflows
//! around it.

use std::collections::BTreeSet;
use std::fs;
#[cfg(target_os = "linux")]
use std::io::Write as _;
#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::Command;

use anyhow::{Context as _, Result, ensure};
use serde_json::Value;

#[cfg(target_os = "linux")]
use crate::executable::write_executable;
#[cfg(target_os = "linux")]
use crate::support::prepend_path;
use crate::support::{repo_root, workflow_jobs};

fn read(path: &str) -> Result<String> {
    let text = fs::read_to_string(repo_root()?.join(path)).with_context(|| path.to_owned())?;
    Ok(text.replace("\r\n", "\n"))
}

fn targets() -> Result<Vec<String>> {
    let manifest: toml::Table = toml::from_str(&read("fuzz/Cargo.toml")?)?;
    Ok(manifest["bin"]
        .as_array()
        .context("`[[bin]]` entries")?
        .iter()
        .filter_map(|bin| Some(bin.get("name")?.as_str()?.to_owned()))
        .collect())
}

/// The steps of the fuzzing job.
fn steps() -> Result<Vec<Value>> {
    let workflow: Value = oneyaml::from_str(&read(".github/workflows/fuzz.yml")?)?;
    workflow["jobs"]["fuzz"]["steps"]
        .as_array()
        .context("the steps of the `fuzz` job")
        .cloned()
}

/// The place and value of the one step `matches` picks.
fn step(steps: &[Value], matches: impl Fn(&Value) -> bool) -> Result<(usize, &Value)> {
    let mut found = steps.iter().enumerate().filter(|(_, step)| matches(step));
    let step = found.next().context("no such step")?;
    ensure!(found.next().is_none(), "two such steps");
    Ok(step)
}

fn named<'a>(steps: &'a [Value], name: &str) -> Result<(usize, &'a Value)> {
    step(steps, |step| step["name"] == name)
}

fn using<'a>(steps: &'a [Value], action: &str) -> Result<(usize, &'a Value)> {
    step(steps, |step| {
        step["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with(action))
    })
}

fn script(step: &Value) -> Result<&str> {
    step["run"].as_str().context("`run:`")
}

#[test]
fn every_fuzz_target_has_a_matrix_job() -> Result<()> {
    let targets = targets()?;
    let targets: BTreeSet<&str> = targets.iter().map(String::as_str).collect();
    let workflow = read(".github/workflows/fuzz.yml")?;
    let matrix: BTreeSet<&str> = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- target: "))
        .collect();
    assert_eq!(matrix, targets);
    Ok(())
}

#[test]
fn fuzzing_runs_at_night_and_by_hand_but_never_for_a_change() -> Result<()> {
    let workflow = read(".github/workflows/fuzz.yml")?;
    let (_, after) = workflow.split_once("\non:\n").context("`on:`")?;
    let triggers: Vec<&str> = after
        .lines()
        .take_while(|line| line.starts_with(' '))
        .map(str::trim)
        .collect();
    assert_eq!(triggers, ["workflow_call:", "workflow_dispatch:"]);

    let nightly = read(".github/workflows/nightly.yml")?;
    let jobs = workflow_jobs(&nightly)?;
    assert!(jobs["fuzz"].contains("uses: ./.github/workflows/fuzz.yml"));
    assert!(jobs["fuzz"].contains("if: needs.gate.outputs.run == 'true'"));
    assert!(!read(".github/workflows/ci.yml")?.contains("workflows/fuzz.yml"));
    Ok(())
}

#[test]
fn both_fuzz_workflows_pin_the_same_toolchain() -> Result<()> {
    let workflow = read(".github/workflows/fuzz.yml")?;
    let toolchain = workflow
        .lines()
        .find_map(|line| line.trim().strip_prefix("FUZZ_TOOLCHAIN: "))
        .context("`FUZZ_TOOLCHAIN`")?;
    let code_checks = read(".github/workflows/code-checks.yml")?;
    assert!(code_checks.contains(&format!("rustup run {toolchain} cargo fuzz run")));
    Ok(())
}

#[test]
fn each_target_fuzzes_for_an_hour_between_restoring_and_saving_its_corpus() -> Result<()> {
    let steps = steps()?;
    let (restore_at, restore) = using(&steps, "actions/cache/restore@")?;
    let (fuzz_at, fuzz) = named(&steps, "Fuzz for an hour")?;
    let (cmin_at, cmin) = named(&steps, "Minimize the corpus")?;
    let (save_at, save) = using(&steps, "actions/cache/save@")?;
    assert!(restore_at < fuzz_at && fuzz_at < cmin_at && cmin_at < save_at);

    assert_eq!(fuzz["id"], "fuzz");
    assert!(fuzz["continue-on-error"].is_null());
    let run = script(fuzz)?;
    for part in [
        "rustup run \"$FUZZ_TOOLCHAIN\"",
        "cargo fuzz run",
        "\"fuzz/corpus/$TARGET\" \"fuzz/target/seeds/$TARGET\"",
        "-max_total_time=3600",
        "-timeout=60",
    ] {
        assert!(run.contains(part), "missing {part}");
    }

    let key = save["with"]["key"].as_str().context("`key:`")?;
    let prefix = restore["with"]["restore-keys"]
        .as_str()
        .context("`restore-keys:`")?;
    assert_eq!(restore["with"]["key"], key);
    assert!(key.starts_with(prefix) && prefix.contains("matrix.target"));
    assert!(key.contains("github.run_id"));
    for step in [restore, save] {
        assert_eq!(step["with"]["path"], "fuzz/corpus/${{ matrix.target }}");
    }
    // A finding fails the fuzz step, and the corpus is still kept.
    for step in [cmin, save] {
        assert_eq!(
            step["if"],
            "${{ !cancelled() && steps.fuzz.outcome != 'skipped' }}"
        );
    }
    Ok(())
}

#[test]
fn fuzzing_and_minimizing_bound_the_process_apart_from_one_allocation() -> Result<()> {
    let workflow: Value = oneyaml::from_str(&read(".github/workflows/fuzz.yml")?)?;
    let job = &workflow["jobs"]["fuzz"];
    assert_eq!(
        job["env"]["RSS_LIMIT_MB"],
        "${{ matrix.rss_limit_mb || 2048 }}"
    );
    let raised: Vec<(&str, u64)> = job["strategy"]["matrix"]["include"]
        .as_array()
        .context("`include:`")?
        .iter()
        .filter_map(|entry| Some((entry["target"].as_str()?, entry["rss_limit_mb"].as_u64()?)))
        .collect();
    assert_eq!(raised, [("full_pipeline", 4096)]);

    let steps = steps()?;
    for name in ["Fuzz for an hour", "Minimize the corpus"] {
        let run = script(named(&steps, name)?.1)?;
        let (_, options) = run.split_once(" -- ").context("libFuzzer options")?;
        for option in ["-rss_limit_mb=\"$RSS_LIMIT_MB\"", "-malloc_limit_mb=2048"] {
            assert!(options.contains(option), "{name}: missing {option}");
        }
    }
    Ok(())
}

#[test]
fn a_finding_fails_the_job_and_uploads_its_input() -> Result<()> {
    let steps = steps()?;
    let (fuzz_at, _) = named(&steps, "Fuzz for an hour")?;
    let (upload_at, upload) = using(&steps, "actions/upload-artifact@")?;
    assert!(fuzz_at < upload_at);
    assert_eq!(upload["if"], "failure() && steps.fuzz.outcome == 'failure'");
    assert_eq!(
        upload["with"]["path"],
        "fuzz/artifacts/${{ matrix.target }}/"
    );
    assert_eq!(upload["with"]["name"], "fuzz-crash-${{ matrix.target }}");
    assert_eq!(upload["with"]["if-no-files-found"], "error");
    Ok(())
}

/// Runs a step's script in `dir` as Actions runs `shell: bash`.
#[cfg(target_os = "linux")]
fn bash(dir: &Path, script: &str) -> Command {
    let mut command = Command::new("bash");
    command
        .args(["--noprofile", "--norc", "-eo", "pipefail", "-c", script])
        .current_dir(dir);
    command
}

// The scripts use GNU `cp`, as the workflow's Ubuntu runner has it.
#[cfg(target_os = "linux")]
#[test]
fn the_seed_step_gives_every_target_its_inputs() -> Result<()> {
    let steps = steps()?;
    let seed = script(named(&steps, "Collect seed inputs")?.1)?;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let write = |path: &str, content: &[u8]| -> Result<()> {
        let path = root.join(path);
        fs::create_dir_all(path.parent().context("a parent")?)?;
        fs::write(path, content)?;
        Ok(())
    };
    write("tests/diagnostics/java/a/Same.java", b"class A {}")?;
    write("tests/diagnostics/java/b/Same.java", b"class B {}")?;
    write("tests/diagnostics/kotlin/a/C.kt", b"class C")?;
    write("fuzz/seeds/extension_manifest/m.toml", b"id = 1")?;
    let jars = root.join("crates/vlie-stubs/tests/fixtures");
    fs::create_dir_all(&jars)?;
    for (jar, entry) in [("classes", "p/A.class"), ("resources", "a.txt")] {
        let mut zip = zip::ZipWriter::new(fs::File::create(jars.join(format!("{jar}.jar")))?);
        zip.start_file(entry, zip::write::SimpleFileOptions::default())?;
        zip.write_all(jar.as_bytes())?;
        zip.finish()?;
    }

    for target in targets()? {
        let status = bash(root, seed).env("TARGET", &target).status()?;
        assert!(status.success(), "{target}: {status}");
    }
    let seeds = |target: &str| -> Result<BTreeSet<Vec<u8>>> {
        let mut pending = vec![root.join("fuzz/target/seeds").join(target)];
        let mut contents = BTreeSet::new();
        while let Some(path) = pending.pop() {
            if path.is_dir() {
                for entry in fs::read_dir(path)? {
                    pending.push(entry?.path());
                }
            } else {
                contents.insert(fs::read(path)?);
            }
        }
        Ok(contents)
    };
    let set = |inputs: &[&[u8]]| -> BTreeSet<Vec<u8>> {
        inputs.iter().map(|input| input.to_vec()).collect()
    };
    assert_eq!(seeds("java_parser")?, set(&[b"class A {}", b"class B {}"]));
    assert_eq!(seeds("kotlin_parser")?, set(&[b"class C"]));
    assert_eq!(
        seeds("full_pipeline")?,
        set(&[b"\0class A {}", b"\0class B {}", b"\x01class C"])
    );
    assert_eq!(seeds("class_reader")?, set(&[b"classes"]));
    assert_eq!(seeds("extension_manifest")?, set(&[b"id = 1"]));
    let unknown = bash(root, seed).env("TARGET", "unknown").status()?;
    assert!(!unknown.success());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn a_failed_minimization_fails_its_step() -> Result<()> {
    let steps = steps()?;
    let (_, cmin) = named(&steps, "Minimize the corpus")?;
    assert_eq!(cmin["shell"], "bash");
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("fuzz/target"))?;
    let run = |mise: &str| -> Result<bool> {
        write_executable(&root.join("mise"), mise)?;
        Ok(bash(root, script(cmin)?)
            .env("PATH", prepend_path(root)?)
            .env("TARGET", "java_parser")
            .env("FUZZ_TOOLCHAIN", "nightly")
            .status()?
            .success())
    };
    assert!(run("#!/bin/sh\necho MERGE\n")?);
    // What `cargo fuzz cmin` prints before it exits with 0.
    assert!(!run(
        "#!/bin/sh\necho 'Failed to minimize corpus: exit status: 77'\n"
    )?);
    assert!(!run("#!/bin/sh\nexit 1\n")?);
    Ok(())
}
