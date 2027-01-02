// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::time::Duration;

use gen_lsp_types::MessageType;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tracing_subscriber::filter::dynamic_filter_fn;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::logging::{
    Attached, ClientLog, DAEMON_TARGET, RECORD_TARGET, Scope, attach, enable_json_fallback,
    is_unscoped_panic, log_panics, sent_typed,
};
use vlie_lsp_protocol::window_log::{CLIENT_LOG_TARGET, SharedTrace, Trace, send_log};

use crate::log::{Events, Sink, heard, in_own_process};
use crate::peer::Peer;

/// The target of a panic's event (SPC-0264).
const PANIC_TARGET: &str = "vlie_lsp::panic";

/// A session in the log, in a scope of its own, because the sessions of a process are one list that
/// every test of this process shares.
struct Session {
    peer: Peer,
    trace: SharedTrace,
    stderr: Sink,
    scope: Scope,
    attached: Option<Attached>,
}

impl Session {
    fn start(level: Trace) -> Self {
        let stderr = Sink::default();
        let scope = Scope::new(stderr.clone());
        let peer = Peer::start();
        let trace = SharedTrace::default();
        trace.set(level);
        let attached = {
            let _entered = scope.context().enter();
            attach(peer.client.clone(), trace.clone())
        };
        Self {
            peer,
            trace,
            stderr,
            scope,
            attached: Some(attached),
        }
    }

    /// The method and the parameters of each message the client has since the last call.
    fn received(&mut self) -> Vec<(String, Value)> {
        self.peer
            .received()
            .into_iter()
            .map(|mut message| {
                let method = message["method"].as_str().unwrap().to_owned();
                (method, message["params"].take())
            })
            .collect()
    }

    /// Does `work` for this session, with a log as the server's.
    fn log(&self, work: impl FnOnce()) {
        let _entered = self.scope.context().enter();
        with_client_log(work);
    }

    /// Whether the session still takes the warnings of its threads.
    fn is_attached(&self) -> bool {
        let _entered = self.scope.context().enter();
        let typed = Arc::new(Mutex::new(Vec::new()));
        let asked = typed.clone();
        let ask = dynamic_filter_fn(move |metadata, _| {
            asked.lock().push(sent_typed(metadata));
            true
        });
        let subscriber = tracing_subscriber::registry().with(Events::default().with_filter(ask));
        tracing::subscriber::with_default(subscriber, || tracing::warn!("asks"));
        let typed = typed.lock();
        *typed.last().unwrap()
    }
}

fn with_client_log(work: impl FnOnce()) {
    tracing::subscriber::with_default(tracing_subscriber::registry().with(ClientLog), work);
}

fn closed() -> Client {
    Client::closed(Arc::new(CapabilityFilter::new()))
}

/// REQ-0932, REQ-9821, REQ-9956: a warning or an error is sent typed whatever the trace level says,
/// a lower event and a panic as a trace at the client's level, and what would be sent twice or is
/// no session's affair not at all.
#[test]
fn an_event_is_sent_as_its_level_and_target_say() {
    enum Sent {
        Typed(i64, &'static str),
        Traced(&'static str, &'static str),
        Nothing,
    }
    use Sent::{Nothing, Traced, Typed};
    let events: [(&str, fn(), Sent); 11] = [
        (
            "error",
            || tracing::error!(target: "test::log", code = 3, "broke"),
            Typed(1, "broke code=3"),
        ),
        (
            "warning",
            || tracing::warn!(target: "test::log", name = "n", why = ?"q", "odd"),
            Typed(2, "odd name=n why=\"q\""),
        ),
        (
            "info",
            || tracing::info!(target: "test::log", message = "note", count = 3, name = "n"),
            Traced("INFO note", "test::log count=3 name=n"),
        ),
        (
            "trace",
            || tracing::trace!(target: "test::log", "detail"),
            Traced("TRACE detail", "test::log"),
        ),
        (
            "panic",
            || tracing::error!(target: PANIC_TARGET, "thread panicked"),
            Traced("ERROR thread panicked", PANIC_TARGET),
        ),
        (
            "already sent",
            || tracing::error!(target: CLIENT_LOG_TARGET, "text"),
            Nothing,
        ),
        (
            "daemon",
            || tracing::error!(target: DAEMON_TARGET, "text"),
            Nothing,
        ),
        (
            "record",
            || tracing::error!(target: RECORD_TARGET, "text"),
            Nothing,
        ),
        (
            "wire",
            || tracing::error!(target: "vlie_lsp::wire", "text"),
            Nothing,
        ),
        (
            "transport",
            || tracing::error!(target: "async_lsp::concurrency", "text"),
            Nothing,
        ),
        (
            "near miss of a target",
            || tracing::warn!(target: "vlied::daemonize", "text"),
            Typed(2, "text"),
        ),
    ];
    let mut session = Session::start(Trace::Off);
    for level in [Trace::Off, Trace::Messages, Trace::Verbose] {
        // The level in force when the event is raised counts.
        session.trace.set(level);
        for (name, raise, sent) in &events {
            session.log(raise);
            let expected = match sent {
                Typed(kind, message) => Some((
                    "window/logMessage",
                    json!({"type": kind, "message": message}),
                )),
                Traced(message, verbose) => match level {
                    Trace::Off => None,
                    Trace::Messages => Some(("$/logTrace", json!({"message": message}))),
                    Trace::Verbose => Some((
                        "$/logTrace",
                        json!({"message": message, "verbose": verbose}),
                    )),
                },
                Nothing => None,
            };
            let expected: Vec<_> = expected
                .into_iter()
                .map(|(method, params)| (method.to_owned(), params))
                .collect();
            assert_eq!(session.received(), expected, "{name} at {level:?}");
        }
    }
    assert_eq!(session.stderr.text(), "");
}

/// REQ-9956: with two sessions in one process, an event of one session's thread is sent to that
/// session alone. An event raised for no session is sent to none of them.
#[test]
fn an_event_reaches_only_the_session_of_its_thread() {
    let mut one = Session::start(Trace::Messages);
    let mut other = Session::start(Trace::Messages);
    one.log(|| {
        tracing::warn!("one's warning");
        tracing::info!("one's note");
    });
    with_client_log(|| {
        tracing::warn!("no session's warning");
        tracing::info!("no session's note");
    });
    assert_eq!(
        one.received(),
        [
            (
                "window/logMessage".to_owned(),
                json!({"type": 2, "message": "one's warning"})
            ),
            (
                "$/logTrace".to_owned(),
                json!({"message": "INFO one's note"})
            ),
        ]
    );
    assert!(other.received().is_empty());
    assert_eq!(one.stderr.text() + &other.stderr.text(), "");
}

/// A session leaves the log when its state drops, whether or not it was ever sent an event, and
/// leaves the others in it.
#[test]
fn a_session_leaves_the_log_when_it_ends() {
    let mut one = Session::start(Trace::Off);
    let other = Session::start(Trace::Off);
    assert!(one.is_attached() && other.is_attached());
    one.attached = None;
    assert!(!one.is_attached());
    assert!(other.is_attached());
    one.log(|| tracing::error!("too late"));
    assert!(one.received().is_empty());
    // The process's own log has an event that is sent to no session.
    assert_eq!(one.stderr.text(), "");
}

/// REQ-0932: a typed event its client can no longer take is written to the session's stderr, which
/// left it out before. The session then leaves the log, so the next event is no longer kept from
/// stderr.
#[test]
fn a_session_whose_client_has_gone_leaves_the_log() {
    let session = Session::start(Trace::Off);
    session.peer.client.link().close();
    session.log(|| {
        tracing::warn!(target: DAEMON_TARGET, "a client connected");
        tracing::info!("not traced");
    });
    assert!(session.is_attached(), "nothing was sent yet");
    session.log(|| tracing::warn!(code = 3, "lost"));
    assert!(!session.is_attached());
    session.log(|| tracing::warn!("later"));
    assert_eq!(session.stderr.text(), "WARN lost code=3\n");
}

/// A trace that can't be sent is in the process's log already, so it isn't written again. The
/// session leaves the log all the same.
#[test]
fn a_lost_trace_is_not_written_to_stderr() {
    let session = Session::start(Trace::Messages);
    session.peer.client.link().close();
    session.log(|| tracing::info!("lost"));
    assert!(!session.is_attached());
    assert_eq!(session.stderr.text(), "");
}

/// While one client of a scope takes an event, it isn't lost, and only the client that is gone
/// leaves the log.
#[test]
fn one_client_that_is_gone_leaves_the_other() {
    for (level, raise) in [
        (Trace::Off, (|| tracing::error!("text")) as fn()),
        (Trace::Messages, || tracing::info!("text")),
    ] {
        let mut session = Session::start(level);
        let _gone = {
            let _entered = session.scope.context().enter();
            let trace = SharedTrace::default();
            trace.set(level);
            attach(closed(), trace)
        };
        session.log(raise);
        session.log(raise);
        assert_eq!(session.received().len(), 2, "{level:?}");
        assert_eq!(session.stderr.text(), "", "{level:?}");
        assert!(session.is_attached(), "{level:?}");
    }
}

/// REQ-0932: a warning or an error goes to the attached client typed,
/// so stderr leaves it out, and stderr carries it without a session;
/// a panic and a lower level always go to stderr. One subscriber sees
/// each transition, so the filter isn't cached per call site.
#[test]
fn a_typed_event_is_written_to_stderr_only_without_a_session() {
    // Other tests may have attached language servers in this process.
    // Exercise the same attach/detach transitions in a unique scope.
    let _entered = Scope::new(io::sink()).context().enter();
    let lines = Events::default();
    let stderr = lines
        .clone()
        .with_filter(dynamic_filter_fn(|metadata, _| !sent_typed(metadata)));
    let subscriber = tracing_subscriber::registry().with(stderr);
    tracing::subscriber::with_default(subscriber, || {
        let emit = || {
            tracing::warn!(target: CLIENT_LOG_TARGET, "window");
            tracing::info!(target: CLIENT_LOG_TARGET, "window note");
            tracing::warn!("routine");
            tracing::error!("failure");
            tracing::error!(target: PANIC_TARGET, "panic");
            tracing::error!(target: DAEMON_TARGET, "daemon");
            tracing::error!(target: RECORD_TARGET, "record");
            tracing::error!(target: "vlie_lsp::wire", "wire");
            tracing::error!(target: "async_lsp", "transport");
            tracing::info!("note");
            let lines: Vec<_> = lines.take().into_iter().map(|line| line.message).collect();
            lines
        };
        let sent = ["window", "window note", "routine", "failure"];
        let kept = ["panic", "daemon", "record", "wire", "transport", "note"];
        let all = [&sent[..], &kept].concat();
        assert_eq!(emit(), all);
        let guard = attach(closed(), SharedTrace::default());
        assert_eq!(emit(), kept);
        drop(guard);
        assert_eq!(emit(), all);
    });
}

/// A daemon's log leaves out the text of a panic that is no session's. A session's own, and another
/// event, keep theirs.
#[test]
fn a_panic_of_no_session_is_told_apart() {
    struct Asks(Arc<Mutex<Vec<bool>>>);
    impl<S: tracing::Subscriber> Layer<S> for Asks {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            self.0.lock().push(is_unscoped_panic(event.metadata()));
        }
    }
    let answers = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::registry().with(Asks(answers.clone()));
    tracing::subscriber::with_default(subscriber, || {
        let raise = || {
            tracing::error!(target: PANIC_TARGET, "text");
            tracing::error!("text");
        };
        raise();
        let _entered = Scope::new(io::sink()).context().enter();
        raise();
    });
    assert_eq!(*answers.lock(), [true, false, false, false]);
}

/// A stderr that blocks holds up its own session alone: while it is written, another session can
/// enter the log and leave it.
#[test]
fn fallback_stderr_does_not_hold_the_session_registry() {
    struct Enters(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl io::Write for Enters {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let entered = self.0.clone();
            std::thread::spawn(move || {
                let _scope = Scope::new(io::sink()).context().enter();
                drop(attach(closed(), SharedTrace::default()));
                entered.send(()).unwrap();
            });
            self.1
                .recv_timeout(Duration::from_secs(30))
                .map_err(io::Error::other)?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Counts the lines that got through.
    struct Counts(Enters, Arc<Mutex<usize>>);
    impl io::Write for Counts {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let written = self.0.write(bytes)?;
            *self.1.lock() += 1;
            Ok(written)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let (entered, enters) = mpsc::channel();
    let lines = Arc::new(Mutex::new(0));
    let stderr = Counts(Enters(entered, enters), lines.clone());
    let _entered = Scope::new(stderr).context().enter();
    let _attached = attach(closed(), SharedTrace::default());
    with_client_log(|| tracing::warn!("fallback"));
    assert_eq!(*lines.lock(), 1);
}

/// An event that sending an event raises is dropped, because it would be sent again without end.
#[test]
fn an_event_raised_while_one_is_sent_is_dropped() {
    let name = "logging::an_event_raised_while_one_is_sent_is_dropped";
    // `tracing` itself holds such an event back from a thread's own subscriber, and only from that.
    in_own_process(name, || {
        struct Logs(Sink);
        impl io::Write for Logs {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                tracing::warn!("raised by the stderr");
                self.0.write(bytes)
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let subscriber = tracing_subscriber::registry().with(ClientLog);
        tracing::subscriber::set_global_default(subscriber).unwrap();
        let stderr = Sink::default();
        let _entered = Scope::new(Logs(stderr.clone())).context().enter();
        for text in ["first", "second"] {
            let _attached = attach(closed(), SharedTrace::default());
            tracing::warn!("{text}");
        }
        assert_eq!(stderr.text(), "WARN first\nWARN second\n");
    });
}

/// A process that logs JSON writes the events its clients can't take as JSON too, with the level
/// and the target a reader filters by. A session's own stderr keeps its plain lines.
#[test]
fn failed_client_deliveries_use_json_stderr() {
    let name = "logging::failed_client_deliveries_use_json_stderr";
    let output = in_own_process(name, || {
        enable_json_fallback();
        let client = closed();
        let _guard = attach(client.clone(), SharedTrace::default());
        with_client_log(|| {
            tracing::warn!(target: "test::delivery", "routine warning");
            for kind in [
                MessageType::Error,
                MessageType::Warning,
                MessageType::Info,
                MessageType::Log,
                MessageType::Debug,
            ] {
                send_log(&client, kind, "window failure");
            }
            let sink = Sink::default();
            let _entered = Scope::new(sink.clone()).context().enter();
            let _guard = attach(client.clone(), SharedTrace::default());
            tracing::warn!("scoped warning");
            assert_eq!(sink.text(), "WARN scoped warning\n");
        });
    });
    let Some(output) = output else {
        return;
    };
    let stderr = String::from_utf8(output.stderr).unwrap();
    let mut records: Vec<Value> = stderr
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    assert_eq!(
        records.remove(0),
        json!({
            "level": "WARN", "target": "test::delivery",
            "fields": {"message": "routine warning"}
        })
    );
    let levels: Vec<_> = records.iter().map(|record| &record["level"]).collect();
    assert_eq!(levels, ["ERROR", "WARN", "INFO", "INFO", "DEBUG"]);
    for record in &records {
        assert_eq!(record["target"], CLIENT_LOG_TARGET);
        let message = record["fields"]["message"].as_str().unwrap();
        assert!(message.contains("window failure"), "{message}");
    }
}

/// REQ-9956: two sessions analyze at once, each on a pool, and both find a
/// broken archive. A worker of each pool raises the warning, and it goes to
/// the session the pool works for, once.
#[test]
fn a_warning_of_an_analysis_worker_is_its_sessions() {
    // Pool threads only have the global subscriber, which would hear
    // every other test of this process.
    let name = "logging::a_warning_of_an_analysis_worker_is_its_sessions";
    in_own_process(name, two_sessions_analyze);
}

fn two_sessions_analyze() {
    /// The threads that raised a warning.
    struct Threads(Arc<Mutex<Vec<String>>>);
    impl<S: tracing::Subscriber> Layer<S> for Threads {
        fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
            if *event.metadata().level() == tracing::Level::WARN {
                let thread = std::thread::current();
                self.0.lock().push(thread.name().unwrap_or("").to_owned());
            }
        }
    }

    let threads = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::registry()
        .with(ClientLog)
        .with(Threads(Arc::clone(&threads)));
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let together = Barrier::new(2);
    let session = |archive: &std::path::Path| {
        let stderr = Sink::default();
        let _entered = Scope::new(stderr.clone()).context().enter();
        // Its client is closed, so what it is sent goes to its stderr.
        let _attached = attach(closed(), SharedTrace::default());
        let mut db = vlie_salsa::TestDb::new();
        let units = ["A", "B", "C", "D"].map(|name| {
            let text = format!("import lib.Thing; class {name} {{ Thing thing; }}");
            db.add_java(&text).0
        });
        db.seal_workspace();
        let entry = vlie_salsa::JarEntry::new(archive.to_owned(), [0; 16]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([entry]));
        db.db_mut().set_classpath(classpath);
        together.wait();
        let analyzed = vlie_analysis::diagnostics_for(
            db.db(),
            &units,
            &vlie_analysis::Schedule::Given,
            vlie_analysis::Jobs::pool(2),
        );
        assert_eq!(analyzed.unwrap().len(), units.len());
        stderr.text()
    };
    let dir = tempfile::tempdir().unwrap();
    let archives = ["one.jar", "other.jar"].map(|name| dir.path().join(name));
    for archive in &archives {
        std::fs::write(archive, "no archive").unwrap();
    }
    let heard = std::thread::scope(|scope| {
        archives
            .each_ref()
            .map(|archive| scope.spawn(|| session(archive)))
            .map(|session| session.join().unwrap())
    });
    for (heard, archive) in heard.iter().zip(&archives) {
        assert_eq!(heard.lines().count(), 1, "{heard}");
        let expected = format!("WARN failed to index {}: ", archive.display());
        assert!(heard.starts_with(&expected), "{heard}");
    }
    let threads = threads.lock();
    assert_eq!(threads.len(), 2, "{threads:?}");
    for thread in threads.iter() {
        assert!(thread.starts_with("vlie-analysis-"), "{threads:?}");
    }
}

/// REQ-8311: a panic is logged once, with its message, its thread and its
/// location, as it starts, and a Salsa cancellation unwinding through a
/// query isn't logged as a panic.
#[test]
fn a_panic_is_logged_once_with_its_message_and_location() {
    // A second call installs no second hook.
    log_panics();
    log_panics();
    let mut line = 0;
    let events = heard(|| {
        line = line!() + 1;
        let _ = std::panic::catch_unwind(|| panic!("a query broke"));
        let _ = std::panic::catch_unwind(|| std::panic::panic_any(salsa::Cancelled::PendingWrite));
        let _ = std::panic::catch_unwind(|| {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        });
        let _ = std::panic::catch_unwind(|| panic!("number {line}"));
    });
    assert_eq!(events.len(), 2, "{events:?}");
    let first = &events[0];
    assert_eq!(
        (first.level, &*first.target),
        (tracing::Level::ERROR, PANIC_TARGET)
    );
    let thread = std::thread::current();
    let start = format!(
        "thread '{}' panicked at {}:{line}:",
        thread.name().unwrap(),
        file!()
    );
    assert!(first.message.starts_with(&start), "{first:?}");
    assert!(first.message.ends_with(": a query broke"), "{first:?}");
    assert!(events[1].message.ends_with(&format!(": number {line}")));
}

/// Without a subscriber for the whole process the panic is printed by the hook that was there
/// before, and with one it isn't, because the log has it.
#[test]
fn a_panic_is_printed_only_without_a_log() {
    let name = "logging::a_panic_is_printed_only_without_a_log";
    let output = in_own_process(name, || {
        log_panics();
        let _ = std::panic::catch_unwind(|| panic!("without a log"));
        tracing::subscriber::set_global_default(tracing_subscriber::registry()).unwrap();
        let _ = std::panic::catch_unwind(|| panic!("with a log"));
    });
    if let Some(output) = output {
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert!(stderr.contains("without a log"), "{stderr}");
        assert!(!stderr.contains("with a log"), "{stderr}");
    }
}
