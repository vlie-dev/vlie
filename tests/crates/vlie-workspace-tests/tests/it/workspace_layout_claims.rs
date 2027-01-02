// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_salsa::{FileId, VlieDatabase};
use vlie_vfs::{FileLanguage, Vfs};

use vlie_workspace::bootstrap_workspace;

#[test]
fn rebased_source_path_claim_uses_target_root() {
    let base_dir = tempfile::tempdir().unwrap();
    let target_dir = tempfile::tempdir().unwrap();
    let base = base_dir.path().canonicalize().unwrap();
    let target = target_dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join(".vlie")).unwrap();
    std::fs::create_dir_all(base.join("src")).unwrap();
    std::fs::write(base.join("src/A.java"), "class A {}").unwrap();
    std::fs::write(
        base.join(".vlie/project.json"),
        r#"{"version":2,"modules":[{"id":":m",
            "source_roots":[{"path":"src","kind":"source","language":"java"}],
            "java_module":{"kind":"source-path","name":"m"}}]}"#,
    )
    .unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &base);
    assert!(
        report
            .layout
            .rebase_header(&base.join("src"), &target, Default::default())
            .is_none()
    );
    let layout = report
        .layout
        .rebase_header(&base, &target, Default::default())
        .unwrap();
    let placement = layout
        .place(&target.join("src/New.java"), FileLanguage::Java)
        .unwrap();
    assert_eq!(
        placement.file.placement,
        Some(vlie_salsa::ModulePlacement::SourcePath {
            name: "m".into(),
            root: vlie_core::logical_path(&target.join("src")),
        })
    );
}

/// A module whose two compilations share `shared`, and each compile a
/// root of their own.
fn two_compilations(root: &Path) {
    for dir in [".vlie", "shared", "only_one", "only_two"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    let model = r#"{"version": 2, "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [
            {"path": "shared", "kind": "source", "language": "java"},
            {"path": "only_one", "kind": "source", "language": "java"},
            {"path": "only_two", "kind": "source", "language": "java"}
        ],
        "compilations": [
            {"name": "one", "source_roots": ["shared", "only_one"], "scopes": ["compile"]},
            {"name": "two", "source_roots": ["shared", "only_two"], "scopes": ["compile"]}
        ],
        "dependencies": []
    }]}"#;
    std::fs::write(root.join(".vlie/project.json"), model).unwrap();
    std::fs::write(root.join("shared/Shared.java"), "class Shared {}\n").unwrap();
    std::fs::write(root.join("only_one/OnlyOne.java"), "class OnlyOne {}\n").unwrap();
}

/// The compilation and module the database records for each of `ids`.
fn records(db: &VlieDatabase, ids: &[FileId]) -> Vec<(Option<String>, Option<String>)> {
    let compilations = db.file_compilations().unwrap();
    let modules = db.module_assignments().unwrap();
    ids.iter()
        .map(|id| {
            (
                compilations.by_file(db).get(id).map(|c| c.name.to_string()),
                modules.by_file(db).get(id).map(ToString::to_string),
            )
        })
        .collect()
}

/// An absent candidate is normal even when the file was listed before the read.
#[test]
fn only_genuine_fingerprint_read_failures_are_unreadable() {
    use std::io::ErrorKind;
    use std::path::PathBuf;

    use vlie_workspace::layout::SourceFingerprint;

    use vlie_workspace::bootstrap::SourceLayout;

    let path = PathBuf::from("A.java");
    let mut layout = SourceLayout::default();
    for kind in [
        ErrorKind::NotFound,
        ErrorKind::NotADirectory,
        ErrorKind::PermissionDenied,
    ] {
        layout.record_candidate(path.clone(), SourceFingerprint::Unreadable(kind));
        assert_eq!(
            layout.unread_candidate(&path),
            kind == ErrorKind::PermissionDenied
        );
    }
}

/// The layout places a scanned file as the scan did.
#[test]
fn the_layout_places_a_scanned_file_as_the_scan_did() {
    let tmp = tempfile::tempdir().unwrap();
    two_compilations(tmp.path());
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let layout = bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
    for path in ["shared/Shared.java", "only_one/OnlyOne.java"] {
        let file = vfs.lookup(&tmp.path().join(path)).unwrap();
        let placement = layout
            .place(vfs.file_path(file), FileLanguage::Java)
            .unwrap();
        let placed: Vec<_> = std::iter::once(&placement.file)
            .chain(&placement.views)
            .map(|claim| {
                (
                    claim.compilation.as_ref().map(|c| c.name.to_string()),
                    claim.module.as_ref().map(ToString::to_string),
                )
            })
            .collect();
        assert_eq!(placed, records(&db, &vfs.ids_of(file)), "{path}");
    }
}

/// No claim in an empty layout owns a source, nor are repeated additions
/// of the same ID allowed to grow the membership list.
#[test]
fn empty_layout_has_no_claims_and_inserts_each_unknown_file_once() {
    let layout = vlie_workspace::SourceLayout::default();
    for language in [FileLanguage::Java, FileLanguage::Kotlin] {
        assert_eq!(layout.module_at(Path::new("A.java"), language), None);
        assert!(layout.place(Path::new("A.java"), language).is_none());
        assert!(
            layout
                .source_targets_at(Path::new("A.java"), language, Default::default())
                .is_empty()
        );
    }
    let mut vfs = Vfs::new();
    let first = vfs.intern_file("A.java", FileLanguage::Java);
    let second = vfs.intern_file("B.kt", FileLanguage::Kotlin);
    let mut listed = vec![first];
    layout.insert_files(&vfs, &mut listed, &[first, second, second]);
    assert_eq!(listed, [first, second]);
    layout.insert_files(&vfs, &mut listed, &[first, second]);
    assert_eq!(listed, [first, second]);
}

/// Cloning a layout header preserves its claims and walk order but drops
/// expensive fingerprint and unread-directory state.
#[test]
fn layout_header_clone_omits_candidate_and_unread_state() {
    use std::io::ErrorKind;
    use std::path::PathBuf;
    use vlie_workspace::{SourceLayout, layout::SourceFingerprint};

    let mut source = SourceLayout::default();
    let path = PathBuf::from("A.java");
    source.record_candidate(
        path.clone(),
        SourceFingerprint::Unreadable(ErrorKind::PermissionDenied),
    );
    source.record_unread([PathBuf::from("src")]);
    let header = source.clone_header();
    assert_eq!(source.candidate_count(), 1);
    assert!(source.unread_candidate(&path));
    assert_eq!(
        source.unread_paths().collect::<Vec<_>>(),
        [Path::new("src")]
    );
    assert_eq!(header.candidate_count(), 0);
    assert!(!header.unread_candidate(&path));
    assert_eq!(header.unread_paths().count(), 0);
}

/// A linked source root changing its destination invalidates a layout.
#[cfg(unix)]
#[test]
fn source_layout_detects_a_retargeted_root_link() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().canonicalize().unwrap();
    let first = root.join("before");
    let second = root.join("after");
    let link = root.join("src");
    for dir in [&first, &second] {
        std::fs::create_dir(dir).unwrap();
    }
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::os::unix::fs::symlink(&first, &link).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":2,"modules":[{"id":":m",
        "source_roots":[{"path":"src","kind":"source","language":"java"}]}]}"#,
    )
    .unwrap();
    let scan = vlie_workspace::scan_workspace(&root, &Vfs::new().disk_reader());
    assert!(scan.layout.roots_match());
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&second, &link).unwrap();
    assert!(!scan.layout.roots_match());
}

/// The compiled root wins over an overlapping Java source path, and the
/// source path only claims Java. The catch-all can still claim Kotlin.
#[test]
fn compiled_claims_precede_overlapping_source_path_claims() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("source/compiled")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":3,"modules":[{"id":"app","path":".",
        "source_roots":[{"path":"source/compiled","kind":"source","language":"java"}],
        "compilations":[{"name":"main","source_roots":["source/compiled"],"scopes":["compile"]}],
        "compiler":{"java_compiler_args":["-sourcepath","source"]}}]}"#,
    )
    .unwrap();
    let layout = vlie_workspace::scan_workspace(&root, &Vfs::new().disk_reader()).layout;
    let compiled = layout
        .place(&root.join("source/compiled/A.java"), FileLanguage::Java)
        .unwrap();
    assert!(!compiled.on_source_path);
    assert_eq!(compiled.file.compilation.unwrap().name.as_str(), "main");
    let source_path = layout
        .place(&root.join("source/B.java"), FileLanguage::Java)
        .unwrap();
    assert!(source_path.on_source_path);
    assert!(source_path.file.compilation.is_none());
    assert_eq!(source_path.file.module.as_deref(), Some("app"));
    let kotlin = layout
        .place(&root.join("source/C.kt"), FileLanguage::Kotlin)
        .unwrap();
    assert!(!kotlin.on_source_path);
    assert!(kotlin.unbuilt);
    assert_eq!(
        layout.module_at(&root.join("source/C.kt"), FileLanguage::Kotlin),
        Some(None)
    );
}

/// Bulk insertion orders primaries before views and leaves unclaimed IDs
/// at the tail while retaining the existing members' relative order.
#[test]
fn layout_bulk_insert_orders_new_primary_view_and_unclaimed_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    two_compilations(&root);
    let mut vfs = Vfs::new();
    let layout = vlie_workspace::scan_workspace(&root, &vfs.disk_reader()).layout;
    let shared = vfs.intern_file(root.join("shared/Shared.java"), FileLanguage::Java);
    let early = vfs.intern_file(root.join("shared/A.java"), FileLanguage::Java);
    let one = vfs.intern_file(root.join("only_one/OnlyOne.java"), FileLanguage::Java);
    let two = vfs.intern_file(root.join("only_two/New.java"), FileLanguage::Java);
    let view = vfs.add_view(shared);
    let outside = vfs.intern_file(
        root.with_extension("outside").join("X.java"),
        FileLanguage::Java,
    );
    let mut members = vec![shared, one];
    layout.insert_files(
        &vfs,
        &mut members,
        &[outside, view, two, early, shared, early],
    );
    assert_eq!(members, [early, shared, one, two, view, outside]);
}

/// A large number of compilations sharing a source root keeps exactly one
/// primary and one view per compilation, in model order.
#[test]
fn source_layout_retains_all_large_compilation_set_views() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::create_dir(root.join("source")).unwrap();
    let file = root.join("source/A.kt");
    std::fs::write(&file, "class A").unwrap();
    let names: Vec<_> = (0..128).map(|i| format!("target-{i:03}")).collect();
    let compilations: Vec<_> = names
        .iter()
        .map(|name| {
            serde_json::json!({
                "name": name, "source_roots": ["source"], "scopes": ["compile"]
            })
        })
        .collect();
    let model = serde_json::json!({"version": 3, "modules": [{
        "id": ":app", "path": ".", "source_roots": [{
            "path": "source", "kind": "source", "language": "kotlin"
        }], "compilations": compilations
    }]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let scan = vlie_workspace::scan_workspace(&root, &Vfs::new().disk_reader());
    assert_eq!(scan.discovered.len(), 1);
    assert_eq!(scan.views.len(), names.len() - 1);
    let placement = scan.layout.place(&file, FileLanguage::Kotlin).unwrap();
    let actual: Vec<_> = std::iter::once(&placement.file)
        .chain(&placement.views)
        .map(|claimed| claimed.compilation.as_ref().unwrap().name.as_str())
        .collect();
    assert_eq!(actual, names);
    let observed: Vec<_> = scan
        .read_files()
        .into_iter()
        .map(|file| file.compilation.unwrap().name.to_string())
        .collect();
    assert_eq!(observed, names);
}

/// The sibling fast-path guard accepts a complete set of known relative
/// source paths but requires a fresh discovery for a newly admitted source.
#[test]
fn layout_unlisted_source_distinguishes_known_excluded_and_new_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    std::fs::create_dir_all(root.join("build/classes")).unwrap();
    let reader = Vfs::new().disk_reader();
    let layout = vlie_workspace::scan_workspace(&root, &reader).layout;
    let known = [Path::new("A.java")].into_iter().collect();
    assert!(!layout.has_unlisted_source(&root, &reader, &known));
    std::fs::write(root.join("build/classes/Ignored.java"), "class Ignored {}").unwrap();
    std::fs::write(root.join("README.md"), "not a source").unwrap();
    assert!(!layout.has_unlisted_source(&root, &reader, &known));
    let new = root.join("B.kt");
    std::fs::write(&new, "class B").unwrap();
    assert!(layout.has_unlisted_source(&root, &reader, &known));
    let both = [Path::new("A.java"), Path::new("B.kt")]
        .into_iter()
        .collect();
    assert!(!layout.has_unlisted_source(&root, &reader, &both));
    std::fs::remove_file(new).unwrap();
    assert!(!layout.has_unlisted_source(&root, &reader, &known));
}

/// A new symlink forces full discovery, even when the known file set is
/// otherwise complete and the link's contents were already indexed.
#[cfg(unix)]
#[test]
fn layout_unlisted_source_detects_symlink_uncertainty() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let path = root.join("A.java");
    std::fs::write(&path, "class A {}").unwrap();
    let reader = Vfs::new().disk_reader();
    let layout = vlie_workspace::scan_workspace(&root, &reader).layout;
    let known = [Path::new("A.java")].into_iter().collect();
    assert!(!layout.has_unlisted_source(&root, &reader, &known));
    std::os::unix::fs::symlink(&path, root.join("Alias.java")).unwrap();
    assert!(layout.has_unlisted_source(&root, &reader, &known));
}
