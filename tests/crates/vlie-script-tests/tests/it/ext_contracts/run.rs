// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::Arc;

    use vlie_core::FileId;
    use vlie_salsa::{CallCancellation, VlieDatabase};

    use vlie_script_execution::{run::{Run, Stop}, snapshot::StagedTurns};
    use vlie_script_execution::Limits;
    use vlie_script_execution::snapshot::{Analysis, CodeActionMode, OverlayError, Snapshot, StagedChange, StagedSnapshot};

    struct TurnCancelledAnalysis;
    impl Analysis for TurnCancelledAnalysis {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }
        fn staged_turns(&self) -> Option<&dyn StagedTurns> {
            Some(self)
        }
    }
    impl StagedTurns for TurnCancelledAnalysis {
        fn read(
            &self,
            base: VlieDatabase,
            _: &[StagedChange],
            _: Arc<CallCancellation>,
            _: &mut dyn FnMut(&StagedSnapshot),
        ) -> Result<VlieDatabase, OverlayError> {
            Ok(base)
        }
        fn cancelled_by_turn(&self) -> bool {
            true
        }
    }

    #[test]
    fn shown_path_strips_root_slash_and_turn_cancellation_marks_changed() {
        let run = Run::new(
            Snapshot {
                db: VlieDatabase::default(),
                root: "/".into(),
                analysis: Arc::new(TurnCancelledAnalysis),
                scripts: vlie_script_api::packaged_scripts(Vec::new),
            },
            vlie_extension_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        );
        assert_eq!(run.shown_path("/src/A.java"), "src/A.java");
        assert_eq!(run.shown_path("relative.java"), "relative.java");
        // When `StagedTurns::cancelled_by_turn()` is true, `refuse_overlay`
        // and `catch_interruption` classify the interruption as `Stop::Changed`
        // rather than `Stop::Cancelled`.
        let _ = run.refuse_overlay(OverlayError::Cancelled);
        assert!(matches!(run.stop_reason(), Some(Stop::Changed)));
    }
}
