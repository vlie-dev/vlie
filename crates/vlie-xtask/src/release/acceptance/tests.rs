// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs;

#[cfg(unix)]
use serde_json::{Value, json};

use super::{Milestone, check_milestone};
#[cfg(unix)]
use super::{check_mcp, check_project, run_scenario_with};
#[cfg(unix)]
use crate::executable::write_executable;

#[test]
fn only_the_matching_completed_milestone_is_accepted() {
    let closed = || Milestone {
        title: "v1.0.0".to_owned(),
        open_issues: 0,
    };
    let opened = || Milestone {
        title: "v1.0.0".to_owned(),
        open_issues: 1,
    };
    let other = Milestone {
        title: "v2.0.0".to_owned(),
        open_issues: 8,
    };

    check_milestone("v1.0.0", &[vec![other], vec![closed()]]).unwrap();
    for pages in [
        vec![vec![]],
        vec![vec![opened()]],
        vec![vec![closed()], vec![closed()]],
    ] {
        assert!(check_milestone("v1.0.0", &pages).is_err());
    }
}

#[cfg(unix)]
#[test]
fn cli_requires_trust_sync_model_and_exact_diagnostic() {
    let base_diag = json!({
        "code": "J08001",
        "severity": "error",
        "file": "src/main/java/example/App.java",
        "range": {"start": {"line": 9}},
    });
    let mut wrong_code = base_diag.clone();
    wrong_code["code"] = json!("J33009");
    let mut wrong_line = base_diag.clone();
    wrong_line["range"] = json!({"start": {"line": 8}});

    let cases: Vec<(&str, Vec<Value>, bool)> = vec![
        ("success", vec![base_diag.clone()], true),
        (
            "extra",
            vec![
                base_diag.clone(),
                json!({"code": "J33062", "severity": "warning"}),
            ],
            false,
        ),
        ("wrong_code", vec![wrong_code], false),
        ("wrong_line", vec![wrong_line], false),
        ("wrong_status", vec![base_diag.clone()], false),
        ("missing_model", vec![base_diag.clone()], false),
        ("failed_sync", vec![base_diag.clone()], false),
        ("failed_trust", vec![base_diag], false),
    ];

    let empty_env = BTreeMap::new();
    for (name, diagnostics, should_succeed) in cases {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path();
        let binary = project.join("vlie");
        let payload = diagnostics
            .iter()
            .map(|item| serde_json::to_string(item).unwrap())
            .collect::<Vec<_>>()
            .join("\n");
        let trust_exit = if name == "failed_trust" { 2 } else { 0 };
        let sync_exit = if name == "failed_sync" { 2 } else { 0 };
        let check_exit = if name == "wrong_status" { 0 } else { 1 };
        let write_model = if name == "missing_model" {
            ""
        } else {
            "    mkdir -p .vlie; echo \"{}\" > .vlie/project.json\n"
        };
        let script = format!(
            "#!/bin/sh\n\
             printf \"%s\\n\" \"$*\" >> calls\n\
             case \"$1\" in\n\
               trust) exit {trust_exit} ;;\n\
               sync)\n\
             {write_model}\
                 exit {sync_exit} ;;\n\
               check) cat <<'EOF'\n\
             {payload}\n\
             EOF\n\
                 exit {check_exit} ;;\n\
               *) exit 2 ;;\n\
             esac\n"
        );
        write_executable(&binary, script).unwrap();

        let result = check_project(&binary, project, &empty_env);
        assert_eq!(result.is_ok(), should_succeed, "case {name}: {result:?}");

        let expected_calls = [
            format!("trust --grant {}", project.display()),
            format!("sync --capture off --project-dir {}", project.display()),
            format!("check --no-sync --format json {}", project.display()),
        ];
        let count = match name {
            "failed_trust" => 1,
            "failed_sync" | "missing_model" => 2,
            _ => 3,
        };
        let actual_calls: Vec<String> = fs::read_to_string(project.join("calls"))
            .unwrap()
            .lines()
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(actual_calls, expected_calls[..count], "case {name}");
    }
}

#[cfg(unix)]
#[test]
fn mcp_failure_and_wrong_callers_fail_the_scenario() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path();
    let binary = project.join("vlie");
    let empty_env = BTreeMap::new();

    write_executable(&binary, "#!/bin/sh\nexit 2\n").unwrap();
    assert!(check_mcp(&binary, project, &empty_env).is_err());

    for (callers, should_succeed) in [(r#"["example.App#caller"]"#, true), ("[]", false)] {
        let responses = [
            json!({"jsonrpc": "2.0", "id": 1, "result": {}}),
            json!({"jsonrpc": "2.0", "id": 2, "result": {"tools": [{"name": "vlie_eval"}]}}),
            json!({"jsonrpc": "2.0", "id": 3, "result": {"isError": false, "content": [{"text": callers}]}}),
        ];
        let body = responses
            .iter()
            .map(|r| {
                format!(
                    "read -r request\ncat <<'EOF'\n{}\nEOF",
                    serde_json::to_string(r).unwrap()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        write_executable(&binary, format!("#!/bin/sh\n{body}\n")).unwrap();
        let result = check_mcp(&binary, project, &empty_env);
        assert_eq!(
            result.is_ok(),
            should_succeed,
            "callers={callers}: {result:?}"
        );
    }

    // A tool entry without a string `name` must be refused.
    let bad_tools = [
        json!({"jsonrpc": "2.0", "id": 1, "result": {}}),
        json!({"jsonrpc": "2.0", "id": 2, "result": {"tools": [{"name": "vlie_eval"}, {"x": 1}]}}),
        json!({"jsonrpc": "2.0", "id": 3, "result": {"isError": false, "content": [{"text": r#"["example.App#caller"]"#}]}}),
    ];
    let body = bad_tools
        .iter()
        .map(|r| {
            format!(
                "read -r request\ncat <<'EOF'\n{}\nEOF",
                serde_json::to_string(r).unwrap()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    write_executable(&binary, format!("#!/bin/sh\n{body}\n")).unwrap();
    assert!(check_mcp(&binary, project, &empty_env).is_err());
}

#[cfg(unix)]
#[test]
fn editor_jobs_run_the_prebuilt_xtask_in_repo_root_with_isolated_home() {
    let dir = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(dir.path()).unwrap().join("repo");
    fs::create_dir_all(root.join("tools/acceptance/maven")).unwrap();
    fs::create_dir_all(root.join("tools/acceptance/gradle")).unwrap();
    fs::create_dir_all(root.join("editors/vscode")).unwrap();

    let assets = dir.path().join("assets");
    fs::create_dir(&assets).unwrap();
    fs::write(
        assets.join("install.sh"),
        r#"#!/bin/sh
set -eu
mkdir -p "$HOME/.local/bin"
printf '#!/bin/sh\necho "vlie 1.2.3"\n' > "$HOME/.local/bin/vlie"
chmod +x "$HOME/.local/bin/vlie"
"#,
    )
    .unwrap();

    let log = dir.path().join("xtask.log");
    let stub_xtask = dir.path().join("xtask");
    write_executable(
        &stub_xtask,
        format!(
            "#!/bin/sh\nprintf '%s|%s|%s\\n' \"$PWD\" \"$HOME\" \"$*\" >> \"{}\"\n",
            log.display()
        ),
    )
    .unwrap();

    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let xvfb = bin.join("xvfb-run");
    write_executable(&xvfb, "#!/bin/sh\nexit 0\n").unwrap();
    let orig_path = std::env::join_paths([
        bin,
        std::path::PathBuf::from("/bin"),
        std::path::PathBuf::from("/usr/bin"),
    ])
    .unwrap();

    let original_home = std::env::var("HOME").unwrap_or_default();
    run_scenario_with(
        &assets,
        "1.2.3",
        &root,
        &stub_xtask,
        &orig_path,
        |_, _, _| Ok(()),
        |_, _, _| Ok(()),
    )
    .unwrap();

    let lines: Vec<String> = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(ToOwned::to_owned)
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");

    let expected_args = [
        format!(
            "editor-test prepare-e2e --model-project {}",
            root.join("tools/acceptance/maven").display()
        ),
        "editor-test neovim-e2e".to_owned(),
    ];
    for (line, expected_arg) in lines.iter().zip(expected_args.iter()) {
        let parts: Vec<&str> = line.splitn(3, '|').collect();
        assert_eq!(parts[0], root.to_string_lossy(), "{line}");
        assert_ne!(parts[1], original_home, "{line}");
        assert_eq!(parts[2], expected_arg, "{line}");
    }
}

/// The tests of this binary run on threads of one process, so a program one
/// test writes must run while another test starts a process.
#[cfg(unix)]
#[test]
fn a_written_program_runs_while_other_threads_start_processes() {
    let dir = tempfile::tempdir().unwrap();
    std::thread::scope(|threads| {
        for thread in 0..8 {
            let program = dir.path().join(format!("program-{thread}"));
            threads.spawn(move || {
                for _ in 0..50 {
                    write_executable(&program, "#!/bin/sh\nexit 0\n").unwrap();
                    let status = std::process::Command::new(&program).status();
                    assert!(status.unwrap().success());
                }
            });
        }
    });
}
