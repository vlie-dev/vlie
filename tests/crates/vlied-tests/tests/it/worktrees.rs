// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Two linked worktrees of one repository, each synced with a model that
//! names its own absolute paths, share one workspace store (REQ-6223).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use parking_lot::Mutex;
use vlie_ide_symbol_queries::usages::{UsageIndex, file_usages};
use vlie_item_tree::persist::{CheckoutStore, PerFileIndex, load, persist};
use vlie_salsa::{AvailabilityLevel, SourceFile, VlieDatabase};
use vlie_test_mocks::database_with_logs;

/// The sources of the build: a library, and a Java and a Kotlin user of it.
const SOURCES: &[(&str, &str)] = &[
    (
        "lib/src/p/Lib.java",
        "package p; public class Lib { public static int twice(int v) { return v; } }",
    ),
    (
        "app/src/q/User.java",
        "package q; class User { int f() { return p.Lib.twice(p.Lib.twice(1)); } }",
    ),
    (
        "app/src/q/Use.kt",
        "package q\nfun use(): Int = p.Lib.twice(User().hashCode())",
    ),
];

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .expect("git runs");
    assert!(status.success(), "git {args:?}");
}

/// Write the model a sync of the worktree at `root` leaves: absolute source
/// roots, class directories, archives and compiler arguments.
fn sync(root: &Path) {
    let at = |path: &str| root.join(path).to_str().expect("a UTF-8 path").to_owned();
    let module = |name: &str, on: &[&str]| {
        let sources = at(&format!("{name}/src"));
        let classes = at(&format!("{name}/build/classes/kotlin"));
        let friend = format!("-Xfriend-paths={classes}");
        serde_json::json!({
            "id": format!(":{name}"),
            "path": name,
            "source_roots": [{"path": sources, "kind": "source"}],
            "module_deps": on.iter().map(|id| serde_json::json!({"id": id})).collect::<Vec<_>>(),
            "dependency_refs": [{"ref": 0, "scope": "compile"}],
            "compilations": [{
                "name": "main",
                "source_roots": [sources],
                "scopes": ["compile"],
                "java_output": at(&format!("{name}/build/classes/java")),
                "other_outputs": [{"compiler": "kotlinc", "path": classes}],
                "java_compiler_args": ["-d", at(&format!("{name}/build/classes/java"))],
                "kotlin_compiler_args": [friend],
            }],
        })
    };
    let model = serde_json::json!({
        "version": 3,
        "synced_at": root,
        "build_system": "gradle",
        "jar_pool": [{
            "id": "g:dep", "group": "g", "artifact": "dep", "version": "1",
            "path": at("libs/dep.jar"),
        }],
        "modules": [module("lib", &[]), module("app", &[":lib"])],
    });
    std::fs::create_dir_all(root.join(".vlie")).expect("a directory");
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).expect("a model");
}

/// The main worktree of a new repository below `dir` and one linked to it,
/// both synced.
fn worktrees(dir: &Path) -> [PathBuf; 2] {
    let dir = dir.canonicalize().expect("a directory");
    let (main, linked) = (dir.join("main"), dir.join("linked-elsewhere"));
    std::fs::create_dir(&main).expect("a directory");
    git(&main, &["init", "-q"]);
    // Exercise the line-ending conversion common on Windows. The source
    // bytes must agree between checkouts for a content-addressed store hit.
    git(&main, &["config", "core.autocrlf", "true"]);
    std::fs::write(
        main.join(".gitattributes"),
        "*.java text eol=lf\n*.kt text eol=lf\n",
    )
    .expect("a line-ending policy");
    for (path, text) in SOURCES {
        let path = main.join(path);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, text).expect("a source");
    }
    std::fs::create_dir(main.join("libs")).expect("a directory");
    let jar = std::fs::File::create(main.join("libs/dep.jar")).expect("an archive");
    zip::ZipWriter::new(jar).finish().expect("an archive");
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "first"]);
    // Git on Windows cannot consume the verbatim path from canonicalize.
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "../linked-elsewhere",
            "-b",
            "other",
        ],
    );
    for root in [&main, &linked] {
        for (path, text) in SOURCES {
            assert_eq!(
                std::fs::read(root.join(path)).expect("the checkout contains the fixture source"),
                text.as_bytes(),
                "{path}"
            );
        }
        sync(root);
    }
    [main, linked]
}

/// One session over a worktree, which logs the queries it runs.
struct Session {
    db: VlieDatabase,
    files: Vec<SourceFile>,
    model: u64,
    log: Arc<Mutex<Option<Vec<String>>>>,
}

fn session(root: &Path) -> Session {
    let log = Arc::new(Mutex::new(None));
    let mut db = database_with_logs(log.clone());
    let mut vfs = vlie_vfs::Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, root);
    assert_eq!(report.model_warning, None);
    db.set_availability(AvailabilityLevel::FullSemantic);
    let files: Vec<_> = report
        .files_indexed
        .iter()
        .filter_map(|&id| db.lookup_file(id))
        .collect();
    let paths: Vec<_> = files.iter().map(|file| file.path(&db)).collect();
    assert_eq!(files.len(), SOURCES.len(), "{paths:?}");
    Session {
        db,
        files,
        model: report.model_fingerprint,
        log,
    }
}

/// REQ-6223, REQ-8304: the second worktree opens the store the first one
/// wrote, although each model lists its own absolute source roots, outputs
/// and arguments. Its first start reads every index there, with no parse and
/// no inference, and each value is the one a start without a store computes.
#[test]
fn synced_worktrees_open_one_store_and_read_what_a_cold_start_computes() {
    let dir = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let [main, linked] = worktrees(dir.path());
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let open = |root: &Path, model: u64| -> Arc<CheckoutStore> {
        vlie_item_tree::persist::open_workspace_store_for_model_in(
            root,
            cache.path(),
            model,
            &indexes,
        )
        .unwrap()
    };
    let first = session(&main);
    let store = open(&main, first.model);
    store.hold_files(&first.db, &first.files);
    persist(&first.db, &store, &first.files, &indexes).unwrap();

    let mut warm = session(&linked);
    assert_eq!(warm.model, first.model);
    let sibling = open(&linked, warm.model);
    assert!(Arc::ptr_eq(store.shared(), sibling.shared()));
    sibling.hold_files(&warm.db, &warm.files);
    let loaded = load(&mut warm.db, &sibling, &warm.files, &indexes);
    assert_eq!(loaded, SOURCES.len());

    *warm.log.lock() = Some(Vec::new());
    let cold = session(&linked);
    let mut keys = Vec::new();
    for (&file, &cold_file) in warm.files.iter().zip(&cold.files) {
        let path = file.path(&warm.db);
        assert_eq!(path, cold_file.path(&cold.db));
        for index in &indexes {
            assert_eq!(
                index.encode(&warm.db, file).unwrap(),
                index.encode(&cold.db, cold_file).unwrap(),
                "{:?} of {path}",
                index.table()
            );
        }
        let usages = file_usages(&warm.db, file);
        assert_eq!(usages, file_usages(&cold.db, cold_file), "{path}");
        keys.extend(usages.usages.iter().map(|usage| usage.key.clone()));
        assert!(!UsageIndex::is_current(
            &warm.db,
            file,
            &sibling.checkout().id()
        ));
    }
    let twice = keys.iter().filter(|key| *key == "p/Lib#twice(I)").count();
    assert_eq!(twice, 3, "two uses in Java and one in Kotlin: {keys:?}");
    let ran = warm.log.lock().take().unwrap();
    for query in ["cst(", "inference"] {
        let missed: Vec<_> = ran.iter().filter(|event| event.contains(query)).collect();
        assert!(missed.is_empty(), "the store missed: {missed:?}");
    }
    // Only this worktree's claims of the usage lists are new.
    let written = persist(&warm.db, &sibling, &warm.files, &indexes).unwrap();
    assert_eq!(written, SOURCES.len());
    assert_eq!(
        persist(&warm.db, &sibling, &warm.files, &indexes).unwrap(),
        0
    );
}

/// Whether some process has the store at `dir` open. An open store shares the
/// lock that a recovery takes alone.
fn store_is_open(dir: &std::path::Path) -> bool {
    let format = format!("format-{}", vlie_store::STORE_FORMAT_VERSION);
    std::fs::File::open(dir.join(format).join("recovery.lock"))
        .is_ok_and(|lock| matches!(lock.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

/// Worktree and configuration churn through `WorkspaceSession` bounds open
/// workspace store environments to live sessions and releases workspace and
/// library session leases on hibernation, reload, and drop.
#[test]
fn workspace_session_churn_releases_workspace_and_library_store_leases() {
    let dir = tempfile::tempdir().unwrap();
    let [main, linked] = worktrees(dir.path());
    let mut session = vlied::WorkspaceSession::retained();
    fn request(root: &Path) -> vlied_check::CheckRequest<'_> {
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
        }
    }
    let workspace_store_path = vlie_item_tree::persist::workspace_store_dir;

    let main_store = workspace_store_path(&main);
    session.check(request(&main), |_| {}).unwrap();
    assert!(
        store_is_open(&main_store),
        "live session holds its workspace store open"
    );
    let main_weak = std::sync::Arc::downgrade(&vlie_store::Store::shared(&main_store).unwrap());
    let lib_cache_dir = vlie_library_index::default_cache_dir(None);
    assert!(
        store_is_open(&lib_cache_dir),
        "live session holds a session lease on the shared library store"
    );

    // Hibernating immediately retires this session's workspace store.
    session.hibernate();
    assert!(
        main_weak.upgrade().is_none(),
        "hibernated session must retire its workspace store handle"
    );
    assert!(
        !store_is_open(&main_store),
        "hibernated session must retire its workspace store"
    );

    // Switching worktrees and reloading configuration retires each replaced
    // salted workspace store immediately without leaving old handles live.
    let mut seen_stores: Vec<std::path::PathBuf> = Vec::new();
    for version in [17u8, 21, 25] {
        std::fs::write(
            linked.join(".vlie.toml"),
            format!("[project]\njava_version = {version}\n"),
        )
        .unwrap();
        let current_store = workspace_store_path(&linked);
        session.check(request(&linked), |_| {}).unwrap();
        assert!(
            store_is_open(&current_store),
            "active salted workspace store for Java {version} must be open"
        );
        for old_store in &seen_stores {
            if old_store != &current_store {
                assert!(
                    !store_is_open(old_store),
                    "replaced workspace store {} must retire on config churn",
                    old_store.display()
                );
            }
        }
        seen_stores.push(current_store);
    }

    drop(session);
    for store_dir in &seen_stores {
        assert!(
            !store_is_open(store_dir),
            "dropping the session must retire workspace store {}",
            store_dir.display()
        );
    }
}
