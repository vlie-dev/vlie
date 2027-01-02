// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which commands share an editor's workspace, or a warm session, when they
//! name the folder or its configuration by other paths.

use super::*;
use vlied_check::{CheckOutcome, CheckReporting, CheckRequest, CheckScope, Measure};

fn check(
    session: &mut WorkspaceSession,
    project_dir: &Path,
    config: Option<&Path>,
) -> CheckOutcome {
    let request = CheckRequest {
        project_dir,
        config_path: config,
        jobs_flag: Some(1),
        scope: CheckScope::WorkingSet,
        min_severity: None,
        reporting: CheckReporting {
            strict: false,
            measure: Measure::default(),
            format: vlie::cli::OutputFormat::Text,
        },
    };
    session.check(request, |_| {}).unwrap()
}

#[test]
fn command_configuration_reads_run_on_the_caller() {
    let (_dir, root, _) = folder();
    let editor = Editor::open(&[&root]);
    let mut session = WorkspaceSession::retained();
    session.set_editor(Some(Arc::clone(&editor.endpoint)));

    let (_, default_reads) = crate::count_trace_target(
        "vlied_engine::workspace_session::command_config_read",
        || check(&mut session, &root, None),
    );
    assert!(!session.is_loaded());
    assert_eq!(default_reads, 1);

    let (_, explicit_reads) = crate::count_trace_target(
        "vlied_engine::workspace_session::command_config_read",
        || check(&mut session, &root, Some(&root.join(".vlie.toml"))),
    );
    assert!(!session.is_loaded());
    assert_eq!(explicit_reads, 2);

    // An invalid explicit config fails directly on the caller without loading
    // a fallback disk workspace or disturbing the attached editor.
    let bad_cfg = root.join("broken.toml");
    std::fs::write(&bad_cfg, "[broken").unwrap();
    let Err(err) = session.check_editor(CheckRequest {
        project_dir: &root,
        config_path: Some(&bad_cfg),
        jobs_flag: Some(1),
        scope: CheckScope::WorkingSet,
        min_severity: None,
        reporting: CheckReporting {
            strict: false,
            measure: Measure::default(),
            format: vlie::cli::OutputFormat::Text,
        },
    }) else {
        panic!("expected malformed config error");
    };
    assert!(matches!(err, vlied_check::CheckError::Config(_)), "{err:?}");
    assert!(!session.is_loaded());

    let (query, query_reads) = crate::count_trace_target(
        "vlied_engine::workspace_session::command_config_read",
        || {
            session
                .query(&root, vlie::cli::QueryOperation::Symbols, None, None)
                .unwrap()
        },
    );
    assert!(query.warm);
    assert!(!session.is_loaded());
    assert_eq!(query_reads, 1);
}
