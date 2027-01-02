// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::sync::Arc;
    use parking_lot::Mutex;
    use tracing::field::{Field, Visit};
    use tracing_subscriber::{Layer, layer::SubscriberExt};

    use starlark::environment::Module;
    use starlark::values::list::AllocList;
    use vlie_salsa::VlieDatabase;

    use vlie_script::render::render;
    use vlie_script_execution::Limits;
    use vlie_script_execution::run::Run;
    use vlie_script_execution::snapshot::Snapshot;
    use vlie_test_mocks::MemoryScriptAnalysis;

    #[derive(Default)]
    struct Measurement {
        rendered_chars: Option<u64>,
        string_scans: Option<u64>,
    }

    impl Visit for Measurement {
        fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}

        fn record_u64(&mut self, field: &Field, value: u64) {
            match field.name() {
                "rendered_chars" => self.rendered_chars = Some(value),
                "string_scans" => self.string_scans = Some(value),
                _ => {}
            }
        }
    }

    struct Capture(Arc<Mutex<Measurement>>);

    impl<S: tracing::Subscriber> Layer<S> for Capture {
        fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
            if event.metadata().target() == "vlie_script::render" {
                event.record(&mut *self.0.lock());
            }
        }
    }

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
            let metrics = Arc::new(Mutex::new(Measurement::default()));
            let subscriber = tracing_subscriber::registry().with(Capture(Arc::clone(&metrics)));
            let result = tracing::subscriber::with_default(subscriber, || render(&run, heap, list));
            assert!(matches!(
                result,
                Err(vlie_script_execution::ScriptError::ResultSize {
                    chars: 1_000_003_000_001,
                    ..
                })
            ));
            let measured = metrics.lock();
            assert_eq!(measured.rendered_chars, Some(1_000_003_000_001));
            assert_eq!(measured.string_scans, Some(1));
        });
    }
}
