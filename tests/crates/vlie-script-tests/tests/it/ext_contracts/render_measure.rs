// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::Arc;

    use starlark::environment::Module;
    use starlark::values::list::AllocList;
    use vlie_salsa::VlieDatabase;

    use vlie_script::render::render;
    use vlie_script_execution::Limits;
    use vlie_script_execution::run::Run;
    use vlie_script_execution::snapshot::Snapshot;
    use vlie_test_mocks::MemoryScriptAnalysis;

    #[test]
    fn shared_string_payload_is_scanned_once_with_exact_size() {
        let run = Run::new(
            Snapshot {
                db: VlieDatabase::default(),
                root: "/w".into(),
                analysis: Arc::new(MemoryScriptAnalysis::default()),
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
            let result = render(&run, heap, list);
            assert!(matches!(
                result,
                Err(vlie_script_execution::ScriptError::ResultSize {
                    chars: 1_000_003_000_001,
                    ..
                })
            ));
        });
    }
}
