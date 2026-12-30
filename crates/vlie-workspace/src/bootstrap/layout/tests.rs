// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_salsa::{Db, FileId, VlieDatabase};
use vlie_vfs::{ChangeKind, FileDurability, FileLanguage, ValidatedChange, Vfs};

use crate::{apply_validated_changes, bootstrap_workspace};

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
        r#"{"version":2,"modules":[{"id":":m","source_roots":[{"path":"src","kind":"source","language":"java"}],"java_module":{"kind":"source-path","name":"m"}}]}"#,
    ).unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, &base);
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
            root: vlie_common::logical_path(&target.join("src")),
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

/// The file at `path`, created on disk after the scan, as the change
/// pipeline reports it.
fn created(vfs: &mut Vfs, path: &Path, text: &str) -> ValidatedChange {
    std::fs::write(path, text).unwrap();
    let language = FileLanguage::from_path(path);
    let file = vfs.intern_file(path, language);
    vfs.load_file(file).unwrap();
    ValidatedChange {
        file,
        new_content: vfs.content(file),
        new_hash: vfs.content_hash(file),
        kind: ChangeKind::Created,
        language,
        path: vlie_common::logical_path(vfs.file_path(file)),
        durability: FileDurability::Medium,
        undecodable: None,
    }
}

/// An absent candidate is normal even when the file was listed before the read.
#[test]
fn only_genuine_fingerprint_read_failures_are_unreadable() {
    use std::io::ErrorKind;
    use std::path::PathBuf;

    use crate::layout::SourceFingerprint;

    use super::SourceLayout;

    let path = PathBuf::from("A.java");
    let mut layout = SourceLayout::default();
    for kind in [
        ErrorKind::NotFound,
        ErrorKind::NotADirectory,
        ErrorKind::PermissionDenied,
    ] {
        layout
            .candidates
            .insert(path.clone(), SourceFingerprint::Unreadable(kind));
        assert_eq!(
            layout.unread_candidate(&path),
            kind == ErrorKind::PermissionDenied
        );
    }
}

/// REQ-9903: a compilation whose build selects files with its own
/// filter compiles those and no others of a root another compilation
/// shares, and the other compilation keeps the rest.
#[test]
fn a_compilation_filter_selects_its_files_of_a_shared_root() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::create_dir_all(tmp.path().join("src/p")).unwrap();
    let model = r#"{"version": 2, "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [
            {"path": "src", "kind": "source", "language": "java",
             "excludes": ["module-info.java"]}
        ],
        "compilations": [
            {"name": "main", "source_roots": ["src"], "scopes": ["compile"]},
            {"name": "compile-java9", "source_roots": ["src"], "scopes": ["compile"],
             "depends_on": ["main"],
             "source_filter": {"includes": ["module-info.java"]}}
        ],
        "dependencies": []
    }]}"#;
    std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();
    std::fs::write(tmp.path().join("src/module-info.java"), "module m {}\n").unwrap();
    std::fs::write(tmp.path().join("src/p/A.java"), "package p; class A {}\n").unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let compiled_by = |path: &str| -> Vec<String> {
        let file = vfs.lookup(&tmp.path().join(path)).unwrap();
        let mut names: Vec<String> = records(&db, &vfs.ids_of(file))
            .into_iter()
            .filter_map(|(compilation, _)| compilation)
            .collect();
        names.sort();
        names
    };
    assert_eq!(compiled_by("src/module-info.java"), ["compile-java9"]);
    assert_eq!(compiled_by("src/p/A.java"), ["main"]);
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

#[test]
fn unsynced_convention_sources_created_after_the_scan_are_incomplete() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
    let source_root = tmp.path().join("src/main/kotlin");
    std::fs::create_dir_all(&source_root).unwrap();
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let layout = bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
    let path = source_root.join("Fresh.kt");
    let text = "import external.Dependency\nclass Fresh(val value: Dependency)\n";
    let fresh = created(&mut vfs, &path, text);
    let file = fresh.file;
    apply_validated_changes(&mut db, &mut vfs, &layout, vec![fresh]);

    assert!(
        db.classpath_completeness()
            .unwrap()
            .is_incomplete(&db, file)
    );
    assert!(
        db.module_assignments()
            .unwrap()
            .module_of(&db, file)
            .is_some()
    );
}

/// REQ-9760: an aggregator-only reactor compiles no source. Javac
/// 27.0.1.1 at release 8 reports cant.apply.symbols, and kotlinc 2.4.20
/// at language level 2.0 reports CLASSIFIER_REDECLARATION at both
/// classifiers when compiled explicitly. The files remain indexed,
/// including those created after bootstrap.
#[test]
fn a_synced_aggregator_without_source_roots_has_no_default_build_sources() {
    for synced in [true, false] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        std::fs::write(
            root.join("pom.xml"),
            "<project><packaging>pom</packaging><profiles>\
             <profile><id>all</id><activation><activeByDefault>true</activeByDefault>\
             </activation><modules><module>child</module></modules></profile>\
             <profile><id>modern</id><activation><jdk>[11,)</jdk></activation></profile>\
             </profiles></project>",
        )
        .unwrap();
        let java = root.join("child/src/main/java");
        let kotlin = root.join("child/src/main/kotlin");
        std::fs::create_dir_all(&java).unwrap();
        std::fs::create_dir_all(&kotlin).unwrap();
        std::fs::write(root.join("child/pom.xml"), "<project/>").unwrap();
        std::fs::write(
            java.join("Calls.java"),
            "class Calls { static void pick(int v) {} static void pick(long v) {} \
             void run() { pick(true); } }",
        )
        .unwrap();
        std::fs::write(kotlin.join("First.kt"), "class Collision").unwrap();
        if synced {
            std::fs::create_dir_all(root.join(".vlie")).unwrap();
            std::fs::write(
                root.join(".vlie/project.json"),
                r#"{"version": 4, "build_system": "maven", "modules": [
                    {"id": ":", "path": ".", "source_roots": []}]}"#,
            )
            .unwrap();
        }

        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, &root);
        assert!(report.model_warning.is_none(), "{:?}", report.model_warning);
        db.set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let calls = vfs.lookup(&java.join("Calls.java")).unwrap();
        let first = vfs.lookup(&kotlin.join("First.kt")).unwrap();
        let fresh = created(
            &mut vfs,
            &kotlin.join("Second.kt"),
            "class Collision(val n: Int)",
        );
        let second = fresh.file;
        apply_validated_changes(&mut db, &mut vfs, &report.layout, vec![fresh]);

        let build = db.default_build().unwrap();
        for (file, code) in [(calls, "J11002"), (first, "K05002"), (second, "K05002")] {
            assert_eq!(
                build.builds(&db, file),
                !synced,
                "{}",
                vfs.file_path(file).display()
            );
            let source = db.lookup_file(file).unwrap();
            let diagnostics = vlie_analysis::all_diagnostics(&db, source);
            assert_eq!(
                diagnostics.iter().any(|d| d.kind.code() == code),
                !synced,
                "{}: {diagnostics:?}",
                vfs.file_path(file).display()
            );
        }
    }
}

/// REQ-9906: a file created after the scan in a root two compilations
/// share gets a view for each, in `Workspace::files` and with the module
/// and compilation the scan records for the scanned file beside it; one
/// in a root a single compilation compiles gets no view.
#[test]
fn a_file_created_after_the_scan_belongs_to_each_compilation_of_its_root() {
    let tmp = tempfile::tempdir().unwrap();
    two_compilations(tmp.path());
    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let layout = bootstrap_workspace(&mut db, &mut vfs, tmp.path()).layout;
    let scanned = vfs.lookup(&tmp.path().join("shared/Shared.java")).unwrap();
    let expected = records(&db, &vfs.ids_of(scanned));
    assert_eq!(expected.len(), 2);

    let fresh = created(
        &mut vfs,
        &tmp.path().join("shared/Fresh.java"),
        "class Fresh {}\n",
    );
    let file = fresh.file;
    let summary = apply_validated_changes(&mut db, &mut vfs, &layout, vec![fresh]);
    let ids = vfs.ids_of(file);
    assert_eq!(summary.added, ids);
    assert_eq!(records(&db, &ids), expected);
    let listed = db.workspace().unwrap().files(&db);
    assert!(ids.iter().all(|id| listed.contains(id)));
    for id in &ids {
        assert_eq!(
            db.lookup_file(*id).unwrap().content(&db).as_ref(),
            "class Fresh {}\n"
        );
    }

    let single = created(
        &mut vfs,
        &tmp.path().join("only_one/Single.java"),
        "class Single {}\n",
    );
    let file = single.file;
    apply_validated_changes(&mut db, &mut vfs, &layout, vec![single]);
    assert_eq!(
        records(&db, &vfs.ids_of(file)),
        vec![(Some("one".to_owned()), Some(":app".to_owned()))]
    );
}
