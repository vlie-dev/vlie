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
