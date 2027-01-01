// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Observes the same storage operation events available to a running process.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use tracing::field::{Field, Visit};
use tracing_subscriber::prelude::*;

struct Counter {
    target: &'static str,
    field: &'static str,
    value: Arc<AtomicU64>,
}

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Counter {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != self.target {
            return;
        }
        struct Record<'a>(&'a Counter);
        impl Visit for Record<'_> {
            fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
            fn record_u64(&mut self, field: &Field, value: u64) {
                if field.name() == self.0.field {
                    self.0.value.store(value, Ordering::Relaxed);
                }
            }
        }
        event.record(&mut Record(self));
    }
}

pub(crate) fn observe(
    target: &'static str,
    field: &'static str,
) -> (tracing::subscriber::DefaultGuard, Arc<AtomicU64>) {
    let value = Arc::new(AtomicU64::new(u64::MAX));
    let subscriber = tracing_subscriber::registry().with(Counter {
        target,
        field,
        value: Arc::clone(&value),
    });
    (tracing::subscriber::set_default(subscriber), value)
}
