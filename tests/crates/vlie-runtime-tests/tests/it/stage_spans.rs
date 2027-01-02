// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use parking_lot::Mutex;
use tracing_subscriber::Layer as _;
use tracing_subscriber::layer::SubscriberExt as _;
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

/// What a subscriber reads of a span or an event: its name or message, and its
/// fields in the order they are recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Record {
    name: String,
    fields: Vec<(&'static str, String)>,
}

impl tracing::field::Visit for Record {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.name = format!("{value:?}");
        } else {
            self.fields.push((field.name(), format!("{value:?}")));
        }
    }

    fn record_u64(&mut self, field: &tracing::field::Field, _: u64) {
        self.fields.push((field.name(), "a number".to_owned()));
    }
}

/// Keeps what stages report, of the kinds that it is asked to let through.
#[derive(Clone, Default)]
struct Recorder {
    spans: Arc<Mutex<Vec<Record>>>,
    events: Arc<Mutex<Vec<Record>>>,
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Recorder {
    fn on_new_span(
        &self,
        attributes: &tracing::span::Attributes<'_>,
        _: &tracing::Id,
        _: tracing_subscriber::layer::Context<'_, S>,
    ) {
        let mut record = Record {
            name: attributes.metadata().name().to_owned(),
            ..Record::default()
        };
        attributes.record(&mut record);
        self.spans.lock().push(record);
    }

    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        assert_eq!(event.metadata().target(), TARGET);
        let mut record = Record::default();
        event.record(&mut record);
        self.events.lock().push(record);
    }
}

/// A trace is read by the names of its fields. A stage of a file names no
/// function, and the time is a number.
#[test]
fn a_stage_reports_what_it_ran_for_and_how_long() {
    for function in [None, Some("main")] {
        let recorder = Recorder::default();
        let subscriber = tracing_subscriber::registry().with(recorder.clone());
        tracing::subscriber::with_default(subscriber, || {
            let identity = || ("Test.java", function.map(str::to_owned));
            let span = stage_span("parse", "full_cst", identity);
            assert!(span.is_some());
            assert!(recorder.events.lock().is_empty(), "still running");
        });
        let mut fields = vec![
            ("stage", "\"parse\"".to_owned()),
            ("query", "\"full_cst\"".to_owned()),
            ("file", "\"Test.java\"".to_owned()),
        ];
        fields.extend(function.map(|name| ("function", format!("{name:?}"))));
        let started = Record {
            name: "analysis_stage".to_owned(),
            fields: fields.clone(),
        };
        assert_eq!(*recorder.spans.lock(), [started]);
        fields.push(("elapsed_ns", "a number".to_owned()));
        let completed = Record {
            name: "analysis stage completed".to_owned(),
            fields,
        };
        assert_eq!(*recorder.events.lock(), [completed]);
    }
}

/// A subscriber that hears events and no spans gets no stage: without the span
/// nothing would say where its completion belongs.
#[test]
fn a_subscriber_without_spans_gets_no_stage() {
    let recorder = Recorder::default();
    let events_only = tracing_subscriber::filter::filter_fn(|metadata| !metadata.is_span());
    let subscriber = tracing_subscriber::registry().with(recorder.clone().with_filter(events_only));
    tracing::subscriber::with_default(subscriber, || {
        assert!(stage_span("parse", "full_cst", || ("Test.java", None)).is_none());
    });
    assert!(recorder.events.lock().is_empty());
}

/// Other targets and levels don't turn stages on.
#[test]
fn a_stage_is_reported_at_the_debug_level_of_its_target() {
    for (filter, enabled) in [
        ("vlie_analysis::stage=debug", true),
        ("trace", true),
        ("vlie_analysis::stage=info", false),
        ("debug,vlie_analysis::stage=off", false),
        ("vlie_runtime=trace", false),
    ] {
        let targets: tracing_subscriber::filter::Targets = filter.parse().unwrap();
        let subscriber = tracing_subscriber::registry().with(targets);
        tracing::subscriber::with_default(subscriber, || {
            let span = stage_span("parse", "full_cst", || ("Test.java", None));
            assert_eq!(span.is_some(), enabled, "{filter}");
        });
    }
}

/// An unwound stage has no result, so its time is no measurement.
#[test]
fn unwinding_closes_the_stage_without_a_completion() {
    let recorder = Recorder::default();
    let completed = || recorder.events.lock().len();
    let subscriber = tracing_subscriber::registry().with(recorder.clone());
    tracing::subscriber::with_default(subscriber, || {
        let parent = tracing::debug_span!("parent");
        let _entered = parent.enter();
        let failed = catch_unwind(AssertUnwindSafe(|| {
            let span = stage_span("parse", "test", || ("Test.java", None));
            assert!(span.is_some());
            assert_ne!(tracing::Span::current().id(), parent.id());
            panic!("cancelled");
        }));
        assert!(failed.is_err());
        assert_eq!(tracing::Span::current().id(), parent.id());
        assert_eq!(completed(), 0);
        let span = stage_span("parse", "test", || ("Test.java", None));
        assert!(span.is_some());
        drop(span);
        assert_eq!(completed(), 1);
    });
}
