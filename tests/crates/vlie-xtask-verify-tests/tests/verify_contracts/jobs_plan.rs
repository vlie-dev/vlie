// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Output;

use serde_json::{Value, json};
use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
use vlie_test_mocks::xtask_external::{ScriptedCalls, exit_status};
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_verify::verify::jobs::{TestJobsArgs, plan_with};

const DIAGNOSTIC: &str = "tests/diagnostics/java/01-syntax/Example.java";
const PIPELINE: &str = "tests/pipeline/kotlin/01-valid/Example.kt";
const CONFIG: &str = "[[group]]\nname = 'Root'\npackages = ['root']\n[[gold]]\nname = 'Syntax rules'\ndiagnostics = [1]\n";

fn fixture() -> MemoryFileSystem {
    let mut fs = MemoryFileSystem::default();
    fs.put_file(
        "repo/Cargo.toml",
        "[package]\nname = 'root'\n[workspace]\nmembers = []\n",
    );
    fs.put_file("repo/.config/test-jobs.toml", CONFIG);
    fs.put_file("repo/listing.json", json!({"rust-suites":{"root":{"package-name":"root","testcases":{"contract":{"filter-match":{"status":"matches"}}}}}}).to_string());
    fs.put_file(Path::new("repo").join(DIAGNOSTIC), "class Example {}");
    fs.put_file(Path::new("repo").join(PIPELINE), "val example = 1");
    fs
}

fn args(base: Option<&str>, output: &str) -> TestJobsArgs {
    TestJobsArgs {
        tests: PathBuf::from("repo/listing.json"),
        base: base.map(str::to_owned),
        gold: Path::new("repo").join(output),
    }
}

fn response(text: &str) -> std::io::Result<Output> {
    Ok(Output {
        status: exit_status(0),
        stdout: text.as_bytes().to_vec(),
        stderr: Vec::new(),
    })
}

#[test]
fn full_and_changed_job_plans_write_exact_fixture_lists_and_test_ids() {
    let mut fs = fixture();
    let full = plan_with(Path::new("repo"), &args(None, "full"), &mut fs, "", |_| {
        unreachable!("full plan needs no Git")
    })
    .unwrap();
    assert!(full.contains("gold=[\"java-Syntax-rules\",\"pipeline-kotlin\"]\n"));
    assert!(full.contains("layers=true\n"));
    let jobs: Value = serde_json::from_str(
        full.lines()
            .find_map(|line| line.strip_prefix("crates="))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(jobs[0]["test_ids"]["root"], json!(["root::contract"]));
    for (name, path) in [
        ("java-Syntax-rules", DIAGNOSTIC),
        ("pipeline-kotlin", PIPELINE),
    ] {
        assert_eq!(
            fs.read_text(&Path::new("repo/full").join(format!("{name}.txt")))
                .unwrap(),
            format!("{path}\n")
        );
    }
    let mut script = ScriptedCalls::new([
        response(&format!(" M {DIAGNOSTIC}\0")),
        response(""),
        response("base\n"),
        response(""),
        response(""),
    ]);
    let changed = plan_with(
        Path::new("repo"),
        &args(Some("base"), "changed"),
        &mut fs,
        "",
        |args| {
            script
                .call(args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
                .unwrap()
        },
    )
    .unwrap();
    assert!(changed.contains("gold=[\"java-Syntax-rules\"]\n"));
    assert!(changed.contains("layers=false\n"));
    assert_eq!(
        fs.read_text(Path::new("repo/changed/java-Syntax-rules.txt"))
            .unwrap(),
        format!("{DIAGNOSTIC}\n")
    );
    assert!(
        fs.read_text(Path::new("repo/changed/pipeline-kotlin.txt"))
            .is_err()
    );
    assert_eq!(script.calls().len(), 5);
}

#[test]
fn invalid_job_inventory_or_subjects_fail_before_gold_lists_are_created() {
    let root = Path::new("repo");
    for (path, text, message) in [
        ("repo/listing.json", "{\"rust-suites\":{}}", "lists no test"),
        ("repo/listing.json", "bad JSON", "parsing"),
        (
            "repo/.config/test-jobs.toml",
            "gold=[]\n[[group]]\nname='Wrong'\npackages=['other']",
            "has no gold subject",
        ),
        (
            "repo/.config/test-jobs.toml",
            "[[group]]\nname='Wrong'\npackages=['other']\n[[gold]]\nname='Syntax rules'\ndiagnostics=[1]",
            "missing crate",
        ),
        (
            "repo/.config/test-jobs.toml",
            "[[group]]\nname='Root'\npackages=['root']\n[[gold]]\nname='../outside'\ndiagnostics=[1]",
            "invalid gold job name",
        ),
    ] {
        let mut fs = fixture();
        fs.put_file(path, text);
        let error =
            plan_with(root, &args(None, "output"), &mut fs, "", |_| unreachable!()).unwrap_err();
        assert!(format!("{error:#}").contains(message), "{error:#}");
        assert!(fs.entry_kind(&root.join("output")).is_err());
    }
    let mut fs = fixture();
    let error = plan_with(root, &args(Some("base"), "output"), &mut fs, "", |_| {
        Err(std::io::Error::other("unavailable Git"))
    })
    .unwrap_err();
    assert!(error.to_string().contains("git cannot tell what changed"));
    assert!(fs.entry_kind(&root.join("output")).is_err());
    fs.set_failure(
        FileOperation::Write,
        "repo/output/java-Syntax-rules.txt",
        std::io::ErrorKind::PermissionDenied,
    );
    let error =
        plan_with(root, &args(None, "output"), &mut fs, "", |_| unreachable!()).unwrap_err();
    assert!(format!("{error:#}").contains("java-Syntax-rules.txt"));
}
