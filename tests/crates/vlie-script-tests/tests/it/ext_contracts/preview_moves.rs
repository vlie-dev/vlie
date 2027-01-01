// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::Arc;

    use vlie_core::FileId;
    use vlie_salsa::VlieDatabase;

    use vlie_script::workspace::collect_preview_moves;
    use vlie_script_execution::Limits;
    use vlie_script_execution::run::Run;
    use vlie_script_execution::snapshot::{Analysis, CodeActionMode, Snapshot};

    struct EmptyAnalysis;
    impl Analysis for EmptyAnalysis {
        fn diagnostics(
            &self,
            _: &VlieDatabase,
            _: &[FileId],
            _: CodeActionMode,
        ) -> Option<Vec<serde_json::Value>> {
            Some(Vec::new())
        }
    }

    #[test]
    fn collect_preview_moves_errors_on_missing_file() {
        let db = VlieDatabase::default();
        let run = Run::new(
            Snapshot {
                db: db.clone(),
                root: "/w".into(),
                analysis: Arc::new(EmptyAnalysis),
                scripts: vlie_script_api::packaged_scripts(Vec::new),
            },
            vlie_extension_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        );
        let err = collect_preview_moves(&run, &db, &[(FileId::new(99), "New.java".to_owned())])
            .unwrap_err();
        assert_eq!(err, "the file is gone");
    }
}
