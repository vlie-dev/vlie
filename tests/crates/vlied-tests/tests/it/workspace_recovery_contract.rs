// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use tracing_subscriber::layer::SubscriberExt as _;
use vlied_check::Sources;
use vlied_engine::workspace_session::*;

#[derive(Default)]
struct WatcherLog {
    started: Vec<u64>,
    cancelled: Vec<u64>,
}

struct WatcherRecorder(Arc<Mutex<WatcherLog>>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for WatcherRecorder {
    fn on_event(
        &self,
        event: &tracing::Event<'_>,
        _ctx: tracing_subscriber::layer::Context<'_, S>,
    ) {
        if event.metadata().target() != "vlied_engine::workspace_session::watcher" {
            return;
        }
        struct Visitor {
            watcher_id: Option<u64>,
            message: String,
        }
        impl tracing::field::Visit for Visitor {
            fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
                if field.name() == "watcher_id" {
                    self.watcher_id = Some(value);
                }
            }
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "message" {
                    self.message = format!("{value:?}");
                }
            }
        }
        let mut visitor = Visitor {
            watcher_id: None,
            message: String::new(),
        };
        event.record(&mut visitor);
        if let Some(id) = visitor.watcher_id {
            let mut log = self.0.lock();
            if visitor.message.contains("started") {
                log.started.push(id);
            } else if visitor.message.contains("cancelled") {
                log.cancelled.push(id);
            }
        }
    }
}

#[test]
fn a_failed_cold_load_retires_the_previous_watch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/A.java"), "class A {}").unwrap();

    // Include a real classpath JAR so we can verify archive stamps and cached
    // classpath state are retired on failed cold reload and refreshed on recovery.
    let jar_path = root.join("dep.jar");
    let write_jar = |entry_name: &str, body: &[u8]| {
        let mut z = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
        z.start_file(entry_name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(body).unwrap();
        z.finish().unwrap();
    };
    write_jar("META-INF/v1.txt", b"marker-v1");
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    let model = serde_json::json!({
        "version": 2,
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [{
                "path": root.join("src").to_string_lossy(),
                "kind": "source",
                "language": "java",
                "generated": false
            }],
            "dependencies": [{
                "id": "g:dep:1.0",
                "group": "g",
                "artifact": "dep",
                "version": "1.0",
                "path": jar_path.to_string_lossy(),
                "scope": "compile"
            }]
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let _trace_guard = crate::TEST_TRACE_LOCK.lock();
    let log = Arc::new(Mutex::new(WatcherLog::default()));
    let subscriber = tracing_subscriber::registry().with(WatcherRecorder(Arc::clone(&log)));
    tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        let mut session = WorkspaceSession::retained();
        assert!(
            !session
                .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
                .unwrap()
                .warm
        );
        let initial_hash = {
            let loaded = session.loaded().unwrap();
            let cp = loaded.db.classpath().expect("classpath installed");
            cp.jars(&loaded.db)
                .iter()
                .find(|jar| jar.path == jar_path.canonicalize().unwrap() || jar.path == jar_path)
                .expect("dep.jar present in classpath")
                .hash
        };
        let first_id = {
            let guard = log.lock();
            assert_eq!(guard.started.len(), 1);
            assert!(guard.cancelled.is_empty());
            guard.started[0]
        };

        let config = root.join(".vlie.toml");
        std::fs::write(&config, "[malformed").unwrap();
        assert!(
            session
                .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
                .is_err()
        );
        assert!(!session.is_loaded());
        assert!(!session.is_hibernated());
        assert_eq!(log.lock().cancelled, vec![first_id]);

        // Replace dep.jar while the workspace is retired and fix `.vlie.toml`.
        // Recovery must perform a fresh cold load with the updated archive hash
        // rather than reusing any stale archive stamp from the failed session.
        write_jar("META-INF/v2.txt", b"marker-v2-different-length");
        std::fs::write(&config, "").unwrap();
        assert!(
            !session
                .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
                .unwrap()
                .warm
        );
        let recovered_hash = {
            let loaded = session.loaded().unwrap();
            let cp = loaded.db.classpath().expect("classpath installed");
            cp.jars(&loaded.db)
                .iter()
                .find(|jar| jar.path == jar_path.canonicalize().unwrap() || jar.path == jar_path)
                .expect("dep.jar present after recovery")
                .hash
        };
        assert_ne!(
            recovered_hash, initial_hash,
            "failed cold reload must retire stale archive stamps so recovery observes updated JAR"
        );
        let second_id = {
            let guard = log.lock();
            assert_eq!(guard.started.len(), 2);
            assert_ne!(guard.started[1], first_id);
            assert_eq!(guard.cancelled, vec![first_id]);
            guard.started[1]
        };
        session.hibernate();
        assert!(session.is_hibernated());
        assert_eq!(log.lock().cancelled, vec![first_id, second_id]);
    });
}

#[test]
fn a_disk_fallback_does_not_outlive_an_editor_attached_call() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    let _trace_guard = crate::TEST_TRACE_LOCK.lock();
    let log = Arc::new(Mutex::new(WatcherLog::default()));
    let subscriber = tracing_subscriber::registry().with(WatcherRecorder(Arc::clone(&log)));
    tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        let mut session = WorkspaceSession::retained();
        let editor = vlie_lsp_session::session::SessionEndpoint::new(|_, _, _| Ok(()));
        session.set_editor(Some(editor));
        assert!(
            !session
                .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
                .unwrap()
                .warm
        );
        let first_id = {
            let guard = log.lock();
            assert_eq!(guard.started.len(), 1);
            guard.started[0]
        };
        assert!(session.is_loaded());
        session.set_editor(None);
        assert!(!session.is_loaded());
        assert_eq!(log.lock().cancelled, vec![first_id]);

        // A following disk-only call can load and retain its own workspace again.
        assert!(
            !session
                .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
                .unwrap()
                .warm
        );
        session.set_editor(None);
        assert!(session.is_loaded());
        assert!(
            session
                .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
                .unwrap()
                .warm
        );
    });
}

#[test]
fn hook_prior_buffer_selection_canonicalizes_each_path_once() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let mut supplied: Vec<(PathBuf, Arc<str>)> = (0..64)
        .map(|index| {
            let p = root.join(format!("F{index}.java"));
            std::fs::write(&p, "class OnDisk {}").unwrap();
            (p, Arc::from("class Before {}"))
        })
        .collect();
    // Pass an aliased spelling (`root/./F0.java`) in `paths` alongside canonical
    // paths and a missing path; the alias must deduplicate against `supplied[0]`
    // and retain the supplied buffer text without duplicating the entry.
    let paths: Vec<_> = std::iter::once(root.join(".").join("F0.java"))
        .chain(supplied.iter().map(|(path, _)| path.clone()))
        .chain(std::iter::once(root.join("Missing.java")))
        .collect();
    let mut session = WorkspaceSession::default();
    let _ = session
        .prepare(&root, None, Some(1), None, Sources::Project, &mut |_| {})
        .unwrap();
    std::fs::write(root.join("F0.java"), "class ModifiedOnDisk {}").unwrap();
    supplied[0].1 = Arc::from("class SuppliedWins {}");
    let result = session.hook_before_buffers(&root, &paths, &supplied);
    assert_eq!(result, supplied);
}

#[test]
fn warm_workspace_detects_disk_changes_without_watcher() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let java = root.join("A.java");
    std::fs::write(&java, "class A {}\n").unwrap();
    // `WorkspaceSession::default()` retains the loaded workspace without spawning a watcher.
    let mut session = WorkspaceSession::default();
    let check = |session: &mut WorkspaceSession| {
        session
            .check(
                vlied_check::CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: vlied_check::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: vlied_check::CheckReporting {
                        strict: false,
                        measure: vlied_check::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap()
    };
    assert!(!check(&mut session).timings.warm);
    let modified = java.metadata().unwrap().modified().unwrap();
    std::fs::write(&java, "class A { \n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&java)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let changed = check(&mut session);
    assert!(changed.timings.warm);
    assert!(!changed.diagnostics.is_empty());
    std::fs::remove_file(java).unwrap();
    std::fs::write(root.join("B.kt"), "fun broken( {\n").unwrap();
    let changed = check(&mut session);
    assert!(changed.timings.warm);
    assert_eq!(changed.files_indexed, 1);
    assert!(!changed.diagnostics.is_empty());
}

#[test]
fn warm_workspace_reloads_changed_extension_source_and_manifest() {
    // Isolate the per-user trust list from the developer and other tests.
    const CHILD_CONFIG: &str = "VLIE_TEST_EXTENSION_RELOAD_CONFIG";
    let Some(config_home) = std::env::var_os(CHILD_CONFIG) else {
        let config = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!(
                    "workspace_recovery_contract::",
                    "warm_workspace_reloads_changed_extension_source_and_manifest"
                ),
                "--color",
                "never",
            ])
            .env(CHILD_CONFIG, config.path())
            .env("XDG_CONFIG_HOME", config.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    };
    let trust_config = PathBuf::from(config_home).join("vlie");
    assert_eq!(
        vlie_core::user_config_dir().as_deref(),
        Some(trust_config.as_path())
    );
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let extension = root.join(".vlie/extensions/local");
    std::fs::create_dir_all(&extension).unwrap();
    let manifest = extension.join("vlie-extension.toml");
    let entry = extension.join("main.star");
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let manifest_text = "[extension]\nid = \"lombok\"\nversion = \"2.0.0\"\napi = \">=1.0, <2.0\"\nkinds = [\"plugin\"]\n[plugin]\nentry = \"main.star\"\n[enable]\nalways = true\n";
    std::fs::write(&manifest, manifest_text).unwrap();
    std::fs::write(
        &entry,
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();
    let mut session = WorkspaceSession::retained();
    let check = |session: &mut WorkspaceSession| {
        session
            .check(
                vlied_check::CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: vlied_check::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: vlied_check::CheckReporting {
                        strict: false,
                        measure: vlied_check::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap()
    };
    let extension_hash = |session: &WorkspaceSession| {
        session
            .loaded()
            .unwrap()
            .db
            .active_extensions()
            .extensions
            .iter()
            .find(|extension| extension.id == "lombok")
            .map(|extension| extension.content_hash)
    };
    vlie_sync_dispatch::trust_workspace_in(root, Some(&trust_config)).unwrap();
    let initial = check(&mut session);
    assert!(!initial.timings.warm);
    assert!(initial.skipped_extensions.is_empty());
    assert!(
        initial
            .warnings
            .iter()
            .all(|warning| !warning.contains("wasn't loaded")),
        "{:?}",
        initial.warnings
    );
    let initial_hash = extension_hash(&session).unwrap();
    std::fs::write(&entry, "not_a_defined_function()\n").unwrap();
    let failed = check(&mut session);
    assert!(failed.timings.warm);
    assert!(
        failed
            .warnings
            .iter()
            .any(|warning| warning.contains("wasn't loaded"))
    );
    assert!(extension_hash(&session).is_none());
    std::fs::write(
        &entry,
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();
    std::fs::write(&manifest, manifest_text.replace("2.0.0", "2.1.0")).unwrap();
    let repaired = check(&mut session);
    assert!(repaired.timings.warm);
    assert!(
        repaired
            .warnings
            .iter()
            .all(|warning| !warning.contains("wasn't loaded"))
    );
    let repaired_hash = extension_hash(&session).unwrap();
    assert_ne!(repaired_hash, initial_hash);
    std::fs::write(root.join(".vlie/extensions.lock"), "changed lock").unwrap();
    assert!(!check(&mut session).timings.warm);
    assert!(check(&mut session).timings.warm);
    assert_eq!(extension_hash(&session), Some(repaired_hash));
    assert!(vlie_sync_dispatch::revoke_workspace_in(root, Some(&trust_config)).unwrap());
    let revoked = check(&mut session);
    assert!(!revoked.timings.warm);
    assert_eq!(revoked.skipped_extensions, vec![extension]);
    assert_ne!(extension_hash(&session), Some(repaired_hash));
}
