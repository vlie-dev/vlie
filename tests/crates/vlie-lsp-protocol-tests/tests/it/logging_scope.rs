// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, Write as _};
use std::panic::Location;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use tracing_subscriber::layer::SubscriberExt as _;
use vlie_lsp_protocol::logging::{
    ProcessLog, RECORD_TARGET, Scope, Stderr, is_unscoped, log_panics, record_panic, record_panics,
    report_workspaces, set_process_log, set_process_origin,
};

use crate::log::{Events, Heard, Sink, heard, in_own_process};

/// A scope of each kind over `stderr`: its name, whether it is a command's, its request ID.
fn scopes(stderr: &Sink) -> [(&'static str, Scope, bool, Option<&'static str>); 4] {
    let sink = || stderr.clone();
    let root = || PathBuf::from("/root");
    [
        ("session", Scope::new(sink()), false, None),
        (
            "session with an ID",
            Scope::with_request_id(sink(), "id-1"),
            false,
            Some("id-1"),
        ),
        (
            "command",
            Scope::for_command(sink(), "check", root()),
            true,
            None,
        ),
        (
            "command with an ID",
            Scope::for_command_with_request_id(sink(), "check", root(), "id-2"),
            true,
            Some("id-2"),
        ),
    ]
}

/// The one record `work` leaves, as its fields.
fn record(work: impl FnOnce()) -> Vec<String> {
    let mut events = heard(work);
    assert_eq!(events.len(), 1, "{events:?}");
    let Heard {
        level,
        target,
        fields,
        ..
    } = events.remove(0);
    assert_eq!((level, &*target), (tracing::Level::ERROR, RECORD_TARGET));
    fields
}

fn fields(workspace: &str, request: &str, location: &str) -> Vec<String> {
    vec![
        format!("workspace={workspace}"),
        format!("request={request}"),
        format!("location={location}"),
    ]
}

/// A thread knows what its work is for only while it is in the scope.
#[test]
fn a_thread_is_in_the_scope_it_entered() {
    let outside = || {
        assert!(is_unscoped());
        assert!(!Scope::is_command());
        assert_eq!(Scope::current_request_id(), None);
    };
    for (name, scope, command, id) in scopes(&Sink::default()) {
        outside();
        {
            let _entered = scope.context().enter();
            assert!(!is_unscoped(), "{name}");
            assert_eq!(Scope::is_command(), command, "{name}");
            assert_eq!(Scope::current_request_id().as_deref(), id, "{name}");
            // Another thread is in it only when it is given the context.
            std::thread::scope(|threads| {
                threads.spawn(outside).join().unwrap();
                let context = scope.context();
                let other = threads.spawn(move || {
                    let _entered = context.enter();
                    Scope::current_request_id()
                });
                assert_eq!(other.join().unwrap().as_deref(), id, "{name}");
            });
        }
        outside();
    }
}

/// REQ-9956: a line goes to the stderr of the session it is written for, whichever thread writes
/// it, and a nested scope doesn't lose the one around it.
#[test]
fn a_line_goes_to_the_stderr_of_its_scope() {
    let (outer, inner) = (Sink::default(), Sink::default());
    for ((name, outer_scope, ..), (_, inner_scope, ..)) in
        scopes(&outer).into_iter().zip(scopes(&inner))
    {
        let _outer = outer_scope.context().enter();
        writeln!(Stderr, "{name} before").unwrap();
        {
            let _inner = inner_scope.context().enter();
            writeln!(Stderr, "{name}").unwrap();
        }
        writeln!(Stderr, "{name} after").unwrap();
    }
    let names = [
        "session",
        "session with an ID",
        "command",
        "command with an ID",
    ];
    assert_eq!(inner.text().lines().collect::<Vec<_>>(), names);
    let around: Vec<_> = names
        .iter()
        .flat_map(|name| [format!("{name} before"), format!("{name} after")])
        .collect();
    assert_eq!(outer.text().lines().collect::<Vec<_>>(), around);
}

/// The sink decides how much it takes and how it fails, and is flushed when its writer is.
#[test]
fn a_scope_passes_on_what_its_sink_answers() {
    #[derive(Clone, Default)]
    struct Narrow(Arc<Mutex<(Vec<u8>, usize)>>);
    impl io::Write for Narrow {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let (taken, _) = &mut *self.0.lock();
            if taken.len() == 4 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            taken.extend(&bytes[..2]);
            Ok(2)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.0.lock().1 += 1;
            Ok(())
        }
    }
    let sink = Narrow::default();
    let _entered = Scope::new(sink.clone()).context().enter();
    assert_eq!(Stderr.write(b"abcdef").unwrap(), 2);
    Stderr.flush().unwrap();
    let error = Stderr.write_all(b"cdef").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    assert_eq!(*sink.0.lock(), (b"abcd".to_vec(), 1));
}

/// A record names the workspace, the request and the place as far as they are known. The handler's
/// method is nearer than what its session is for.
#[test]
fn a_record_names_what_is_known() {
    let place = Location::caller();
    let at = place.to_string();
    for (method, location, request, where_) in [
        (None, None, None, "unknown"),
        (Some("test/hover"), None, Some("test/hover"), "unknown"),
        (None, Some(place), None, &*at),
        (Some("test/hover"), Some(place), Some("test/hover"), &*at),
    ] {
        let unscoped = record(|| record_panic(method, location));
        assert_eq!(unscoped, fields("none", request.unwrap_or("none"), where_));
        for (name, scope, command, _) in scopes(&Sink::default()) {
            let _entered = scope.context().enter();
            let (workspace, own) = if command {
                ("/root", "check")
            } else {
                // No folder is open yet.
                ("none", "lsp")
            };
            assert_eq!(
                record(|| record_panic(method, location)),
                fields(workspace, request.unwrap_or(own), where_),
                "{name}"
            );
        }
    }
}

/// A session's folders are the ones it reported last, and no other session's.
#[test]
fn a_record_names_the_folders_open_now() {
    let [(_, one, ..), _, (_, other, ..), _] = scopes(&Sink::default());
    let _other = other.context().enter();
    let _one = one.context().enter();
    for (roots, named) in [
        (&["/a", "/b"][..], "/a, /b"),
        (&["/b"], "/b"),
        (&[], "none"),
    ] {
        report_workspaces(&roots.iter().map(PathBuf::from).collect::<Vec<_>>());
        let record = record(|| record_panic(None, None));
        assert_eq!(record, fields(named, "lsp", "unknown"));
    }
    report_workspaces(&["/a".into()]);
    drop(_one);
    let record = record(|| record_panic(None, None));
    assert_eq!(record, fields("/root", "check", "unknown"));
}

/// A process that serves one call names it once, and follows its folders. A session in the same
/// process still names its own.
#[test]
fn a_process_names_what_it_serves() {
    in_own_process("logging_scope::a_process_names_what_it_serves", || {
        let now = || record(|| record_panic(None, None));
        report_workspaces(&["/too/early".into()]);
        assert_eq!(now(), fields("none", "none", "unknown"));
        set_process_origin("check", "/first".into());
        set_process_origin("lsp", "/second".into());
        assert_eq!(now(), fields("/first", "check", "unknown"));
        report_workspaces(&["/third".into()]);
        assert_eq!(now(), fields("/third", "check", "unknown"));
        let _entered = Scope::new(io::sink()).context().enter();
        assert_eq!(now(), fields("none", "lsp", "unknown"));
    });
}

/// What belongs to no session goes to the log the process chose first, and a session's lines don't.
#[test]
fn a_process_has_one_log() {
    let name = "logging_scope::a_process_has_one_log";
    let printed = in_own_process(name, || {
        writeln!(Stderr, "before any log").unwrap();
        Stderr.flush().unwrap();
        let (first, second, session) = (Sink::default(), Sink::default(), Sink::default());
        set_process_log(first.clone());
        set_process_log(second.clone());
        writeln!(Stderr, "unscoped").unwrap();
        {
            let _entered = Scope::new(session.clone()).context().enter();
            writeln!(Stderr, "scoped").unwrap();
            writeln!(ProcessLog, "of the process").unwrap();
        }
        Stderr.flush().unwrap();
        assert_eq!(first.text(), "unscoped\nof the process\n");
        assert_eq!(second.text(), "");
        assert_eq!(session.text(), "scoped\n");
    });
    if let Some(printed) = printed {
        let stderr = String::from_utf8(printed.stderr).unwrap();
        assert!(stderr.contains("before any log\n"), "{stderr}");
        assert!(!stderr.contains("unscoped"), "{stderr}");
    }
}

/// Every panic of the process is recorded where it starts, without its text, which may quote
/// source. A Salsa cancellation is none.
#[test]
fn every_panic_of_a_process_is_recorded() {
    in_own_process(
        "logging_scope::every_panic_of_a_process_is_recorded",
        || {
            let passed = Arc::new(Mutex::new(0));
            let count = passed.clone();
            std::panic::set_hook(Box::new(move |_| *count.lock() += 1));
            log_panics();
            record_panics();
            let events = Events::default();
            // A thread of its own has no other subscriber than the process's.
            tracing::subscriber::set_global_default(
                tracing_subscriber::registry().with(events.clone()),
            )
            .unwrap();
            let scope = Scope::for_command(io::sink(), "check", "/root".into());
            let line = line!() + 3;
            let worker = std::thread::spawn(move || {
                let _entered = scope.context().enter();
                panic!("SecretSource");
            });
            assert!(worker.join().is_err());
            let events_of_panic = events.take();
            let (records, others): (Vec<_>, Vec<_>) = events_of_panic
                .into_iter()
                .partition(|event| event.target == RECORD_TARGET);
            assert_eq!(records.len(), 1);
            let at = &records[0].fields;
            assert_eq!(at[..2], fields("/root", "check", "")[..2]);
            assert!(
                at[2].starts_with(&format!("location={}:{line}:", file!())),
                "{at:?}"
            );
            assert!(!format!("{records:?}").contains("SecretSource"));
            // The text is in the log of the session alone.
            assert_eq!(others.len(), 1);
            assert!(others[0].message.ends_with("SecretSource"), "{others:?}");

            let cancelled = std::panic::catch_unwind(|| {
                std::panic::panic_any(salsa::Cancelled::PendingWrite);
            });
            assert!(cancelled.is_err());
            assert!(events.take().is_empty());
            // With a subscriber in place, `log_panics` keeps a panic from the hook before it.
            assert_eq!(*passed.lock(), 0);
        },
    );
}

/// The hook that was there before sees every panic and every cancellation.
#[test]
fn recording_a_panic_keeps_the_hook_before() {
    in_own_process(
        "logging_scope::recording_a_panic_keeps_the_hook_before",
        || {
            let passed = Arc::new(Mutex::new(0));
            let count = passed.clone();
            std::panic::set_hook(Box::new(move |_| *count.lock() += 1));
            record_panics();
            let events = heard(|| {
                assert!(std::panic::catch_unwind(|| panic!("text")).is_err());
                assert!(
                    std::panic::catch_unwind(|| std::panic::panic_any(salsa::Cancelled::Local))
                        .is_err()
                );
            });
            assert_eq!(*passed.lock(), 2);
            assert_eq!(events.len(), 1, "{events:?}");
        },
    );
}
