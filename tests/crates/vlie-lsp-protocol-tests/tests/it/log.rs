// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the log tests listen with.

use std::io;
use std::process::{Command, Output};
use std::sync::Arc;

use parking_lot::Mutex;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

/// A session's stderr that keeps what it is sent.
#[derive(Clone, Default)]
pub struct Sink(Arc<Mutex<Vec<u8>>>);

impl Sink {
    pub fn text(&self) -> String {
        String::from_utf8(self.0.lock().clone()).unwrap()
    }
}

impl io::Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// An event as a subscriber is given it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heard {
    pub level: tracing::Level,
    pub target: String,
    pub message: String,
    /// The other fields, as `name=value` in their order.
    pub fields: Vec<String>,
}

#[derive(Default)]
struct Fields(String, Vec<String>);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        } else {
            self.1.push(format!("{}={value:?}", field.name()));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_debug(field, &format_args!("{value}"));
    }
}

/// A subscriber's layer that keeps every event.
#[derive(Clone, Default)]
pub struct Events(Arc<Mutex<Vec<Heard>>>);

impl Events {
    /// The events since the last call.
    pub fn take(&self) -> Vec<Heard> {
        std::mem::take(&mut *self.0.lock())
    }
}

impl<S: tracing::Subscriber> Layer<S> for Events {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        self.0.lock().push(Heard {
            level: *event.metadata().level(),
            target: event.metadata().target().to_owned(),
            message: fields.0,
            fields: fields.1,
        });
    }
}

/// The events `work` raises on this thread.
pub fn heard(work: impl FnOnce()) -> Vec<Heard> {
    let events = Events::default();
    tracing::subscriber::with_default(tracing_subscriber::registry().with(events.clone()), work);
    events.take()
}

/// Run `body` in a process of its own, as the test `name` of this binary, because it changes what
/// the process has one of: the panic hook, the global subscriber or the log of no session. The
/// process that runs `body` gets `None`, and its parent what it printed.
pub fn in_own_process(name: &str, body: impl FnOnce()) -> Option<Output> {
    const CHILD: &str = "VLIE_TEST_OWN_PROCESS";
    if std::env::var_os(CHILD).is_some() {
        body();
        return None;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(
        output.status.success()
            && String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
        "{output:?}"
    );
    Some(output)
}
