// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which commands share an editor's workspace, or a warm session, when they
//! name the folder or its configuration by other paths.

use super::*;
use vlied_engine::{CheckOutcome, CheckReporting, CheckRequest, CheckScope, Measure};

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
    let _cache = crate::engine_test_cache();
    use vlied_engine::workspace_session::editor::take_command_config_reads;

    let (_dir, root, _) = folder();
    let editor = Editor::open(&[&root]);
    let mut session = WorkspaceSession::retained();
    session.set_editor(Some(Arc::clone(&editor.endpoint)));
    take_command_config_reads();

    check(&mut session, &root, None);
    assert!(!session.is_loaded());
    assert_eq!(take_command_config_reads(), 1);

    check(&mut session, &root, Some(&root.join(".vlie.toml")));
    assert!(!session.is_loaded());
    assert_eq!(take_command_config_reads(), 2);

    let query = session
        .query(&root, vlie::cli::QueryOperation::Symbols, None, None)
        .unwrap();
    assert!(query.warm);
    assert!(!session.is_loaded());
    assert_eq!(take_command_config_reads(), 1);
}
