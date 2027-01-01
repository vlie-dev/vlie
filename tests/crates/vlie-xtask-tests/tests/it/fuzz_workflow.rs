// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the fuzzing workflow against the fuzz workspace and the workflows
//! around it.

use std::collections::BTreeSet;
use std::fs;
#[cfg(unix)]
use std::io::Write as _;
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

use anyhow::{Context as _, Result, ensure};
use regex::Regex;
use serde_json::Value;

#[cfg(unix)]
use crate::support::prepend_path;
use crate::support::{repo_root, workflow_jobs};
#[cfg(unix)]
use vlie_test_support::write_executable;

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

/// The one step that uploads the run artifact `artifact`.
fn uploading<'a>(steps: &'a [Value], artifact: &str) -> Result<(usize, &'a Value)> {
    step(steps, |step| {
        step["with"]["name"] == artifact
            && step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/upload-artifact@"))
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
    for entry in fs::read_dir(repo_root()?.join(".github/workflows"))? {
        let name = entry?.file_name();
        let name = name.to_str().context("a UTF-8 name")?;
        if !["fuzz.yml", "nightly.yml"].contains(&name) {
            let workflow = read(&format!(".github/workflows/{name}"))?;
            for part in ["workflows/fuzz.yml", "cargo fuzz", "ci:fuzz-"] {
                assert!(!workflow.contains(part), "{name} has {part}");
            }
        }
    }
    Ok(())
}

/// A finding reproduces only with the compiler that found it, so one place names
/// it, and a job installs it from there before it uses the name.
#[test]
fn the_fuzz_job_takes_its_toolchain_from_the_tasks() -> Result<()> {
    let pin = Regex::new(r"nightly-\d{4}-\d{2}-\d{2}")?;
    let text = read("mise.toml")?;
    assert_eq!(pin.find_iter(&text).count(), 1);
    let tasks: toml::Table = toml::from_str(&text)?;
    assert!(pin.is_match(&tasks["vars"]["fuzz_toolchain"].to_string()));
    let install = tasks["tasks"]["ci:fuzz-toolchain"]["run"].to_string();
    assert!(
        install.contains("FUZZ_TOOLCHAIN={{vars.fuzz_toolchain}}"),
        "{install}"
    );
    assert!(!pin.is_match(&read(".github/workflows/fuzz.yml")?));
    let steps = steps()?;
    let runs = |part: &str| {
        let mut steps = steps.iter();
        steps.position(|step| step["run"].as_str().is_some_and(|run| run.contains(part)))
    };
    assert!(runs("ci:fuzz-toolchain") < runs("$FUZZ_TOOLCHAIN"));
    Ok(())
}

/// The targets never ship, so nobody receives them under a license.
#[test]
fn the_crates_of_the_fuzz_targets_are_checked_without_their_licenses() -> Result<()> {
    let tasks: toml::Table = toml::from_str(&read("mise.toml")?)?;
    let commands = tasks["tasks"]["deny-parts"]["run"]
        .as_array()
        .context("commands")?;
    let check = |manifest: &str| {
        let mut commands = commands.iter().filter_map(toml::Value::as_str);
        let command =
            commands.find(|command| command.contains("cargo deny") && command.contains(manifest));
        command.with_context(|| format!("no check of {manifest}"))
    };
    let fuzz = check("fuzz/Cargo.toml")?;
    assert!(fuzz.ends_with(" check advisories bans sources"), "{fuzz}");
    let zed = check("editors/zed/Cargo.toml")?;
    assert!(
        zed.ends_with(" check advisories bans licenses sources"),
        "{zed}"
    );
    Ok(())
}

/// The night after continues from the corpus of this one.
#[test]
fn each_target_fuzzes_for_an_hour_and_keeps_its_corpus() -> Result<()> {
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

    // A key never changes its content, so each run saves one of its own and
    // restores the newest of the target.
    let key = restore["with"]["key"].as_str().context("the key")?;
    let prefix = restore["with"]["restore-keys"]
        .as_str()
        .context("the prefix of older keys")?;
    assert_eq!(prefix, "fuzz-corpus-v1-${{ matrix.target }}-");
    assert_eq!(
        key.strip_prefix(prefix),
        Some("${{ github.run_id }}-${{ github.run_attempt }}")
    );
    assert_eq!(
        save["with"]["key"],
        "${{ steps.corpus.outputs.cache-primary-key }}"
    );
    for step in [restore, save] {
        assert_eq!(step["with"]["path"], "fuzz/corpus/${{ matrix.target }}");
    }

    // A finding fails the fuzz step, and the corpus is still kept.
    assert_eq!(
        cmin["if"],
        "${{ !cancelled() && steps.fuzz.outcome != 'skipped' }}"
    );
    assert_eq!(cmin["id"], "minimize");
    assert_eq!(
        save["if"],
        "${{ !cancelled() && steps.minimize.outcome == 'success' && github.ref == 'refs/heads/main' }}"
    );
    Ok(())
}

#[test]
fn only_full_pipeline_raises_the_resident_limit() -> Result<()> {
    let workflow: Value = oneyaml::from_str(&read(".github/workflows/fuzz.yml")?)?;
    let job = &workflow["jobs"]["fuzz"];
    assert_eq!(
        job["env"]["RSS_LIMIT_MB"],
        "${{ matrix.rss_limit_mb || 2048 }}"
    );
    let overrides: Vec<(&Value, &Value)> = job["strategy"]["matrix"]["include"]
        .as_array()
        .context("`include:`")?
        .iter()
        .filter_map(|entry| Some((&entry["target"], entry.get("rss_limit_mb")?)))
        .collect();
    assert_eq!(
        overrides,
        [(&Value::from("full_pipeline"), &Value::from(4096))]
    );
    Ok(())
}

#[test]
fn a_finding_fails_the_job_and_uploads_its_input() -> Result<()> {
    let steps = steps()?;
    let (fuzz_at, _) = named(&steps, "Fuzz for an hour")?;
    let (upload_at, upload) = uploading(&steps, "fuzz-crash-${{ matrix.target }}")?;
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

/// Runs `xtask ci fuzz` in the checkout `root`, whose `mise` is a stub.
#[cfg(unix)]
fn fuzz(root: &Path, command: &str, target: &str) -> Result<Command> {
    let mut fuzz = Command::new(crate::xtask());
    fuzz.args(["ci", "fuzz", command])
        .current_dir(root)
        .env("PATH", prepend_path(root)?)
        .env("TARGET", target)
        .env("FEATURES", "")
        .env("FUZZ_TOOLCHAIN", "nightly")
        .env("RSS_LIMIT_MB", "4096");
    Ok(fuzz)
}

#[cfg(unix)]
fn checkout() -> Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("Cargo.toml"), "[workspace]\n")?;
    Ok(dir)
}

#[cfg(unix)]
#[test]
fn the_seed_step_gives_every_target_its_inputs() -> Result<()> {
    let steps = steps()?;
    let seed = script(named(&steps, "Collect seed inputs")?.1)?;
    assert_eq!(seed, "mise run ci:fuzz-seeds");
    let dir = checkout()?;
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
    write("tests/diagnostics/kotlin/a/build.gradle.kts", b"val c = 1")?;
    write("fuzz/seeds/extension_manifest/m.toml", b"id = 1")?;
    write("fuzz/seeds/project_files/vlie.toml", b"[java]")?;
    write("fuzz/seeds/project_files/a.editorconfig", b"[*]")?;
    write("fuzz/seeds/project_files/project.json", b"{}")?;
    write("extensions/a/a.star", b"A = 1")?;
    let jars = root.join("tests/crates/vlie-binary-library-tests/tests/fixtures");
    fs::create_dir_all(&jars)?;
    let archives: [(&str, &[&str]); 3] = [
        ("classes.jar", &["p/A.class"]),
        ("resources.jar", &["a.txt"]),
        (
            "library.klib",
            &[
                "META-INF/a.kotlin_module",
                "kotlin/kotlin.kotlin_builtins",
                "default/linkdata/package_p/0_p.knm",
                "META-INF/kotlin-project-structure-metadata.json",
            ],
        ),
    ];
    for (archive, entries) in archives {
        let mut zip = zip::ZipWriter::new(fs::File::create(jars.join(archive))?);
        for entry in entries {
            zip.start_file(*entry, zip::write::SimpleFileOptions::default())?;
            zip.write_all(entry.as_bytes())?;
        }
        zip.finish()?;
    }

    for target in targets()? {
        let status = fuzz(root, "seeds", &target)?.status()?;
        assert!(status.success(), "{target}: {status}");
    }
    let seeds = |target: &str| -> Result<BTreeSet<Vec<u8>>> {
        fs::read_dir(root.join("fuzz/target/seeds").join(target))?
            .map(|entry| Ok(fs::read(entry?.path())?))
            .collect()
    };
    let set = |inputs: &[&[u8]]| -> BTreeSet<Vec<u8>> {
        inputs.iter().map(|input| input.to_vec()).collect()
    };
    assert_eq!(seeds("java_parser")?, set(&[b"class A {}", b"class B {}"]));
    assert_eq!(seeds("kotlin_parser")?, set(&[b"class C", b"val c = 1"]));
    assert_eq!(
        seeds("full_pipeline")?,
        set(&[
            b"\0class A {}",
            b"\0class B {}",
            b"\x01class C",
            b"\x02val c = 1"
        ])
    );
    assert_eq!(seeds("class_reader")?, set(&[b"p/A.class"]));
    assert_eq!(
        seeds("kotlin_library")?,
        set(&[
            b"\0META-INF/a.kotlin_module",
            b"\x01kotlin/kotlin.kotlin_builtins",
            b"\x02default/linkdata/package_p/0_p.knm",
            b"\x03META-INF/kotlin-project-structure-metadata.json",
        ])
    );
    let archives: BTreeSet<Vec<u8>> = fs::read_dir(&jars)?
        .map(|entry| Ok(fs::read(entry?.path())?))
        .collect::<Result<_>>()?;
    assert_eq!(archives.len(), 3);
    assert_eq!(seeds("archive_reader")?, archives);
    assert_eq!(seeds("starlark_source")?, set(&[b"A = 1"]));
    assert_eq!(
        seeds("project_files")?,
        set(&[b"\0[java]", b"\x01[*]", b"\x02{}"])
    );
    assert_eq!(seeds("extension_manifest")?, set(&[b"id = 1"]));
    assert!(!fuzz(root, "seeds", "unknown")?.status()?.success());
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_failed_minimization_fails_its_step() -> Result<()> {
    let steps = steps()?;
    let (_, cmin) = named(&steps, "Minimize the corpus")?;
    assert_eq!(script(cmin)?, "mise run ci:fuzz-cmin");
    let dir = checkout()?;
    let run = |mise: &str| -> Result<bool> {
        write_executable(dir.path().join("mise"), mise)?;
        Ok(fuzz(dir.path(), "cmin", "java_parser")?.status()?.success())
    };
    assert!(run("#!/bin/sh\necho MERGE\n")?);
    // What `cargo fuzz cmin` prints before it exits with 0.
    assert!(!run(
        "#!/bin/sh\necho 'Failed to minimize corpus: exit status: 77' >&2\n"
    )?);
    assert!(!run("#!/bin/sh\nexit 1\n")?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn fuzzing_and_minimizing_pass_the_memory_limits_to_libfuzzer() -> Result<()> {
    let steps = steps()?;
    let dir = checkout()?;
    let root = dir.path();
    // Records one argument a line.
    write_executable(
        root.join("mise"),
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > arguments\n",
    )?;
    let mut hour = fuzz(root, "seeds", "full_pipeline")?;
    let environment: Vec<_> = hour
        .get_envs()
        .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())))
        .collect();
    // As Actions runs a step without a `shell:`.
    hour = Command::new("bash");
    hour.args(["-e", "-c", script(named(&steps, "Fuzz for an hour")?.1)?])
        .current_dir(root)
        .envs(environment);
    let cmin = fuzz(root, "cmin", "full_pipeline")?;
    for (name, mut command, times) in [
        ("fuzz", hour, &["-max_total_time=3600", "-timeout=60"][..]),
        ("cmin", cmin, &["-timeout=60"]),
    ] {
        let status = command.status()?;
        assert!(status.success(), "{name}: {status}");
        let arguments = fs::read_to_string(root.join("arguments"))?;
        let arguments: Vec<&str> = arguments.lines().collect();
        // The first `--` is the one of `mise exec`, the second the one of
        // `cargo fuzz`, which libFuzzer's options follow.
        let options = arguments
            .split(|argument| *argument == "--")
            .nth(2)
            .context("libFuzzer options")?;
        let limits = ["-rss_limit_mb=4096", "-malloc_limit_mb=2048"];
        assert_eq!(options, [times, &limits].concat(), "{name}");
    }
    Ok(())
}
