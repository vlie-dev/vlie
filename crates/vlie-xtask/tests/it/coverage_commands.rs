// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `ci coverage plan`, `measure` and `combine` on a small workspace, with a
//! `cargo` that stands in for `cargo llvm-cov` and hands out exports.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use vlie_test_support::write_executable;

use crate::support::prepend_path;

/// Answers the invocations of `measure` from the files in `$FAKE`.
const CARGO: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE/log"
sub=$2
package= output= format= list= previous=
for argument in "$@"; do
  case $previous in
    --package) package=$argument ;;
    --output-path) output=$argument ;;
  esac
  case $argument in
    --json) format=json ;;
    --lcov) format=lcov ;;
    --list) list=yes ;;
  esac
  previous=$argument
done
case $sub in
  clean) rm -f "$FAKE/last" ;;
  nextest)
    [ ! -f "$FAKE/$package.broken" ] || exit 1
    echo "$package" > "$FAKE/last"
    if [ -f "$FAKE/$package.junit" ]; then
      mkdir -p target/nextest/coverage
      cp "$FAKE/$package.junit" target/nextest/coverage/junit.xml
    fi ;;
  test)
    if [ -n "$list" ]; then
      printf 'one: test\ntwo: test\n\n2 tests, 0 benchmarks\n'
    else
      echo gold > "$FAKE/last"
    fi ;;
  report) cp "$FAKE/$(cat "$FAKE/last").$format" "$output" ;;
  *) exit 2 ;;
esac
"#;

fn write(root: &Path, path: &str, text: &str) -> Result<()> {
    let path = root.join(path);
    fs::create_dir_all(path.parent().context("a folder")?)?;
    fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
}

/// The two exports of a run in which the first line of each file of `files`
/// is a function, which ran or not.
fn export(root: &Path, fake: &Path, name: &str, files: &[(&str, u8)]) -> Result<()> {
    let mut lcov = String::new();
    let mut functions = Vec::new();
    for (path, count) in files {
        let path = root.join(path).display().to_string();
        writeln!(lcov, "SF:{path}\nDA:1,{count}\nend_of_record")?;
        functions.push(json!({
            "count": count, "filenames": [path],
            "regions": [[1, 1, 1, 12, count, 0, 0, 0]],
        }));
    }
    let json = json!({"data": [{"functions": functions}]});
    write(fake, &format!("{name}.json"), &json.to_string())?;
    write(fake, &format!("{name}.lcov"), &lcov)
}

fn git(root: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .status()?;
    ensure!(status.success(), "git {args:?}");
    Ok(())
}

fn workspace(root: &Path) -> Result<()> {
    let library = "fn product() {}\n#[cfg(test)]\nmod tests;\n";
    let tools = "[package.metadata.vlie]\ntest-crate = true\n";
    for (path, text) in [
        (".gitignore", "target/\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"vlie\"\n[workspace]\nmembers = [\"crates/new\", \
             \"crates/vlie-testsuite\"]\n",
        ),
        ("src/lib.rs", "fn root() {}\n"),
        (
            ".config/coverage.toml",
            "[[exclude]]\npath = '(^|/)tests/'\nreason = \"tests\"\n",
        ),
        (
            ".config/nextest.toml",
            "[profile.coverage.junit]\npath = \"junit.xml\"\n",
        ),
        ("crates/new/Cargo.toml", "[package]\nname = \"new\"\n"),
        ("crates/new/src/lib.rs", library),
        ("crates/new/src/tests.rs", "#[test]\nfn t() {}\n"),
        ("crates/new/tests/it/main.rs", ""),
        (
            "crates/vlie-testsuite/Cargo.toml",
            &format!("[package]\nname = \"vlie-testsuite\"\n{tools}"),
        ),
        ("crates/vlie-testsuite/src/lib.rs", "fn harness() {}\n"),
        ("tests/diagnostics/java/01-a/A.java", ""),
        ("tests/layers/cst/kotlin/A.kt", ""),
        ("tests/pipeline/java/01-a/A.java", ""),
    ] {
        write(root, path, text)?;
    }
    git(root, &["init", "--quiet"])?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "one"])
}

fn fake_cargo(root: &Path, fake: &Path) -> Result<()> {
    fs::create_dir(fake.join("bin"))?;
    write_executable(fake.join("bin/cargo"), CARGO)?;
    let junit = "<testsuites name=\"n\" tests=\"1\" time=\"0.5\">";
    write(fake, "new.junit", junit)?;
    // The tests of `new` reach code of the root crate, which it depends on.
    let new = [
        ("crates/new/src/lib.rs", 1),
        ("crates/new/src/tests.rs", 1),
        ("src/lib.rs", 1),
    ];
    export(root, fake, "new", &new)?;
    export(root, fake, "vlie", &[("src/lib.rs", 0)])?;
    let testsuite = [("crates/vlie-testsuite/src/lib.rs", 1)];
    export(root, fake, "vlie-testsuite", &testsuite)?;
    // No gold binary links the root crate.
    let gold = [("crates/new/src/lib.rs", 1), testsuite[0]];
    export(root, fake, "gold", &gold)
}

fn coverage(root: &Path, fake: &Path, args: &[&str]) -> Result<Output> {
    Ok(Command::new(crate::xtask())
        .args(["ci", "coverage"])
        .args(args)
        .current_dir(root)
        .env("PATH", prepend_path(&fake.join("bin"))?)
        .env("FAKE", fake)
        .env_remove("GITHUB_OUTPUT")
        .env_remove("GITHUB_STEP_SUMMARY")
        .output()?)
}

fn succeeded(output: &Output) -> Result<()> {
    ensure!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
fn the_commands_measure_and_merge_a_workspace() -> Result<()> {
    let checkout = tempfile::tempdir()?;
    let root = checkout.path().canonicalize()?;
    let scratch = tempfile::tempdir()?;
    let fake = scratch.path();
    workspace(&root)?;
    fake_cargo(&root, fake)?;
    let path = |name: &str| fake.join(name).display().to_string();
    let (plan, parts, out) = (path("plan.json"), path("parts"), path("out"));

    succeeded(&coverage(
        &root,
        fake,
        &["plan", "--mode", "full", "--out", &plan],
    )?)?;
    let planned: Value = serde_json::from_slice(&fs::read(&plan)?)?;
    let jobs: Vec<_> = planned["jobs"]
        .as_array()
        .context("jobs")?
        .iter()
        .filter_map(|job| job["name"].as_str())
        .collect();
    assert_eq!(
        jobs,
        [
            "unit-1-of-1",
            "gold-diagnostics-java-1-of-1",
            "gold-layers-kotlin-1-of-1",
            "gold-pipeline-java-1-of-1"
        ]
    );
    for job in &jobs {
        let args = ["measure", "--plan", &plan, "--job", job, "--out", &parts];
        succeeded(&coverage(&root, fake, &args)?)?;
    }
    let combine = ["combine", "--plan", &plan, "--parts", &parts, "--out", &out];
    succeeded(&coverage(&root, fake, &combine)?)?;

    let report: Value = serde_json::from_slice(&fs::read(fake.join("out/report.json"))?)?;
    let lines = |pointer: &str| report.pointer(pointer).cloned().context(pointer.to_owned());
    // Each crate has what its own tests reach, and the test file isn't counted.
    let covered = |covered: u64| json!({"covered": covered, "total": 1});
    assert_eq!(lines("/unit/crates/new/total/lines")?, covered(1));
    assert_eq!(lines("/unit/crates/vlie/total/lines")?, covered(0));
    assert_eq!(lines("/unit/crates/new/tests")?, json!(1));
    assert_eq!(lines("/unit/test_crates/vlie-testsuite/tests")?, json!(0));
    assert_eq!(lines("/integration_tests")?, json!({"new": 2}));
    assert_eq!(lines("/gold/crates/new/total/lines")?, covered(1));
    assert_eq!(lines("/gold/crates/vlie/total/lines")?, covered(0));
    assert_eq!(
        lines("/gold/languages/kotlin/total/lines/covered")?,
        json!(1)
    );
    assert!(report.pointer("/gold/crates/vlie-testsuite").is_none());
    let log = fs::read_to_string(fake.join("log"))?;
    assert!(
        log.contains("--package new --filterset kind(lib) | kind(bin)"),
        "{log}"
    );
    assert!(log.contains("--package new --test it -- --list"), "{log}");
    assert!(log.contains("--test layers -- --skip /java/"), "{log}");

    // A plan of another commit measures and merges nothing.
    git(&root, &["commit", "--quiet", "--allow-empty", "-m", "two"])?;
    let args = [
        "measure",
        "--plan",
        &plan,
        "--job",
        "unit-1-of-1",
        "--out",
        &parts,
    ];
    assert!(!coverage(&root, fake, &args)?.status.success());
    assert!(!coverage(&root, fake, &combine)?.status.success());
    Ok(())
}

/// The build that fills the cache builds every crate, as `measure` does, runs
/// no test and reports nothing.
#[test]
fn the_build_that_fills_the_cache_builds_every_crate_and_runs_no_test() -> Result<()> {
    let checkout = tempfile::tempdir()?;
    let root = checkout.path().canonicalize()?;
    let scratch = tempfile::tempdir()?;
    let fake = scratch.path();
    workspace(&root)?;
    fake_cargo(&root, fake)?;
    let built = |krate: &str| {
        format!(
            "llvm-cov nextest --locked --no-report --profile coverage --no-tests=pass \
             --package {krate} --filterset none()\n"
        )
    };

    succeeded(&coverage(&root, fake, &["build"])?)?;
    let all: String = ["new", "vlie", "vlie-testsuite"].map(built).concat();
    assert_eq!(fs::read_to_string(fake.join("log"))?, all);

    // A crate that doesn't build fails the command, and so nothing is saved.
    fs::remove_file(fake.join("log"))?;
    write(fake, "vlie.broken", "")?;
    let output = coverage(&root, fake, &["build"])?;
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("building the unit tests of vlie"), "{error}");
    let until_it = ["new", "vlie"].map(built).concat();
    assert_eq!(fs::read_to_string(fake.join("log"))?, until_it);
    Ok(())
}
