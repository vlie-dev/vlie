// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::ImportItem;

use vlie_declaration_resolution::{StarImportSource, file_import_map, import_map_with};
use vlie_salsa::TestDb;

#[test]
fn empty_star_import_does_not_add_unnamed_package() {
    let mut db = TestDb::new();
    let (sf, _) = db.add_java("package bar; class X {}");
    db.seal_workspace();
    let map = import_map_with(db.db(), sf, &[ImportItem::Star { path: Box::new([]) }]);
    let has_unnamed = map.on_demand.iter().any(|star| {
        matches!(
            &star.source,
            StarImportSource::Package(pkg) if pkg.segments().is_empty()
        )
    });
    assert!(
        !has_unnamed,
        "an empty star import must not push an unnamed-package on-demand source"
    );
}

/// How many query results `file_import_map` reads for one import of `depth`
/// segments, in a workspace that declares `p.C0.C1...` as deep as that.
/// Salsa announces each read before it answers from its memo or runs.
fn reads_of_import(path: &str, depth: usize, kind: DiagnosticKind) -> usize {
    let mut decl = String::from("package p;\n");
    for i in 0..depth {
        let nested = if i == 0 { "" } else { "static " };
        decl.push_str(&format!("public {nested}class C{i} {{\n"));
    }
    decl.push_str(&"}\n".repeat(depth));
    let reads = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&reads);
    let mut db = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillCheckCancellation) {
            seen.fetch_add(1, Ordering::Relaxed);
        }
    });
    db.add_java(&decl);
    let (file, _) = db.add_java(&format!("package q;\nimport {path}.*;\nclass Use {{}}"));
    db.seal_workspace();
    // What the map needs whatever the import says.
    vlie_item_tree::queries::item_tree(db.db(), file);
    reads.store(0, Ordering::Relaxed);
    let map = file_import_map(db.db(), file);
    assert!(
        map.diagnostics.iter().any(|d| d.kind == kind),
        "{path}: {:?}",
        map.diagnostics
    );
    reads.load(Ordering::Relaxed)
}

#[test]
fn an_import_of_a_missing_member_reads_each_owner_once() {
    let nested = |depth: usize| {
        let owners: String = (0..depth - 2).map(|i| format!(".C{i}")).collect();
        reads_of_import(
            &format!("p{owners}.Missing"),
            depth,
            DiagnosticKind::UnresolvedImport,
        )
    };
    let package = |depth: usize| {
        let names: Vec<String> = (0..depth).map(|i| format!("a{i}")).collect();
        reads_of_import(&names.join("."), depth, DiagnosticKind::PackageDoesNotExist)
    };
    // Twice the depth adds at most twice the reads. Resolving every prefix
    // from its start would add four times as many.
    // A path of packages reads no type, so its depth adds nothing.
    for (path, grows, reads) in [
        ("nested", true, [10, 20, 40].map(nested)),
        ("package", false, [10, 20, 40].map(package)),
    ] {
        let [few, more, most] = reads;
        assert_eq!(few < more, grows, "{path}: {reads:?}");
        assert!(most - more <= 2 * (more - few), "{path}: {reads:?}");
    }
}
