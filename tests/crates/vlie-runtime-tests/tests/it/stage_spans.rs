// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_runtime::stage_spans::{TARGET, stage_span};

#[test]
fn disabled_stage_does_not_extract_identity_or_start_timer() {
    tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), || {
        let span = stage_span("parse", "test", || {
            panic!("identity extracted while disabled")
        });
        assert!(span.is_none());
    });
}

#[test]
fn completion_records_numeric_elapsed_nanoseconds() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use tracing::field::{Field, Visit};
    use tracing_subscriber::layer::SubscriberExt;

    struct Elapsed(bool);
    impl Visit for Elapsed {
        fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}

        fn record_u64(&mut self, field: &Field, _: u64) {
            if field.name() == "elapsed_ns" {
                self.0 = true;
            }
        }
    }
    struct Completion(Arc<AtomicBool>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Completion {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == TARGET {
                let mut elapsed = Elapsed(false);
                event.record(&mut elapsed);
                self.0.store(elapsed.0, Ordering::Relaxed);
            }
        }
    }
    let numeric = Arc::new(AtomicBool::new(false));
    let subscriber = tracing_subscriber::registry().with(Completion(Arc::clone(&numeric)));
    tracing::subscriber::with_default(subscriber, || {
        let span = stage_span("parse", "test", || ("Test.java", None));
        assert!(span.is_some());
        drop(span);
    });
    assert!(numeric.load(Ordering::Relaxed));
}

#[test]
fn unwinding_closes_the_stage_without_a_completion() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tracing_subscriber::layer::SubscriberExt;

    struct Completions(Arc<AtomicUsize>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Completions {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            if event.metadata().target() == TARGET {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    let count = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(Completions(Arc::clone(&count)));
    tracing::subscriber::with_default(subscriber, || {
        let parent = tracing::debug_span!("parent");
        let _entered = parent.enter();
        let failed = std::panic::catch_unwind(|| {
            let span = stage_span("parse", "test", || ("Test.java", None));
            assert!(span.is_some());
            panic!("cancelled");
        });
        assert!(failed.is_err());
        assert_eq!(tracing::Span::current().id(), parent.id());
        assert_eq!(count.load(Ordering::Relaxed), 0);
        let span = stage_span("parse", "test", || ("Test.java", None));
        assert!(span.is_some());
        drop(span);
        assert_eq!(count.load(Ordering::Relaxed), 1);
    });
}
