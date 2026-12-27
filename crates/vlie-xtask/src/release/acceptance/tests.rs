// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

#[cfg(unix)]
use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[cfg(unix)]
use serde_json::{Value, json};

use super::{Milestone, check_milestone};
#[cfg(unix)]
use super::{check_mcp, check_project};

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
        fs::write(&binary, script).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();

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

    fs::write(&binary, "#!/bin/sh\nexit 2\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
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
        fs::write(&binary, format!("#!/bin/sh\n{body}\n")).unwrap();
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
    fs::write(&binary, format!("#!/bin/sh\n{body}\n")).unwrap();
    assert!(check_mcp(&binary, project, &empty_env).is_err());
}
