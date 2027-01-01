// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::Arc;

    use starlark::environment::Module;
    use starlark::values::list::AllocList;
    use vlie_core::FileId;
    use vlie_salsa::VlieDatabase;

    use vlie_script::render::render_measured;
    use vlie_script_execution::Limits;
    use vlie_script_execution::run::Run;
    use vlie_script_execution::snapshot::{Analysis, CodeActionMode, Snapshot};

    struct Noop;
    impl Analysis for Noop {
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
    fn shared_string_payload_is_scanned_once_with_exact_size() {
        let run = Run::new(
            Snapshot {
                db: VlieDatabase::default(),
                root: "/w".into(),
                analysis: Arc::new(Noop),
                scripts: vlie_script_api::packaged_scripts(Vec::new),
            },
            vlie_extension_starlark::Stability::Experimental,
            Limits::default(),
            false,
            None,
            None,
        );
        Module::with_temp_heap(|module| {
            let heap = module.heap();
            let big = heap.alloc("x".repeat(1_000_000));
            let list = heap.alloc(AllocList(vec![big; 1_000_000]));
            let (result, metrics) = render_measured(&run, heap, list);
            assert!(matches!(
                result,
                Err(vlie_script_execution::ScriptError::ResultSize {
                    chars: 1_000_003_000_001,
                    ..
                })
            ));
            assert_eq!(metrics.chars, 1_000_003_000_001);
            assert_eq!(metrics.string_scans, 1);
        });
    }
}
