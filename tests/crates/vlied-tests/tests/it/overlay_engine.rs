// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;
use vlie_salsa::{CallCancellation};
use vlied_check::{CheckError, CheckReporting, CheckRequest, CheckScope, Measure};
use vlied_engine::{WorkspaceSession};

#[test]
fn overlay_load_honors_cancellation() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {}").unwrap();
    let cancellation = Arc::new(CallCancellation::default());
    cancellation.cancel();
    let mut session = WorkspaceSession::default();
    session.set_cancellation(Some(cancellation));
    let request = CheckRequest {
        project_dir: root.path(),
        config_path: None,
        jobs_flag: Some(1),
        scope: CheckScope::WorkingSet,
        min_severity: None,
        reporting: CheckReporting {
            strict: false,
            measure: Measure::default(),
            format: vlie::cli::OutputFormat::Json,
        },
    };
    let result = session.check_overlays(
        request,
        &[(PathBuf::from("A.java"), Arc::from("class A { int x = 1; }"))],
        |_| {},
    );
    assert!(matches!(
        result,
        Err(CheckError::Analysis(vlie_analysis::DriverError::Cancelled))
    ));
}
