// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::Arc;

    use vlie_core::FileId;
    use vlie_salsa::{CallCancellation, VlieDatabase};

    use vlie_script_execution::Limits;
    use vlie_script_execution::snapshot::{
        Analysis, CodeActionMode, OverlayError, Snapshot, StagedChange, StagedSnapshot,
    };
    use vlie_script_execution::{
        run::{Run, Stop},
        snapshot::StagedTurns,
    };

    struct StagedReadAnalysis;
    impl Analysis for StagedReadAnalysis {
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
    impl StagedTurns for StagedReadAnalysis {
        fn read(
            &self,
            base: VlieDatabase,
            _: &[StagedChange],
            _: Arc<CallCancellation>,
            _: &mut Option<StagedSnapshot>,
            _: &mut dyn FnMut(&VlieDatabase, Option<&StagedSnapshot>),
        ) -> Result<VlieDatabase, OverlayError> {
            Ok(base)
        }
    }

    #[test]
    fn shown_path_strips_root_slash_and_draft_errors_preserve_their_cause() {
        let new_run = || {
            Run::new(
                Snapshot {
                    db: VlieDatabase::default(),
                    root: "/".into(),
                    analysis: Arc::new(StagedReadAnalysis),
                    scripts: vlie_script_api::packaged_scripts(Vec::new),
                },
                vlie_extension_starlark::Stability::Experimental,
                Limits::default(),
                false,
                None,
                None,
            )
        };
        let run = new_run();
        assert_eq!(run.shown_path("/src/A.java"), "src/A.java");
        assert_eq!(run.shown_path("relative.java"), "relative.java");
        let _ = run.refuse_overlay(OverlayError::Cancelled);
        assert!(matches!(run.stop_reason(), Some(Stop::Cancelled)));
        let changed = new_run();
        let _ = changed.refuse_overlay(OverlayError::Changed);
        assert!(matches!(changed.stop_reason(), Some(Stop::Changed)));
    }
}
