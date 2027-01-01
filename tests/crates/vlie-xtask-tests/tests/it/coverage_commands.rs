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

/// A fake compiler and runner that records the real build, archive, replay
/// and export commands. The archived gold programs are separate executables.
const CARGO: &str = r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$FAKE/log"
sub=${2:-}
output= format= archive= previous=
for argument in "$@"; do
  case $previous in
    --output-path) output=$argument ;;
    --archive-file) archive=$argument ;;
  esac
  case $argument in
    --json) format=json ;;
    --lcov) format=lcov ;;
  esac
  previous=$argument
done
case "$1:$sub" in
  test:--locked)
    [ ! -f "$FAKE/build.broken" ] || exit 1
    cat "$FAKE/artifacts.json" ;;
  nextest:list) cat "$FAKE/listing.json" ;;
  nextest:archive) printf 'archived tests\n' > "$archive" ;;
  llvm-cov:show-env) : ;;
  llvm-cov:clean) rm -f "$FAKE/last" ;;
  llvm-cov:nextest)
    [ -f "$archive" ] && [ "$VLIE_TEST_EXACT_ARCHIVE" = 1 ] || exit 1
    [ ! -f "$FAKE/new.broken" ] || exit 1
    echo new > "$FAKE/last"
    mkdir -p target/nextest/coverage
    cp "$FAKE/new.junit" target/nextest/coverage/junit.xml ;;
  llvm-cov:report)
    [ ! -f "$FAKE/export.broken" ] || exit 1
    cp "$FAKE/$(cat "$FAKE/last").$format" "$output" ;;
  *) exit 2 ;;
esac
"#;

const GOLD_RUNNER: &str = r#"#!/bin/sh
set -eu
printf 'gold %s %s\n' "${0##*/}" "$*" >> "$FAKE/log"
if [ -n "${VLIE_GOLD_ONLY:-}" ]; then cat "$VLIE_GOLD_ONLY" >> "$FAKE/log"; fi
echo gold > "$FAKE/last"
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
        (
            "crates/new/Cargo.toml",
            "[package]\nname = \"new\"\n[dependencies]\nvlie = \"1\"\n",
        ),
        ("crates/new/src/lib.rs", library),
        ("crates/new/src/tests.rs", "#[test]\nfn t() {}\n"),
        (
            "crates/new/tests/it/main.rs",
            "#[test]\nfn one() {}\n#[test]\nfn two() {}\n",
        ),
        (
            ".config/test-jobs.toml",
            "[[group]]\nname = 'Product contracts'\npackages = ['new', 'vlie-testsuite']\n[[gold]]\nname = 'Lexical'\ndiagnostics = [1]\n",
        ),
        (
            "crates/vlie-testsuite/Cargo.toml",
            &format!(
                "[package]\nname = \"vlie-testsuite\"\n{tools}\n[dependencies]\nnew = \"1\"\n"
            ),
        ),
        (
            "crates/vlie-testsuite/src/lib.rs",
            "fn harness() {}\n#[test]\nfn helper_contract() {}\n",
        ),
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
    let junit = r#"<testsuites name="n" tests="4" time="0.6">
      <testsuite name="new"><testcase name="t" time="0.1"/></testsuite>
      <testsuite name="new::it"><testcase name="one" time="0.2"/><testcase name="two" time="0.2"/></testsuite>
      <testsuite name="vlie-testsuite"><testcase name="helper_contract" time="0.1"/></testsuite>
    </testsuites>"#;
    write(fake, "new.junit", junit)?;
    let matched = json!({"filter-match": {"status": "matches"}});
    let listing = json!({"rust-suites": {
        "new": {"package-name": "new", "testcases": {"t": matched.clone()}},
        "new::it": {"package-name": "new", "testcases": {"one": matched.clone(), "two": matched.clone()}},
        "vlie-testsuite": {"package-name": "vlie-testsuite", "testcases": {"helper_contract": matched}},
    }});
    write(fake, "listing.json", &listing.to_string())?;
    let mut artifacts = String::new();
    for name in ["diagnostics", "layers"] {
        let executable = fake.join(name);
        write_executable(&executable, GOLD_RUNNER)?;
        writeln!(
            artifacts,
            "{}",
            json!({
                "reason": "compiler-artifact", "package_id": "path+vlie-testsuite", "fresh": false,
                "target": {"name": name, "kind": ["test"]}, "profile": {"test": true}, "executable": executable,
            })
        )?;
    }
    write(fake, "artifacts.json", &artifacts)?;
    // The tests of `new` reach code of the root crate, which it depends on.
    let new = [
        ("crates/new/src/lib.rs", 1),
        ("crates/new/src/tests.rs", 1),
        ("src/lib.rs", 1),
        ("crates/vlie-testsuite/src/lib.rs", 1),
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

    let archives = path("archives");
    let listing = path("listing.json");
    succeeded(&coverage(
        &root,
        fake,
        &[
            "plan", "--mode", "full", "--tests", &listing, "--out", &plan,
        ],
    )?)?;
    let planned: Value = serde_json::from_slice(&fs::read(&plan)?)?;
    succeeded(&coverage(
        &root,
        fake,
        &[
            "build", "--mode", "full", "--plan", &plan, "--out", &archives,
        ],
    )?)?;
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&plan)?)?, planned);
    let jobs = planned["jobs"].as_array().context("jobs")?;
    let names: Vec<_> = jobs.iter().filter_map(|job| job["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "Product contracts",
            "java: Lexical",
            "kotlin: layers gold fixtures",
            "java: pipeline gold fixtures"
        ]
    );
    for job in jobs {
        let name = job["name"].as_str().context("job name")?;
        let archive = job["archive"].as_str().context("job archive")?;
        let extracted = tempfile::tempdir()?;
        assert!(
            Command::new("tar")
                .args(["--zstd", "-xf"])
                .arg(fake.join("archives").join(format!("{archive}.tar.zst")))
                .arg("-C")
                .arg(extracted.path())
                .status()?
                .success()
        );
        let verdict = path("verdict");
        let args = [
            "measure",
            "--plan",
            &plan,
            "--job",
            name,
            "--archive",
            extracted.path().to_str().context("archive path")?,
            "--out",
            &parts,
            "--verdict",
            &verdict,
        ];
        succeeded(&coverage(&root, fake, &args)?)?;
        assert_eq!(fs::read_to_string(&verdict)?, "passed\n");
    }
    let combine = ["combine", "--plan", &plan, "--parts", &parts, "--out", &out];
    succeeded(&coverage(&root, fake, &combine)?)?;

    let report: Value = serde_json::from_slice(&fs::read(fake.join("out/report.json"))?)?;
    let lines = |pointer: &str| report.pointer(pointer).cloned().context(pointer.to_owned());
    // Each crate has what its own tests reach, and the test file isn't counted.
    let covered = |covered: u64| json!({"covered": covered, "total": 1});
    assert_eq!(lines("/unit/crates/new/total/lines")?, covered(1));
    assert_eq!(lines("/unit/crates/vlie/total/lines")?, covered(1));
    assert_eq!(lines("/unit/crates/new/tests")?, json!(3));
    assert_eq!(lines("/unit/test_crates/vlie-testsuite/tests")?, json!(1));
    assert_eq!(
        lines("/unit/test_crates/vlie-testsuite/total/lines")?,
        covered(1)
    );
    assert_eq!(lines("/integration_tests")?, json!({"new": 2}));
    assert_eq!(lines("/gold/crates/new/total/lines")?, covered(1));
    assert_eq!(lines("/gold/crates/vlie/total/lines")?, covered(0));
    assert_eq!(
        lines("/gold/languages/kotlin/total/lines/covered")?,
        json!(1)
    );
    assert!(report.pointer("/gold/crates/vlie-testsuite").is_none());
    let log = fs::read_to_string(fake.join("log"))?;
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("test --locked --workspace --no-run"))
            .count(),
        1
    );
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("llvm-cov nextest "))
            .count(),
        1
    );
    assert!(
        log.contains("--archive-file") && log.contains("package(=new)"),
        "{log}"
    );
    assert!(log.contains("gold layers --skip /java/"), "{log}");
    assert!(log.contains("tests/diagnostics/java/01-a/A.java"), "{log}");
    assert!(log.contains("tests/pipeline/java/01-a/A.java"), "{log}");
    assert!(
        log.lines()
            .filter(|line| line.starts_with("llvm-cov report "))
            .all(|line| line.contains("--no-default-ignore-filename-regex")),
        "{log}"
    );

    let extracted = tempfile::tempdir()?;
    assert!(
        Command::new("tar")
            .args(["--zstd", "-xf"])
            .arg(fake.join("archives/coverage-unit-0.tar.zst"))
            .arg("-C")
            .arg(extracted.path())
            .status()?
            .success()
    );
    let verdict = path("unit-verdict");
    let measure = [
        "measure",
        "--plan",
        &plan,
        "--job",
        "Product contracts",
        "--archive",
        extracted.path().to_str().context("archive path")?,
        "--out",
        &parts,
        "--verdict",
        &verdict,
    ];
    // Export failure cannot turn the passed test verdict into a failed one.
    write(fake, "export.broken", "")?;
    assert!(!coverage(&root, fake, &measure)?.status.success());
    assert_eq!(fs::read_to_string(&verdict)?, "passed\n");
    fs::remove_file(&verdict)?;
    fs::remove_file(fake.join("export.broken"))?;
    // Identical counts are insufficient when a different test ran.
    let junit =
        fs::read_to_string(fake.join("new.junit"))?.replace("name=\"two\"", "name=\"other\"");
    write(fake, "new.junit", &junit)?;
    let mismatch = coverage(&root, fake, &measure)?;
    assert!(!mismatch.status.success());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("executed test IDs differ"));
    assert!(!Path::new(&verdict).exists());

    // A plan of another commit measures and merges nothing.
    git(&root, &["commit", "--quiet", "--allow-empty", "-m", "two"])?;
    let args = [
        "measure",
        "--plan",
        &plan,
        "--job",
        "Product contracts",
        "--archive",
        &archives,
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
    let path = |name: &str| fake.join(name).display().to_string();
    let (plan, archives) = (path("plan.json"), path("archives"));
    let build = [
        "build", "--mode", "full", "--plan", &plan, "--out", &archives,
    ];
    succeeded(&coverage(&root, fake, &build)?)?;
    let log = fs::read_to_string(fake.join("log"))?;
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("test --locked --workspace --no-run"))
            .count(),
        1
    );
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("nextest list "))
            .count(),
        1
    );
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("nextest archive "))
            .count(),
        1
    );
    assert!(
        !log.contains("llvm-cov nextest")
            && !log.contains("llvm-cov report")
            && !log.contains("gold "),
        "{log}"
    );
    assert!(fake.join("archives/coverage-unit-0.tar.zst").is_file());
    assert!(fake.join("archives/coverage-gold-build.tar.zst").is_file());

    // Warming the cache of a reused report builds once, but emits neither
    // test archives nor a new plan.
    fs::remove_file(fake.join("log"))?;
    let previous = fs::read(&plan)?;
    let warm = path("warm");
    succeeded(&coverage(
        &root,
        fake,
        &["build", "--warm-only", "--plan", &plan, "--out", &warm],
    )?)?;
    let log = fs::read_to_string(fake.join("log"))?;
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("test --locked --workspace --no-run"))
            .count(),
        1
    );
    assert!(
        !log.contains("nextest") && !log.contains("llvm-cov report"),
        "{log}"
    );
    assert_eq!(fs::read(&plan)?, previous);
    assert!(fs::read_dir(&warm)?.next().is_none());

    // A compiler failure cannot create a test archive or plan.
    fs::remove_file(fake.join("log"))?;
    fs::remove_file(&plan)?;
    fs::remove_dir_all(&archives)?;
    write(fake, "build.broken", "")?;
    let output = coverage(&root, fake, &build)?;
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("building the instrumented workspace"),
        "{error}"
    );
    assert!(!Path::new(&plan).exists());
    assert!(fs::read_dir(&archives)?.next().is_none());
    assert!(!fs::read_to_string(fake.join("log"))?.contains("nextest archive"));
    Ok(())
}
