// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use anyhow::Result;
use serde_json::Value;

use crate::executable::write_executable;
use crate::support::repo_root;

fn scenario(name: &str) -> Result<(bool, Vec<Value>)> {
    let scratch = tempfile::tempdir()?;
    let assets = scratch.path().join("assets");
    fs::create_dir(&assets)?;
    let tools = scratch.path().join("tools");
    fs::create_dir(&tools)?;
    // The scenario exercises the actual command, replacing only the candidate installer and executable.
    write_executable(
        &assets.join("install.sh"),
        r#"#!/bin/sh
set -eu
mkdir -p "$HOME/.local/bin"
cat > "$HOME/.local/bin/vlie" <<'SCRIPT'
#!/bin/sh
VLIE_TEST_STUB_MODE=first-use exec "$FIRST_USE_STUB" "$@"
SCRIPT
chmod +x "$HOME/.local/bin/vlie"
"#,
    )?;
    write_executable(&tools.join("gradle"), "#!/bin/sh\n[ \"$1\" = --stop ]\n")?;
    let path = std::env::join_paths(std::iter::once(tools).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))?;
    let report = scratch.path().join("report.json");
    let result = Command::new(crate::xtask())
        .current_dir(repo_root()?)
        .arg("release-first-use")
        .arg(&assets)
        .arg("0.0.4-pre-alpha")
        .arg(&report)
        .env("FIRST_USE_TEST_SCENARIO", name)
        .env("FIRST_USE_STUB", crate::test_stub())
        .env("GRADLE_RO_DEP_CACHE", "/shared")
        .env("VLIE_DAEMON_ADDRESS", "elsewhere")
        .env("PATH", path)
        .output()?;
    let reports = serde_json::from_slice(&fs::read(&report)?)?;
    Ok((result.status.success(), reports))
}

#[test]
fn first_use_records_six_trials_with_correct_ordering() -> Result<()> {
    let (success, reports) = scenario("normal")?;
    assert!(success, "{reports:?}");
    assert_eq!(reports.len(), 6);
    for (row, (project, cache)) in reports.iter().zip(
        ["maven", "gradle", "android"]
            .into_iter()
            .flat_map(|project| ["cold", "cached"].map(|cache| (project, cache))),
    ) {
        assert_eq!(row["project"], project);
        assert_eq!(row["cache"], cache);
        for phase in [
            "install_s",
            "trust_s",
            "sync_accept_s",
            "sync_start_s",
            "sync_end_s",
            "first_syntax_s",
            "first_correct_semantic_s",
        ] {
            assert!(row[phase].is_number(), "missing {phase}: {row}");
        }
        assert!(row["first_syntax_s"].as_f64().unwrap() < row["sync_end_s"].as_f64().unwrap());
        assert!(
            row["sync_end_s"].as_f64().unwrap()
                <= row["first_correct_semantic_s"].as_f64().unwrap()
        );
    }
    Ok(())
}

#[test]
fn first_use_protocol_failures_report_every_trial() -> Result<()> {
    for (name, expected) in [
        ("late", "syntax diagnostic arrived after sync ended"),
        ("pre_sync_only", "LSP closed before"),
        ("partial_only", "LSP closed before"),
        ("failed", "sync failed"),
        ("incomplete", "sync failed"),
        ("missing_model", "did not create its project model"),
        ("closed", "LSP closed before"),
    ] {
        let (success, reports) = scenario(name)?;
        assert!(!success, "{name}: {reports:?}");
        assert_eq!(reports.len(), 6);
        for row in reports {
            assert!(
                row["error"]
                    .as_str()
                    .is_some_and(|error| error.contains(expected)),
                "{name}: {row}"
            );
        }
    }
    Ok(())
}
