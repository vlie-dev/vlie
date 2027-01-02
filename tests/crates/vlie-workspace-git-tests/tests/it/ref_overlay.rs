// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use vlie_salsa::VlieDatabase;
use vlie_vfs::Vfs;
use vlie_workspace::bootstrap::bootstrap_workspace;
use vlie_workspace_git::{
    GitFallback, GitScope, WorkingTreeSnapshot, bootstrap_ref_overlay_from_delta,
};

fn run_git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn init_repo(dir: &Path) {
    run_git(dir, &["init", "-b", "main"]);
    run_git(dir, &["config", "user.name", "Test"]);
    run_git(dir, &["config", "user.email", "test@example.com"]);
    run_git(dir, &["config", "commit.gpgsign", "false"]);
}

fn trusted_scope(root: &Path) -> GitScope {
    // The companion links vlie-test-support, giving it a temporary XDG config.
    vlie_project_model::trust_workspace(root).expect("record trust in the isolated config");
    GitScope::new(root).expect("trusted git scope")
}

#[test]
fn ref_overlay_shares_unchanged_texts_applies_blobs_and_omits_absent_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/Unchanged.java"), "class Unchanged {}\n").unwrap();
    std::fs::write(
        root.join("src/Modified.java"),
        "class Modified { int v = 1; }\n",
    )
    .unwrap();
    std::fs::write(root.join("src/Deleted.java"), "class Deleted {}\n").unwrap();
    std::fs::write(
        root.join("src/Overlaid.java"),
        "class Overlaid { int disk = 1; }\n",
    )
    .unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::write(
        root.join("src/Modified.java"),
        "class Modified { int v = 2; }\n",
    )
    .unwrap();
    std::fs::remove_file(root.join("src/Deleted.java")).unwrap();
    std::fs::write(root.join("src/Added.java"), "class Added {}\n").unwrap();
    run_git(root, &["add", "-A"]);
    run_git(root, &["commit", "-m", "head"]);

    // Untracked working-tree file should also be absent at HEAD~1.
    std::fs::write(root.join("src/Untracked.java"), "class Untracked {}\n").unwrap();

    // Bootstrap the working tree and install an unsaved editor overlay on Overlaid.java.
    let mut wt_db = VlieDatabase::new();
    let mut wt_vfs = Vfs::new();
    bootstrap_workspace(&mut wt_db, &mut wt_vfs, root);
    let overlaid_id = wt_vfs
        .lookup(&root.join("src/Overlaid.java"))
        .expect("Overlaid.java indexed");
    wt_vfs.set_overlay(
        overlaid_id,
        Arc::<str>::from("class Overlaid { unsaved }\n"),
    );

    let snapshot = WorkingTreeSnapshot::from_workspace(&wt_db, &wt_vfs);
    let canonical_root = root.canonicalize().unwrap();
    assert!(
        snapshot
            .get(&canonical_root.join("src/Unchanged.java"))
            .is_some()
    );
    assert!(
        snapshot
            .get(&canonical_root.join("src/Overlaid.java"))
            .is_none(),
        "active editor overlays must not be captured in the working-tree snapshot"
    );

    let scope = trusted_scope(root);
    let delta = scope.ref_delta("HEAD~1").expect("ref_delta HEAD~1");
    let mut overlay_db = VlieDatabase::new();
    let mut overlay_vfs = Vfs::new();
    let report = bootstrap_ref_overlay_from_delta(
        &mut overlay_db,
        &mut overlay_vfs,
        scope.root(),
        delta,
        Some(&snapshot),
    );

    assert_eq!(report.shared_files, 1);
    assert_eq!(report.blob_files, 2);
    assert_eq!(report.removed_files, 2);

    // Unchanged.java shares the exact same Arc<str> allocation with the working tree.
    let wt_unchanged_id = wt_vfs
        .lookup(&canonical_root.join("src/Unchanged.java"))
        .unwrap();
    let ov_unchanged_id = overlay_vfs
        .lookup(&canonical_root.join("src/Unchanged.java"))
        .unwrap();
    assert!(Arc::ptr_eq(
        wt_db.lookup_file(wt_unchanged_id).unwrap().content(&wt_db),
        overlay_db
            .lookup_file(ov_unchanged_id)
            .unwrap()
            .content(&overlay_db),
    ));

    // Modified.java takes HEAD~1's blob text.
    let ov_modified_id = overlay_vfs
        .lookup(&canonical_root.join("src/Modified.java"))
        .unwrap();
    assert_eq!(
        overlay_db
            .lookup_file(ov_modified_id)
            .unwrap()
            .content(&overlay_db)
            .as_ref(),
        "class Modified { int v = 1; }\n"
    );

    // Deleted.java is restored from HEAD~1's blob even though it is absent on disk.
    let ov_deleted_id = overlay_vfs
        .lookup(&canonical_root.join("src/Deleted.java"))
        .unwrap();
    assert_eq!(
        overlay_db
            .lookup_file(ov_deleted_id)
            .unwrap()
            .content(&overlay_db)
            .as_ref(),
        "class Deleted {}\n"
    );

    // Overlaid.java reads disk text (matching HEAD~1), never the unsaved editor overlay.
    let ov_overlaid_id = overlay_vfs
        .lookup(&canonical_root.join("src/Overlaid.java"))
        .unwrap();
    assert_eq!(
        overlay_db
            .lookup_file(ov_overlaid_id)
            .unwrap()
            .content(&overlay_db)
            .as_ref(),
        "class Overlaid { int disk = 1; }\n"
    );

    // Added.java and Untracked.java are absent at HEAD~1.
    assert!(
        overlay_vfs
            .lookup(&canonical_root.join("src/Added.java"))
            .is_none()
    );
    assert!(
        overlay_vfs
            .lookup(&canonical_root.join("src/Untracked.java"))
            .is_none()
    );

    // The working tree's overlay is completely untouched.
    assert!(wt_vfs.has_overlay(overlaid_id));
}

#[test]
fn ref_overlay_refuses_differing_build_files_naming_all() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
    std::fs::write(root.join("App.java"), "class App {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::write(
        root.join("build.gradle.kts"),
        "plugins { java }\n// changed\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle.kts"),
        "rootProject.name = \"x\"\n",
    )
    .unwrap();

    let scope = trusted_scope(root);
    let err = scope
        .ref_delta("HEAD")
        .expect_err("differing build files must be refused");
    match err {
        GitFallback::BuildFilesChanged(files) => {
            assert_eq!(
                files,
                vec![
                    PathBuf::from("build.gradle.kts"),
                    PathBuf::from("settings.gradle.kts"),
                ]
            );
            let message = GitFallback::BuildFilesChanged(files).to_string();
            assert!(message.contains("build.gradle.kts"), "{message}");
            assert!(message.contains("settings.gradle.kts"), "{message}");
        }
        other => panic!("expected BuildFilesChanged, got {other:?}"),
    }
}

#[test]
fn ref_overlay_handles_recreated_deleted_file_and_invalid_refs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::write(root.join("Keep.java"), "class Keep { int v = 1; }\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    // Stage deletion, then recreate as untracked file with new content.
    run_git(root, &["rm", "Keep.java"]);
    std::fs::write(root.join("Keep.java"), "class Keep { int v = 2; }\n").unwrap();

    let scope = trusted_scope(root);
    let delta = scope.ref_delta("HEAD").expect("ref_delta HEAD");
    assert_eq!(
        delta.files.get(Path::new("Keep.java")).map(Vec::as_slice),
        Some(b"class Keep { int v = 1; }\n".as_slice())
    );
    assert!(!delta.removed.contains(Path::new("Keep.java")));

    assert!(matches!(
        scope.ref_delta("--flag-injection"),
        Err(GitFallback::GitFailed(_))
    ));
    assert!(matches!(
        scope.ref_delta("does-not-exist"),
        Err(GitFallback::GitFailed(_))
    ));
    assert!(matches!(
        scope.ref_delta(""),
        Err(GitFallback::GitFailed(_))
    ));
}

#[test]
fn ref_overlay_omits_git_ignored_sources_absent_at_ref() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::write(root.join(".gitignore"), "Local.java\n").unwrap();
    std::fs::write(root.join("App.java"), "class App {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::write(root.join("Local.java"), "class Local {\n").unwrap();

    let scope = trusted_scope(root);
    let delta = scope.ref_delta("HEAD").expect("ref_delta HEAD");
    assert!(delta.removed.contains(Path::new("Local.java")));

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_ref_overlay_from_delta(&mut db, &mut vfs, scope.root(), delta, None);
    let canonical = root.canonicalize().unwrap();
    assert!(vfs.lookup(&canonical.join("App.java")).is_some());
    assert!(vfs.lookup(&canonical.join("Local.java")).is_none());
}

#[test]
fn ref_overlay_refuses_referenced_build_inputs_and_extension_configs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::write(
        root.join("settings.gradle.kts"),
        "dependencyResolutionManagement { versionCatalogs { create(\"libs\") { from(files(\"deps.toml\")) } } }\n",
    )
    .unwrap();
    std::fs::write(root.join("deps.toml"), "[versions]\nfoo = \"1.0\"\n").unwrap();
    std::fs::write(
        root.join("lombok.config"),
        "lombok.accessors.fluent = false\n",
    )
    .unwrap();
    std::fs::write(root.join("App.java"), "class App {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::write(root.join("deps.toml"), "[versions]\nfoo = \"2.0\"\n").unwrap();
    std::fs::write(
        root.join("lombok.config"),
        "lombok.accessors.fluent = true\n",
    )
    .unwrap();

    let scope = trusted_scope(root);
    let err = scope
        .ref_delta("HEAD")
        .expect_err("referenced catalog and lombok.config must be refused");
    match err {
        GitFallback::BuildFilesChanged(files) => {
            assert_eq!(
                files,
                vec![PathBuf::from("deps.toml"), PathBuf::from("lombok.config")]
            );
        }
        other => panic!("expected BuildFilesChanged, got {other:?}"),
    }
}

#[test]
fn ref_overlay_resolves_ref_only_convention_root_with_module_versions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::write(
        root.join("pom.xml"),
        "<project><properties><maven.compiler.source>8</maven.compiler.source></properties></project>\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src/main/java/p")).unwrap();
    std::fs::create_dir_all(root.join("src/test/java/p")).unwrap();
    std::fs::write(
        root.join("src/main/java/p/M.java"),
        "package p; class M {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/test/java/p/T.java"),
        "package p; class T {}\n",
    )
    .unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::remove_dir_all(root.join("src/test")).unwrap();
    run_git(root, &["add", "-A"]);
    run_git(root, &["commit", "-m", "remove test root"]);

    let scope = trusted_scope(root);
    let delta = scope.ref_delta("HEAD~1").expect("ref_delta HEAD~1");
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_ref_overlay_from_delta(&mut db, &mut vfs, scope.root(), delta, None);

    let canonical = root.canonicalize().unwrap();
    let test_id = vfs
        .lookup(&canonical.join("src/test/java/p/T.java"))
        .expect("ref-only test file must be indexed");
    let versions = db
        .language_versions()
        .expect("language versions")
        .overrides(&db)
        .get(&test_id)
        .copied()
        .expect("ref-only test root must inherit Maven Java 8 version");
    assert_eq!(versions.java, vlie_core::JavaVersion(8));
}

#[test]
fn ref_overlay_skips_stale_retained_working_tree_snapshot() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "clean"]);

    let mut wt_db = VlieDatabase::new();
    let mut wt_vfs = Vfs::new();
    bootstrap_workspace(&mut wt_db, &mut wt_vfs, root);

    std::fs::write(root.join("A.java"), "class A { int updated = 1; }\n").unwrap();
    run_git(root, &["add", "A.java"]);
    run_git(root, &["commit", "-m", "edit"]);

    let snapshot = WorkingTreeSnapshot::from_workspace(&wt_db, &wt_vfs);
    let canonical = root.canonicalize().unwrap();
    assert!(
        snapshot.get(&canonical.join("A.java")).is_none(),
        "stale retained file must not be shared without revalidation"
    );

    let scope = trusted_scope(root);
    let delta = scope.ref_delta("HEAD").expect("ref_delta HEAD");
    let mut ov_db = VlieDatabase::new();
    let mut ov_vfs = Vfs::new();
    bootstrap_ref_overlay_from_delta(
        &mut ov_db,
        &mut ov_vfs,
        scope.root(),
        delta,
        Some(&snapshot),
    );
    let id = ov_vfs.lookup(&canonical.join("A.java")).unwrap();
    assert_eq!(
        ov_db.lookup_file(id).unwrap().content(&ov_db).as_ref(),
        "class A { int updated = 1; }\n"
    );
}

#[cfg(unix)]
#[test]
fn ref_overlay_does_not_alias_working_tree_symlink() {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    init_repo(root);

    std::fs::create_dir_all(root.join("a")).unwrap();
    std::fs::create_dir_all(root.join("z")).unwrap();
    std::fs::write(root.join("a/Real.java"), "class Real {}\n").unwrap();
    std::fs::write(root.join("z/Link.java"), "class Link {}\n").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);

    std::fs::remove_file(root.join("z/Link.java")).unwrap();
    symlink("../a/Real.java", root.join("z/Link.java")).unwrap();
    run_git(root, &["add", "-A"]);
    run_git(root, &["commit", "-m", "replace with symlink"]);

    let scope = trusted_scope(root);
    let delta = scope.ref_delta("HEAD~1").expect("ref_delta HEAD~1");
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_ref_overlay_from_delta(&mut db, &mut vfs, scope.root(), delta, None);

    assert_eq!(report.bootstrap.files_indexed.len(), 2);
    let canonical = root.canonicalize().unwrap();
    let mut paths: Vec<PathBuf> = report
        .bootstrap
        .files_indexed
        .iter()
        .map(|&id| vfs.file_path(id).to_path_buf())
        .collect();
    paths.sort();
    assert_eq!(
        paths,
        vec![canonical.join("a/Real.java"), canonical.join("z/Link.java")]
    );
}

#[test]
fn working_tree_snapshot_skips_unloaded_lazy_files() {
    use vlie_salsa::{Db, Durability, VfsChange, apply_vfs_changes};

    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::write(root.join("Loaded.java"), "class Loaded {}\n").unwrap();
    std::fs::write(root.join("Lazy.java"), "class Lazy {}\n").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let canonical = root.canonicalize().unwrap();
    let loaded_id = vfs.intern_file(canonical.join("Loaded.java"), vlie_vfs::FileLanguage::Java);
    let lazy_id = vfs.intern_file(canonical.join("Lazy.java"), vlie_vfs::FileLanguage::Java);
    vfs.load_file(loaded_id).unwrap();

    apply_vfs_changes(
        &mut db,
        &[
            VfsChange::create(
                loaded_id,
                vfs.content(loaded_id),
                vlie_core::Language::Java,
                vlie_core::logical_path(&canonical.join("Loaded.java")),
                Durability::MEDIUM,
            ),
            VfsChange::create(
                lazy_id,
                Arc::from("class Lazy {}\n"),
                vlie_core::Language::Java,
                vlie_core::logical_path(&canonical.join("Lazy.java")),
                Durability::MEDIUM,
            ),
        ],
    );
    let ws = vlie_salsa::Workspace::new(&db, Arc::from([loaded_id, lazy_id]));
    db.set_workspace(ws);

    let snapshot = WorkingTreeSnapshot::from_workspace(&db, &vfs);
    assert!(snapshot.get(&canonical.join("Loaded.java")).is_some());
    assert!(
        snapshot.get(&canonical.join("Lazy.java")).is_none(),
        "unloaded lazy file must be skipped by WorkingTreeSnapshot"
    );
}

#[test]
fn direct_ref_overlay_validates_trust_reference_and_build_inputs() {
    use vlie_workspace_git::bootstrap_ref_overlay;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    init_repo(root);
    std::fs::write(root.join("Source.java"), "class Source {}").unwrap();
    run_git(root, &["add", "."]);
    run_git(root, &["commit", "-m", "base"]);
    let _ = vlie_project_model::revoke_workspace(root).unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    assert!(matches!(
        bootstrap_ref_overlay(&mut db, &mut vfs, root, "HEAD", None),
        Err(GitFallback::Untrusted)
    ));
    trusted_scope(root);
    assert!(matches!(
        bootstrap_ref_overlay(&mut db, &mut vfs, root, "missing-ref", None),
        Err(GitFallback::GitFailed(_))
    ));
    std::fs::write(root.join("Source.java"), "class Source { int changed; }").unwrap();
    let report = bootstrap_ref_overlay(&mut db, &mut vfs, root, "HEAD", None).unwrap();
    assert_eq!(report.blob_files, 1);
    let id = vfs.lookup(&root.join("Source.java")).unwrap();
    assert_eq!(
        &**db.lookup_file(id).unwrap().content(&db),
        "class Source {}"
    );
    std::fs::write(root.join("build.gradle"), "plugins { id 'java' }").unwrap();
    let mut refused_db = VlieDatabase::new();
    let mut refused_vfs = Vfs::new();
    assert!(
        matches!(bootstrap_ref_overlay(&mut refused_db, &mut refused_vfs, root, "HEAD", None),
        Err(GitFallback::BuildFilesChanged(paths)) if paths == [PathBuf::from("build.gradle")])
    );
    assert!(refused_vfs.all_files().next().is_none());
}
