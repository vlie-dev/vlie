// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::sync::Arc;
use gen_lsp_types::MessageType;
use parking_lot::Mutex;
use tracing::field::{Field, Visit};
use tracing_subscriber::layer;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::logging::{
    ClientLog, Scope, attach, enable_json_fallback, log_panics, sent_typed,
};
use vlie_lsp_protocol::window_log::{CLIENT_LOG_TARGET, SharedTrace, send_log};

/// The message field of a captured event.
#[derive(Default)]
struct Message(String);

impl Visit for Message {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.0.push_str(value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            use std::fmt::Write as _;
            let _ = write!(self.0, "{value:?}");
        }
    }
}

/// The messages of the events a subscriber is given.
struct Collect(Arc<Mutex<Vec<String>>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Collect {
    fn on_event(&self, event: &tracing::Event<'_>, _: layer::Context<'_, S>) {
        let mut fields = Message::default();
        event.record(&mut fields);
        self.0.lock().push(fields.0);
    }
}

/// REQ-0932: a warning or an error goes to the attached client typed,
/// so stderr leaves it out, and stderr carries it without a session;
/// a panic and a lower level always go to stderr. One subscriber sees
/// each transition, so the filter isn't cached per call site.
#[test]
fn a_typed_event_is_written_to_stderr_only_without_a_session() {
    use tracing_subscriber::Layer as _;
    use tracing_subscriber::layer::SubscriberExt;

    // Other tests may have attached language servers in this process.
    // Exercise the same attach/detach transitions in a unique scope.
    let _entered = Scope::new(io::sink()).context().enter();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let stderr = Collect(lines.clone()).with_filter(
        tracing_subscriber::filter::dynamic_filter_fn(|metadata, _| !sent_typed(metadata)),
    );
    let subscriber = tracing_subscriber::registry().with(stderr);
    tracing::subscriber::with_default(subscriber, || {
        let emit = || {
            lines.lock().clear();
            tracing::warn!(target: CLIENT_LOG_TARGET, "window");
            tracing::warn!("routine");
            tracing::error!("failure");
            tracing::error!(target: "vlie_lsp::panic", "panic");
            tracing::info!("note");
            lines.lock().clone()
        };
        assert_eq!(emit(), ["window", "routine", "failure", "panic", "note"]);
        let client = Client::closed(Arc::new(CapabilityFilter::new()));
        let guard = attach(client, SharedTrace::default());
        assert_eq!(emit(), ["panic", "note"]);
        drop(guard);
        assert_eq!(emit(), ["window", "routine", "failure", "panic", "note"]);
    });
}

#[test]
fn failed_client_deliveries_use_json_stderr() {
    const CHILD: &str = "VLIE_TEST_JSON_FALLBACK";
    if std::env::var_os(CHILD).is_some() {
        use tracing_subscriber::layer::SubscriberExt;
        enable_json_fallback();
        let client = Client::closed(Arc::new(CapabilityFilter::new()));
        let _guard = attach(client.clone(), SharedTrace::default());
        let subscriber = tracing_subscriber::registry().with(ClientLog);
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "test::delivery", "routine warning");
            send_log(&client, MessageType::Error, "window failure");
            let sink = Sink::default();
            let _entered = Scope::new(sink.clone()).context().enter();
            let _guard = attach(client.clone(), SharedTrace::default());
            tracing::warn!("scoped warning");
            assert_eq!(*sink.0.lock(), b"WARN scoped warning\n");
        });
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "protocol_logging::failed_client_deliveries_use_json_stderr",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
            "{output:?}"
        );
    let stderr = String::from_utf8(output.stderr).unwrap();
    let records: Vec<serde_json::Value> = stderr
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    assert_eq!(records.len(), 2, "{stderr}");
    assert_eq!(records[0]["level"], "WARN");
    assert_eq!(records[0]["target"], "test::delivery");
    assert_eq!(records[0]["fields"]["message"], "routine warning");
    assert_eq!(records[1]["level"], "ERROR");
    assert_eq!(records[1]["target"], CLIENT_LOG_TARGET);
    assert!(
        records[1]["fields"]["message"]
            .as_str()
            .unwrap()
            .contains("window failure")
    );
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

/// Set in the process [`a_warning_of_an_analysis_worker_is_its_sessions`]
/// starts, which has the subscriber to itself.
const OWN_PROCESS: &str = "VLIE_TEST_OWN_PROCESS";

/// REQ-9956: two sessions analyze at once, each on a pool, and both find a
/// broken archive. A worker of each pool raises the warning, and it goes to
/// the session the pool works for, once.
#[test]
fn a_warning_of_an_analysis_worker_is_its_sessions() {
    if std::env::var_os(OWN_PROCESS).is_none() {
        // Pool threads only have the global subscriber, which would hear
        // every other test of this process.
        let name = "protocol_logging::a_warning_of_an_analysis_worker_is_its_sessions";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .env(OWN_PROCESS, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("running 1 test"),
            "{output:?}"
        );
        return;
    }
    use tracing_subscriber::layer::SubscriberExt;

    /// The threads that raised a warning.
    struct Threads(Arc<Mutex<Vec<String>>>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Threads {
        fn on_event(&self, event: &tracing::Event<'_>, _: layer::Context<'_, S>) {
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

    let together = std::sync::Barrier::new(2);
    let session = |archive: &std::path::Path| {
        let stderr = Sink::default();
        let _entered = Scope::new(stderr.clone()).context().enter();
        // Its client is closed, so what it is sent goes to its stderr.
        let client = Client::closed(Arc::new(CapabilityFilter::new()));
        let _attached = attach(client, SharedTrace::default());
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
        let heard = stderr.0.lock().clone();
        String::from_utf8(heard).unwrap()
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

/// REQ-8311: a panic is logged once, with its message and location, as
/// it starts, and a Salsa cancellation unwinding through a query isn't
/// logged as a panic.
#[test]
fn a_panic_is_logged_once_with_its_message_and_location() {
    use tracing_subscriber::layer::SubscriberExt;

    log_panics();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let subscriber = tracing_subscriber::registry().with(Collect(lines.clone()));
    let line = tracing::subscriber::with_default(subscriber, || {
        let line = line!() + 1;
        let _ = std::panic::catch_unwind(|| panic!("a query broke"));
        let _ =
            std::panic::catch_unwind(|| std::panic::panic_any(salsa::Cancelled::PendingWrite));
        let _ = std::panic::catch_unwind(|| {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        });
        line
    });
    let lines = lines.lock();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(&format!("panicked at {}:{line}:", file!())));
    assert!(lines[0].ends_with(": a query broke"));
}
