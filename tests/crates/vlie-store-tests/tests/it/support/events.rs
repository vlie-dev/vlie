// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Watches the events a store emits to the log, which are open to every
//! process that runs one.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tracing::field::{Field, Visit};
use tracing::subscriber::DefaultGuard;
use tracing_subscriber::prelude::*;

/// The fields of one event, each as the log shows it.
#[derive(Default)]
pub(crate) struct Fields(Vec<(&'static str, String)>);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push((field.name(), format!("{value:?}")));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push((field.name(), value.to_owned()));
    }
}

impl Fields {
    pub(crate) fn text(&self, name: &str) -> Option<&str> {
        let found = self.0.iter().find(|(field, _)| *field == name);
        found.map(|(_, value)| value.as_str())
    }

    pub(crate) fn number(&self, name: &str) -> Option<u64> {
        self.text(name)?.parse().ok()
    }
}

struct Watch<F> {
    target: &'static str,
    seen: F,
}

impl<S, F> tracing_subscriber::Layer<S> for Watch<F>
where
    S: tracing::Subscriber,
    F: Fn(&Fields) + 'static,
{
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() == self.target {
            let mut fields = Fields::default();
            event.record(&mut fields);
            (self.seen)(&fields);
        }
    }
}

/// Call `seen` for every event of `target` on this thread while the guard
/// lives. It runs where the store emitted the event, so what it does falls
/// between two steps of the store.
pub(crate) fn watch(
    target: &'static str,
    seen: impl Fn(&Fields) + Send + Sync + 'static,
) -> DefaultGuard {
    let subscriber = tracing_subscriber::registry().with(Watch { target, seen });
    tracing::subscriber::set_default(subscriber)
}

/// The latest value of a numeric `field`, `u64::MAX` before the first event.
pub(crate) fn observe(target: &'static str, field: &'static str) -> (DefaultGuard, Arc<AtomicU64>) {
    let latest = Arc::new(AtomicU64::new(u64::MAX));
    let value = Arc::clone(&latest);
    let guard = watch(target, move |fields| {
        if let Some(number) = fields.number(field) {
            value.store(number, Ordering::Relaxed);
        }
    });
    (guard, latest)
}
