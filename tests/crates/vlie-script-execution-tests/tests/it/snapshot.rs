// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_core::FileId;
use vlie_salsa::{AnalysisDraft, CallCancellation, VlieDatabase};
use vlie_script_execution::snapshot::{
    Analysis, OverlayError, StagedInputs, StagedSnapshot, StagedTrial, TransactionHostError,
};
use vlie_workspace::TemporarySource;

use crate::support::MemoryScriptAnalysis;

fn edit(file: u32, path: &str, text: &str) -> TemporarySource {
    TemporarySource::Edit {
        file: FileId::new(file),
        path: path.into(),
        text: Arc::from(text),
    }
}

fn create(path: &str, text: &str, file: Option<u32>) -> TemporarySource {
    TemporarySource::Create {
        path: path.into(),
        text: Arc::from(text),
        file: file.map(FileId::new),
    }
}

#[test]
fn trial_matches_physical_inputs_order_independently_and_checks_identity() {
    let trial = StagedTrial {
        db: AnalysisDraft::from_workspace(&VlieDatabase::default()),
        vfs: Arc::new(vlie_vfs::Vfs::new()),
        sources: vec![
            edit(1, "/w/B.java", "class B {}"),
            TemporarySource::Delete(FileId::new(0)),
            create("/w/C.kt", "class C", Some(2)),
        ],
    };
    let request = |created_id| {
        vec![
            create("/w/C.kt", "class C", created_id),
            edit(1, "/w/B.java", "class B {}"),
            TemporarySource::Delete(FileId::new(0)),
        ]
    };
    assert!(trial.matches_sources(&request(None)));
    assert!(trial.matches_sources(&request(Some(2))));
    assert!(!trial.matches_sources(&request(Some(3))));
    assert!(!trial.matches_sources(&request(None)[..2]));
    let mut different = request(None);
    different[0] = create("/w/D.kt", "class D", None);
    assert!(!trial.matches_sources(&different));
    let mut different = request(None);
    different[0] = create("/w/C.kt", "class Changed", None);
    assert!(!trial.matches_sources(&different));
    let mut different = request(None);
    different[1] = edit(1, "/w/Renamed.java", "class B {}");
    assert!(!trial.matches_sources(&different));
    different[1] = edit(1, "/w/B.java", "class Changed {}");
    assert!(!trial.matches_sources(&different));
    different[1] = TemporarySource::Delete(FileId::new(1));
    assert!(!trial.matches_sources(&different));
    different[1] = TemporarySource::Delete(FileId::new(0));
    assert!(!trial.matches_sources(&different));
    let duplicates = StagedTrial {
        db: AnalysisDraft::from_workspace(&VlieDatabase::default()),
        vfs: Arc::new(vlie_vfs::Vfs::new()),
        sources: vec![
            TemporarySource::Delete(FileId::new(0)),
            TemporarySource::Delete(FileId::new(0)),
        ],
    };
    assert!(!duplicates.matches_sources(&[TemporarySource::Delete(FileId::new(0))]));
}

#[test]
fn staged_snapshot_transfers_only_trials_with_known_physical_inputs() {
    let snapshot = |inputs| StagedSnapshot {
        db: AnalysisDraft::from_workspace(&VlieDatabase::default()),
        analysis: None,
        checked: Vec::new(),
        inputs,
    };
    assert!(snapshot(None).into_trial().is_none());
    let vfs = Arc::new(vlie_vfs::Vfs::new());
    let inputs = StagedInputs {
        vfs: vfs.clone(),
        sources: vec![create("/w/A.java", "class A {}", None)],
    };
    let trial = snapshot(Some(inputs)).into_trial().unwrap();
    assert!(Arc::ptr_eq(&trial.vfs, &vfs));
    assert!(trial.matches_sources(&[create("/w/A.java", "class A {}", None)]));
    assert!(!trial.matches_sources(&[]));
}

#[test]
fn default_analysis_port_checks_paths_and_reports_unsupported_operations() {
    let host = MemoryScriptAnalysis::default();
    let db = VlieDatabase::default();
    assert_eq!(host.argument_path("src/A.java").unwrap(), "src/A.java");
    assert_eq!(host.input_path("src/A.java").unwrap(), "src/A.java");
    assert_eq!(
        host.transaction_path("/w", "src/A.java").unwrap(),
        "/w/src/A.java"
    );
    assert_eq!(
        host.transaction_path("/w", "/w/src/A.java").unwrap(),
        "/w/src/A.java"
    );
    for path in [
        "../escape.java",
        "src/../escape.java",
        "/outside/A.java",
        "/workspace/A.java",
    ] {
        assert!(
            matches!(
                host.transaction_path("/w", path),
                Err(TransactionHostError::OutsideWorkspace)
            ),
            "{path}"
        );
    }
    let ids = vec![FileId::new(2), FileId::new(1)];
    assert_eq!(host.checked(&db, ids.clone()), ids);
    assert!(host.staged_turns().is_none());
    assert!(
        matches!(host.transaction_code_action(&db,"id"),Err(TransactionHostError::FixNotFound(id)) if id == "id")
    );
    let cancellation = Arc::new(CallCancellation::default());
    assert_eq!(
        host.overlay_diagnostics(&[], None, cancellation.clone()),
        Err(OverlayError::Failed(
            "overlay diagnostics are unavailable in this host".into()
        ))
    );
    assert_eq!(
        host.staged_overlay_diagnostics(&db, &[], None, cancellation.clone()),
        Err(OverlayError::Failed(
            "overlay diagnostics are unavailable in this host".into()
        ))
    );
    assert!(
        matches!(host.staged_snapshot(&db,&[],cancellation),Err(OverlayError::Failed(message)) if message == "staged snapshots are unavailable in this host")
    );
}
