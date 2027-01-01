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
use vlie_test_support::{isolate_cargo_environment, write_executable};

use crate::support::prepend_path;

/// A fake compiler and runner that records each job's build, run and export
/// commands. The gold runners are separate executables.
const CARGO: &str = r#"#!/bin/sh
set -eu
printf '%s\n' "$*" >> "$FAKE/log"
sub=${2:-}
output= format= runner= previous=
for argument in "$@"; do
  case $previous in
    --output-path) output=$argument ;;
    --test) runner=$argument ;;
  esac
  case $argument in
    --json) format=json ;;
    --lcov) format=lcov ;;
  esac
  previous=$argument
done
case "$1:$sub" in
  test:--locked)
    [ -d target/llvm-cov-target ] || exit 1
    [ "$RUSTFLAGS" = "-C instrument-coverage --remap-path-prefix=/workspace=." ] || exit 1
    [ ! -f "$FAKE/build.broken" ] || exit 1
    grep "\"name\":\"$runner\"" "$FAKE/artifacts.json" ;;
  build:--locked)
    [ "$RUSTFLAGS" = "-C instrument-coverage --remap-path-prefix=/workspace=." ] || exit 1
    cat "$FAKE/program.json" ;;
  nextest:list)
    [ -d target/llvm-cov-target ] && [ -d target/nextest/coverage ] || exit 1
    [ "$RUSTFLAGS" = "-C instrument-coverage --remap-path-prefix=/workspace=." ] || exit 1
    [ ! -f "$FAKE/build.broken" ] || exit 1
    cat "$FAKE/listing.json" ;;
  llvm-cov:show-env)
    [ -z "${LLVM_PROFILE_FILE-}" ]
    [ -z "${CARGO_LLVM_COV_TARGET_DIR-}" ]
    [ -z "${CARGO_LLVM_COV_SHOW_ENV-}" ]
    [ -z "${CARGO_BUILD_BUILD_DIR-}" ]
    [ "$CARGO_TARGET_DIR" = "$PWD/target/custom" ]
    printf "export RUSTFLAGS='-C instrument-coverage --remap-path-prefix=/workspace=.'\n"
    printf "export LLVM_PROFILE_FILE='%s/target/custom/run.profraw'\n" "$PWD" ;;
  llvm-cov:clean)
    [ "$LLVM_PROFILE_FILE" = "$PWD/target/custom/run.profraw" ]
    rm -f "$FAKE/last" "$LLVM_PROFILE_FILE" ;;
  nextest:run)
    [ "$VLIE_TEST_EXACT_BUILD" = 1 ] || exit 1
    [ "$RUSTFLAGS" = "-C instrument-coverage --remap-path-prefix=/workspace=." ] || exit 1
    [ "$CARGO_BIN_EXE_vlie" = "$FAKE/vlie" ] || exit 1
    [ ! -f "$FAKE/new.broken" ] || exit 1
    [ "$LLVM_PROFILE_FILE" = "$PWD/target/custom/run.profraw" ]
    echo new > "$FAKE/last"
    touch "$LLVM_PROFILE_FILE"
    cp "$FAKE/new.junit" target/nextest/coverage/junit.xml ;;
  llvm-cov:report)
    [ "$LLVM_PROFILE_FILE" = "$PWD/target/custom/run.profraw" ]
    [ -f "$LLVM_PROFILE_FILE" ]
    [ ! -f "$FAKE/export.broken" ] || exit 1
    case " $* " in *" --failure-mode all "*) ;; *) exit 1 ;; esac
    printf 'warning: %s/target/custom/damaged.profraw: invalid instrumentation profile data (file header is corrupt)\n' "$PWD" >&2
    cp "$FAKE/$(cat "$FAKE/last").$format" "$output" ;;
  *) exit 2 ;;
esac
"#;

const GOLD_RUNNER: &str = r#"#!/bin/sh
set -eu
printf 'gold %s %s\n' "${0##*/}" "$*" >> "$FAKE/log"
if [ -n "${VLIE_GOLD_ONLY:-}" ]; then cat "$VLIE_GOLD_ONLY" >> "$FAKE/log"; fi
echo gold > "$FAKE/last"
[ "$LLVM_PROFILE_FILE" = "$PWD/target/custom/run.profraw" ]
touch "$LLVM_PROFILE_FILE"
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
             \"crates/vlie-testsuite\"]\n[[bin]]\nname = \"vlie\"\npath = \"fixture/vlie.rs\"\n",
        ),
        ("src/lib.rs", "fn root() {}\n"),
        ("fixture/vlie.rs", "fn main() {}\n"),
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
            "[package]\nname = \"new\"\n[package.metadata.vlie]\ntest-binaries = [\"vlie\"]\n[dependencies]\nvlie = \"1\"\n",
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
        "new": {"package-name": "new", "testcases": {"t": matched}},
        "new::it": {"package-name": "new", "testcases": {"one": matched, "two": matched}},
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
    write_executable(fake.join("vlie"), "#!/bin/sh\nexit 0\n")?;
    write(fake, "program.json", &json!({
        "reason": "compiler-artifact", "package_id": "path+vlie", "fresh": false,
        "target": {"name": "vlie", "kind": ["bin"]}, "profile": {"test": false}, "executable": fake.join("vlie"),
    }).to_string())?;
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

/// A nested coverage measurement must never use the build or profile
/// directories of the instrumented job that is running these tests.
fn coverage(root: &Path, fake: &Path, args: &[&str]) -> Result<Output> {
    let mut command = Command::new(crate::xtask());
    command
        .args(["ci", "coverage"])
        .args(args)
        .current_dir(root)
        .env("PATH", prepend_path(&fake.join("bin"))?)
        .env("FAKE", fake)
        .env_remove("GITHUB_OUTPUT")
        .env_remove("GITHUB_STEP_SUMMARY");
    isolate_cargo_environment(&mut command, &root.join("target/custom"));
    Ok(command.output()?)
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
fn a_nested_measurement_does_not_clean_the_callers_profiles() -> Result<()> {
    let checkout = tempfile::tempdir()?;
    let root = checkout.path().canonicalize()?;
    let scratch = tempfile::tempdir()?;
    let fake = scratch.path();
    workspace(&root)?;
    fake_cargo(&root, fake)?;
    let outer = tempfile::tempdir()?;
    let profile = outer.path().join("vlie-%p-%4m.profraw");
    fs::write(&profile, b"protected")?;
    let plan = fake.join("plan.json");
    let parts = fake.join("parts");
    succeeded(&coverage(
        &root,
        fake,
        &[
            "plan",
            "--mode",
            "full",
            "--out",
            plan.to_str().context("plan")?,
        ],
    )?)?;
    let mut command = Command::new(crate::xtask());
    command
        .args(["ci", "coverage", "measure", "--plan"])
        .arg(&plan)
        .args(["--job", "Product contracts", "--out"])
        .arg(&parts)
        .current_dir(&root)
        .env("PATH", prepend_path(&fake.join("bin"))?)
        .env("FAKE", fake)
        .env("LLVM_PROFILE_FILE", &profile)
        .env("CARGO_LLVM_COV_TARGET_DIR", outer.path())
        .env("CARGO_LLVM_COV_SHOW_ENV", "1")
        .env("CARGO_BUILD_BUILD_DIR", outer.path())
        .env("CARGO_TARGET_DIR", outer.path())
        .env_remove("GITHUB_OUTPUT")
        .env_remove("GITHUB_STEP_SUMMARY");
    isolate_cargo_environment(&mut command, &root.join("target/custom"));
    succeeded(&command.output()?)?;
    assert_eq!(fs::read(&profile)?, b"protected");
    assert_eq!(fs::read_dir(outer.path())?.count(), 1);
    Ok(())
}

/// Exercise the real profile directory and LLVM export, including on an
/// already instrumented parent test job.
#[test]
fn measure_exports_covered_lines_from_a_real_crate() -> Result<()> {
    let checkout = tempfile::tempdir()?;
    let root = checkout.path().canonicalize()?;
    let scratch = tempfile::tempdir()?;
    for (path, text) in [
        (".gitignore", "target/\n"),
        (
            "Cargo.toml",
            "[package]\nname = 'vlie-testsuite'\nversion = '0.1.0'\nedition = '2024'\n[workspace]\nmembers = []\n",
        ),
        (
            "src/lib.rs",
            "pub fn covered(x: u32) -> u32 {\n    x + 1\n}\n\n#[test]\nfn calls_product() { assert_eq!(covered(2), 3); }\n",
        ),
        ("tests/diagnostics.rs", "#[test]\nfn excluded() {}\n"),
        ("tests/layers.rs", "#[test]\nfn excluded() {}\n"),
        ("tests/layers/.gitkeep", ""),
        ("tests/diagnostics/.gitkeep", ""),
        ("tests/pipeline/.gitkeep", ""),
        (
            ".config/coverage.toml",
            "[[exclude]]\npath = '(^|/)tests/'\nreason = 'tests'\n",
        ),
        (
            ".config/nextest.toml",
            "[store]\ndir = 'target/nextest'\n[profile.coverage.junit]\npath = 'junit.xml'\n",
        ),
        (
            ".config/test-jobs.toml",
            "gold = []\n[[group]]\nname = 'Tiny crate'\npackages = ['vlie-testsuite']\n",
        ),
        (
            "Cargo.lock",
            "version = 4\n\n[[package]]\nname = 'vlie-testsuite'\nversion = '0.1.0'\n",
        ),
    ] {
        write(&root, path, text)?;
    }
    fs::copy(
        crate::support::repo_root()?.join("rust-toolchain.toml"),
        root.join("rust-toolchain.toml"),
    )?;
    git(&root, &["init", "--quiet"])?;
    git(&root, &["add", "."])?;
    git(&root, &["commit", "--quiet", "-m", "tiny"])?;
    let path = |name| scratch.path().join(name).display().to_string();
    let plan = path("plan.json");
    // Let Cargo and nextest really produce profiles. Only after nextest
    // exits, truncate the header of a copy (or of every profile). The
    // directories are those of this nested measurement, not its caller.
    let bin = scratch.path().join("bin");
    fs::create_dir(&bin)?;
    write_executable(
        bin.join("cargo"),
        r#"#!/bin/sh
set -eu
export PATH="$REAL_PATH"
cargo "$@"
if [ "${1-}:${2-}" = nextest:run ] && [ "$DAMAGE_PROFILES" != none ]; then
    dir=$(dirname "$LLVM_PROFILE_FILE")
    found=no
    for profile in "$dir"/*.profraw "$dir"/.*.profraw; do
        [ -f "$profile" ] || continue
        head -c 16 "$profile" > "$dir/bad-header.profraw"
        found=yes
        break
    done
    if [ "$found" = no ]; then
        printf 'no raw profile to damage in %s\n' "$dir" >&2
        exit 1
    fi
    if [ "$DAMAGE_PROFILES" = all ]; then
        for profile in "$dir"/*.profraw "$dir"/.*.profraw; do
            [ -f "$profile" ] || continue
            head -c 16 "$profile" > "$profile.damaged"
            mv "$profile.damaged" "$profile"
        done
    fi
fi
"#,
    )?;
    let run = |args: &[&str], damage: &str| -> Result<Output> {
        let mut command = Command::new(crate::xtask());
        command
            .args(["ci", "coverage"])
            .args(args)
            .current_dir(&root)
            .env("PATH", prepend_path(&bin)?)
            .env("REAL_PATH", std::env::var_os("PATH").context("PATH")?)
            .env("DAMAGE_PROFILES", damage)
            .env_remove("GITHUB_OUTPUT")
            .env_remove("GITHUB_STEP_SUMMARY");
        isolate_cargo_environment(&mut command, &root.join("target/custom"));
        Ok(command.output()?)
    };
    succeeded(&run(&["plan", "--mode", "full", "--out", &plan], "none")?)?;
    for damage in ["none", "one", "all"] {
        let parts = path(damage);
        let verdict = path("verdict");
        let output = run(
            &[
                "measure",
                "--plan",
                &plan,
                "--job",
                "Tiny crate",
                "--out",
                &parts,
                "--verdict",
                &verdict,
            ],
            damage,
        )?;
        if damage != "all" {
            succeeded(&output).with_context(|| format!("profiles damaged: {damage}"))?;
        }
        assert_eq!(fs::read_to_string(&verdict)?, "passed\n");
        let warnings = String::from_utf8_lossy(&output.stdout);
        if damage != "none" {
            assert!(
                warnings
                    .lines()
                    .any(|line| line.starts_with("::warning::")
                        && line.contains("bad-header.profraw")),
                "{warnings}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let files = fs::read_dir(&parts)?.collect::<std::io::Result<Vec<_>>>()?;
        if damage == "all" {
            assert!(!output.status.success());
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("cargo llvm-cov report failed")
            );
            assert!(files.is_empty());
            continue;
        }
        assert_eq!(files.len(), 1);
        let part: Value = serde_json::from_slice(&fs::read(files[0].path())?)?;
        assert_eq!(part["damaged_profiles"], json!(u64::from(damage == "one")));
        let hit = part["files"]["src/lib.rs"]["lines"]["hit"]
            .as_array()
            .context("the real coverage part has no covered lines")?;
        assert!(hit.contains(&json!(2)), "{part:#}");
        fs::remove_file(&verdict)?;
    }
    Ok(())
}

#[test]
fn a_change_with_no_selected_tests_still_reports_coverage() -> Result<()> {
    let checkout = tempfile::tempdir()?;
    let root = checkout.path().canonicalize()?;
    let scratch = tempfile::tempdir()?;
    let fake = scratch.path();
    workspace(&root)?;
    fake_cargo(&root, fake)?;
    write(&root, "guide/src/index.md", "A documentation change.\n")?;
    git(&root, &["add", "."])?;
    git(&root, &["commit", "--quiet", "-m", "documentation"])?;
    let plan = fake.join("plan.json").display().to_string();
    let parts = fake.join("parts").display().to_string();
    let out = fake.join("report").display().to_string();
    succeeded(&coverage(
        &root,
        fake,
        &["plan", "--mode", "changed", "--out", &plan],
    )?)?;
    let planned: Value = serde_json::from_slice(&fs::read(&plan)?)?;
    assert_eq!(planned["jobs"], json!([]));
    let report = coverage(
        &root,
        fake,
        &["combine", "--plan", &plan, "--parts", &parts, "--out", &out],
    )?;
    succeeded(&report)?;
    assert!(
        String::from_utf8_lossy(&report.stdout)
            .contains("coverage_check=Coverage unavailable (no comparable crates)")
    );
    assert!(fs::read_to_string(fake.join("report/brief.md"))?.starts_with("## Test coverage"));
    assert!(
        !fake.join("log").exists(),
        "an empty selection starts no Cargo process"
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
    assert!(
        !root.join("target").exists(),
        "a clean checkout has no target directory"
    );
    let path = |name: &str| fake.join(name).display().to_string();
    let (plan, parts, out) = (path("plan.json"), path("parts"), path("out"));

    succeeded(&coverage(
        &root,
        fake,
        &["plan", "--mode", "full", "--out", &plan],
    )?)?;
    assert!(!fake.join("log").exists(), "planning compiles no tests");
    let planned: Value = serde_json::from_slice(&fs::read(&plan)?)?;
    let jobs = planned["jobs"].as_array().context("jobs")?;
    let names: Vec<_> = jobs.iter().filter_map(|job| job["name"].as_str()).collect();
    assert_eq!(
        names,
        [
            "Product contracts",
            "Gold diagnostics / Java: Lexical",
            "Gold layers / Kotlin",
            "Gold pipeline / Java"
        ]
    );
    for job in jobs {
        let name = job["name"].as_str().context("job name")?;
        let verdict = path("verdict");
        let args = [
            "measure",
            "--plan",
            &plan,
            "--job",
            name,
            "--out",
            &parts,
            "--verdict",
            &verdict,
        ];
        succeeded(&coverage(&root, fake, &args)?)?;
        assert_eq!(fs::read_to_string(&verdict)?, "passed\n");
    }
    let measured = vlie_xtask::ci::coverage::combine::read_parts(Path::new(&parts))?;
    let companion = measured
        .iter()
        .find(|part| {
            matches!(&part.measured, vlie_xtask::ci::coverage::model::Measured::Unit { krate, .. } if krate == "vlie-testsuite")
        })
        .context("the companion's part")?;
    assert!(
        companion
            .files
            .get("crates/new/src/lib.rs")
            .context("shared dependency coverage")?
            .lines
            .hit
            .contains(&1)
    );
    let combine = ["combine", "--plan", &plan, "--parts", &parts, "--out", &out];
    succeeded(&coverage(&root, fake, &combine)?)?;

    let report: Value = serde_json::from_slice(&fs::read(fake.join("out/report.json"))?)?;
    assert_eq!(
        report["damaged_profiles"],
        json!({
            "Product contracts": 1,
            "Gold diagnostics / Java: Lexical": 1,
            "Gold layers / Kotlin": 1,
            "Gold pipeline / Java": 1,
        })
    );
    let brief = fs::read_to_string(fake.join("out/brief.md"))?;
    for name in &names {
        assert!(
            brief.contains(&format!("{name}: measured with 1 damaged profile")),
            "{brief}"
        );
    }
    let lines = |pointer: &str| report.pointer(pointer).cloned().context(pointer.to_owned());
    // Each crate has what its own tests reach, and the test file isn't counted.
    let covered = |covered: u64| json!({"covered": covered, "total": 1});
    assert_eq!(lines("/unit/crates/new/total/lines")?, covered(1));
    assert_eq!(lines("/unit/crates/vlie/total/lines")?, covered(1));
    assert_eq!(
        lines("/unit/total/lines")?,
        json!({"covered": 2, "total": 2})
    );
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
    let compare = coverage(
        &root,
        fake,
        &[
            "combine",
            "--plan",
            &plan,
            "--parts",
            &parts,
            "--out",
            &out,
            "--baseline",
            &out,
        ],
    )?;
    succeeded(&compare)?;
    assert!(String::from_utf8_lossy(&compare.stdout).contains("coverage_status=same"));
    let log = fs::read_to_string(fake.join("log"))?;
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("test --locked -p vlie-testsuite --test"))
            .count(),
        3
    );
    assert_eq!(
        log.lines()
            .filter(|line| line.starts_with("nextest run "))
            .count(),
        1
    );
    assert!(
        !log.contains("--archive-file") && !log.contains("--workspace --no-run")
            && log.contains("nextest list --locked --profile coverage --message-format json -p new -p vlie-testsuite --lib --bins --test it")
            && log.contains("nextest run --locked --profile coverage --no-tests=fail -p new -p vlie-testsuite")
            && log.contains("package(=new)")
            && log.lines().find(|line| line.starts_with("nextest run ")).is_some_and(|line| line.contains("--lib --bins --test it") && !line.contains("--test diagnostics") && !line.contains("--test layers")),
        "{log}"
    );
    assert!(
        log.contains("build --locked -p vlie --message-format=json-render-diagnostics --bin vlie"),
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

    let verdict = path("unit-verdict");
    let measure = [
        "measure",
        "--plan",
        &plan,
        "--job",
        "Product contracts",
        "--out",
        &parts,
        "--verdict",
        &verdict,
    ];
    // Export failure cannot turn the passed test verdict into a failed one.
    write(fake, "export.broken", "")?;
    assert!(!coverage(&root, fake, &measure)?.status.success());
    assert_eq!(fs::read_to_string(&verdict)?, "passed\n");
    let missing = path("missing-parts");
    let incomplete = path("incomplete-report");
    let result = coverage(
        &root,
        fake,
        &[
            "combine",
            "--plan",
            &plan,
            "--parts",
            &missing,
            "--out",
            &incomplete,
        ],
    )?;
    assert!(!result.status.success());
    let brief = fs::read_to_string(Path::new(&incomplete).join("brief.md"))?;
    assert!(brief.contains("Jobs without figures"));
    for name in &names {
        assert!(brief.contains(name));
    }
    assert!(!Path::new(&incomplete).join("report.json").exists());
    fs::remove_file(&verdict)?;
    fs::remove_file(fake.join("export.broken"))?;
    // A successful test run cannot publish a report without its product
    // coverage, even when its tool crate exported figures.
    let saved = ["new.json", "new.lcov"].map(|name| fs::read(fake.join(name)).unwrap());
    export(
        &root,
        fake,
        "new",
        &[("crates/vlie-testsuite/src/lib.rs", 1)],
    )?;
    let no_figures = coverage(&root, fake, &measure)?;
    assert!(!no_figures.status.success());
    assert!(String::from_utf8_lossy(&no_figures.stderr).contains("new has code and no figure"));
    assert_eq!(fs::read_to_string(&verdict)?, "passed\n");
    fs::remove_file(&verdict)?;
    for (name, original) in ["new.json", "new.lcov"].into_iter().zip(saved) {
        fs::write(fake.join(name), original)?;
    }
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
        "--out",
        &parts,
    ];
    assert!(!coverage(&root, fake, &args)?.status.success());
    assert!(!coverage(&root, fake, &combine)?.status.success());
    Ok(())
}

/// Planning needs no compiler; a failure building an individual job cannot
/// produce its verdict or coverage part or start tests in another job.
#[test]
fn a_job_build_failure_cannot_publish_its_verdict_or_part() -> Result<()> {
    let checkout = tempfile::tempdir()?;
    let root = checkout.path().canonicalize()?;
    let scratch = tempfile::tempdir()?;
    let fake = scratch.path();
    workspace(&root)?;
    fake_cargo(&root, fake)?;
    assert!(
        !root.join("target").exists(),
        "a clean checkout has no target directory"
    );
    let path = |name: &str| fake.join(name).display().to_string();
    let (plan, parts, verdict) = (path("plan.json"), path("parts"), path("verdict"));
    write(fake, "build.broken", "")?;
    succeeded(&coverage(
        &root,
        fake,
        &["plan", "--mode", "full", "--out", &plan],
    )?)?;
    assert!(!fake.join("log").exists());
    let previous = fs::read(&plan)?;
    for (job, reason) in [
        ("Product contracts", "listing this job's tests"),
        (
            "Gold diagnostics / Java: Lexical",
            "building this job's instrumented gold harness",
        ),
    ] {
        let output = coverage(
            &root,
            fake,
            &[
                "measure",
                "--plan",
                &plan,
                "--job",
                job,
                "--out",
                &parts,
                "--verdict",
                &verdict,
            ],
        )?;
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(reason), "{error}");
        assert!(!Path::new(&verdict).exists());
        assert!(fs::read_dir(&parts)?.next().is_none());
        assert_eq!(fs::read(&plan)?, previous);
    }
    let log = fs::read_to_string(fake.join("log"))?;
    assert!(log.contains(
        "nextest list --locked --profile coverage --message-format json -p new -p vlie-testsuite"
    ));
    assert!(log.contains("test --locked -p vlie-testsuite --test diagnostics --no-run"));
    assert!(
        !log.contains("nextest run")
            && !log.contains("llvm-cov report")
            && !log.contains("gold diagnostics")
    );
    Ok(())
}
