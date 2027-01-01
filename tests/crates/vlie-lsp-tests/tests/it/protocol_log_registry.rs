// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::logging::{
    ClientLog, DAEMON_TARGET, Scope, attach, session_is_attached, session_registry_available,
};
use vlie_lsp_protocol::window_log::SharedTrace;

/// A session that traces nothing is never sent an event, so it leaves
/// the log when its state drops, not at a failed send.
#[test]
fn a_session_leaves_the_log_when_it_ends() {
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let trace = SharedTrace::default();
    let guard = attach(client, trace.clone());
    assert!(session_is_attached(&trace));
    drop(guard);
    assert!(!session_is_attached(&trace));
}

/// A session's stderr that keeps what it is sent.
#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl io::Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn fallback_stderr_does_not_hold_the_session_registry() {
    use tracing_subscriber::layer::SubscriberExt;

    struct CheckRegistry;
    impl io::Write for CheckRegistry {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            assert!(session_registry_available(std::time::Duration::from_secs(
                5
            )));
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let _entered = Scope::new(CheckRegistry).context().enter();
    let client = Client::closed(Arc::new(CapabilityFilter::new()));
    let _attached = attach(client, SharedTrace::default());
    let subscriber = tracing_subscriber::registry().with(ClientLog);
    tracing::subscriber::with_default(subscriber, || {
        tracing::warn!("fallback");
    });
}

/// REQ-9956: with two sessions in one process, an event of one session's
/// thread is sent to that session, and written to its stderr when it has
/// gone. An event of the daemon is sent to neither.
#[test]
fn an_event_reaches_only_the_session_of_its_thread() {
    use tracing_subscriber::layer::SubscriberExt;

    let session = |sink: &Sink| {
        let scope = Scope::new(sink.clone());
        let trace = SharedTrace::default();
        let entered = scope.context().enter();
        // A closed client takes no event, so one sent to it ends its
        // session's place in the log.
        let client = Client::closed(Arc::new(CapabilityFilter::new()));
        let guard = attach(client, trace.clone());
        drop(entered);
        (scope, trace, guard)
    };
    let (one_stderr, other_stderr) = (Sink::default(), Sink::default());
    let (one, one_trace, _one) = session(&one_stderr);
    let (_, other_trace, _other) = session(&other_stderr);

    let subscriber = tracing_subscriber::registry().with(ClientLog);
    tracing::subscriber::with_default(subscriber, || {
        let _entered = one.context().enter();
        tracing::warn!(target: DAEMON_TARGET, "a client connected");
        assert!(
            session_is_attached(&one_trace),
            "the daemon's event was sent"
        );
        tracing::warn!("a session's own");
    });
    assert!(!session_is_attached(&one_trace), "the event wasn't sent");
    assert!(
        session_is_attached(&other_trace),
        "another session's event was sent"
    );
    assert_eq!(*one_stderr.0.lock(), b"WARN a session's own\n");
    assert!(other_stderr.0.lock().is_empty());
}
