// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_item_tree::{CompilationScope, FileAstId};
use vlie_salsa::Db;
use vlie_analysis_declarations_kotlin::semantic::redeclaration::package::*;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

#[test]
fn package_collision_counts_match_pairwise_visibility_and_modifiers() {
    // Generate triples, including malformed expect-actual combinations,
    // both visibilities and same-file versus cross-file declarations.
    for a in 0..16u32 {
        for b in 0..16u32 {
            for c in 0..16u32 {
                let entries: Vec<_> = [a, b, c]
                    .into_iter()
                    .enumerate()
                    .map(|(index, bits)| {
                        (
                            FileId::new(bits & 1),
                            TopLevelProperty {
                                name: SmolStr::new_static("p"),
                                signature_key: SmolStr::default(),
                                ast_id: FileAstId(u32::try_from(index).expect("three entries")),
                                is_private: bits & 2 != 0,
                                is_expect: bits & 4 != 0,
                                is_actual: bits & 8 != 0,
                            },
                        )
                    })
                    .collect();
                let expected: Vec<_> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, (file, decl))| {
                        entries.iter().enumerate().any(|(j, (other_file, other))| {
                            j != *i
                                && (other_file == file || !other.is_private)
                                && !(decl.is_expect && other.is_actual
                                    || decl.is_actual && other.is_expect)
                        })
                    })
                    .map(|(_, (_, decl))| decl.ast_id)
                    .collect();
                let actual: Vec<_> = colliding_properties(&entries)
                    .map(|(_, decl)| decl.ast_id)
                    .collect();
                assert_eq!(actual, expected);

                let classifiers: Vec<_> = entries
                    .iter()
                    .map(|(file, decl)| {
                        (
                            *file,
                            TopLevelClassifier {
                                name: decl.name.clone(),
                                ast_id: decl.ast_id,
                                is_expect: decl.is_expect,
                                is_actual: decl.is_actual,
                            },
                        )
                    })
                    .collect();
                let expected: Vec<_> = classifiers
                    .iter()
                    .enumerate()
                    .filter(|(i, (_, decl))| {
                        classifiers.iter().enumerate().any(|(j, (_, other))| {
                            j != *i
                                && !(decl.is_expect && other.is_actual
                                    || decl.is_actual && other.is_expect)
                        })
                    })
                    .map(|(_, (_, decl))| decl.ast_id)
                    .collect();
                let actual: Vec<_> = colliding_classifiers(&classifiers)
                    .map(|(_, decl)| decl.ast_id)
                    .collect();
                assert_eq!(actual, expected);
            }
        }
    }
}

#[test]
fn package_collision_order_is_independent_of_bucket_iteration() {
    let file = FileId::new(1);
    let collision = |ast_id, name: &str| TopLevelCollision {
        ast_id: FileAstId(ast_id),
        name: SmolStr::new(name),
    };
    let entries = vec![collision(4, "Z"), collision(1, "A"), collision(2, "B")];
    let reversed = entries.iter().rev().cloned().collect();
    let first = ordered_collisions(FxHashMap::from_iter([(file, entries)]));
    let second = ordered_collisions(FxHashMap::from_iter([(file, reversed)]));
    assert_eq!(first, second);
    assert!(
        first[&file]
            .windows(2)
            .all(|pair| pair[0].ast_id.0 < pair[1].ast_id.0)
    );
}

/// Package-level redeclarations recompute when a top-level declaration in
/// the package changes, backdate without re-executing on body-only edits,
/// and invalidate emitted diagnostics in both colliding files.
#[test]
fn package_redeclarations_recompute_on_top_level_edit_and_backdate_on_body_edit() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (a, a_id) = db.add_file_at(
        "p/A.kt",
        "package p\nclass Config { fun f() = 1 }\n",
        Language::Kotlin,
    );
    let (b, b_id) = db.add_file_at("p/B.kt", "package p\nclass Other\n", Language::Kotlin);
    db.seal_workspace();

    let query = |db: &dyn Db| {
        let pkg =
            KotlinPackageScope::new(db, CompilationScope::of(db, a_id), SmolStr::new("p"));
        package_top_level_redeclarations(db, pkg)
    };
    let take_exec_count = || {
        logs.lock()
            .take()
            .unwrap_or_default()
            .iter()
            .filter(|line| line.contains("package_top_level_redeclarations("))
            .count()
    };

    *logs.lock() = Some(Vec::new());
    assert!(query(db.db()).classifiers.is_empty());
    assert_eq!(take_exec_count(), 1, "initial query must execute once");
    assert!(vlie_analysis::all_diagnostics(db.db(), a).is_empty());
    assert!(vlie_analysis::all_diagnostics(db.db(), b).is_empty());

    // Introduce a cross-file collision in B.kt: package query re-executes
    // and both A.kt and B.kt report K05002 through all_diagnostics.
    db.set_file_text(b, "package p\nclass Config\n");
    *logs.lock() = Some(Vec::new());
    let redecl = query(db.db());
    assert_eq!(
        take_exec_count(),
        1,
        "top-level edit must re-execute package query"
    );
    assert_eq!(redecl.classifiers.get(&a_id).map(|v| v.len()), Some(1));
    assert_eq!(redecl.classifiers.get(&b_id).map(|v| v.len()), Some(1));
    assert!(
        vlie_analysis::all_diagnostics(db.db(), a)
            .iter()
            .any(|d| d.kind == DiagnosticKind::KClassifierRedeclaration)
    );
    assert!(
        vlie_analysis::all_diagnostics(db.db(), b)
            .iter()
            .any(|d| d.kind == DiagnosticKind::KClassifierRedeclaration)
    );

    // Body-only edit in A.kt leaves file_top_level_summary equal, so Salsa
    // backdates package_top_level_redeclarations without re-executing it.
    db.set_file_text(a, "package p\nclass Config { fun f() = 42 }\n");
    *logs.lock() = Some(Vec::new());
    let redecl_after_body = query(db.db());
    assert_eq!(
        take_exec_count(),
        0,
        "body-only edit must backdate package_top_level_redeclarations"
    );
    assert_eq!(redecl_after_body, redecl);

    // Rename B.kt's class back: package query re-executes and both files clear.
    db.set_file_text(b, "package p\nclass Renamed\n");
    *logs.lock() = Some(Vec::new());
    assert!(query(db.db()).classifiers.is_empty());
    assert_eq!(
        take_exec_count(),
        1,
        "top-level rename must re-execute package query"
    );
    assert!(vlie_analysis::all_diagnostics(db.db(), a).is_empty());
    assert!(vlie_analysis::all_diagnostics(db.db(), b).is_empty());
}
