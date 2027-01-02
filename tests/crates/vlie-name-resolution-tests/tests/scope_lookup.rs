// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The counted work of name lookup (REQ-7424, REQ-8554, REQ-2508).
//!
//! The work counters are process-wide, so these tests run as their own binary
//! and one at a time, where no other test can raise a count meanwhile.

use vlie_test_support as _;

use parking_lot::Mutex;
use vlie_hir_queries::{BodyWithSourceMap, Expr, FunctionLoc, ItemLoc, ScopeIdx, function_body};
use vlie_name_completion::{CompletionCandidateKind, visible_names_at};
use vlie_name_resolution::{
    Namespace, ResolvedName, WrittenFacts, file_import_map, resolve_name_in_body,
};
use vlie_test_mocks::TestDb;

/// Held by each test while it reads the counters.
static COUNTERS: Mutex<()> = Mutex::new(());

#[derive(Debug)]
struct Work {
    names: u64,
    enumerations: u64,
    probes: u64,
    layers: u64,
}

fn work() -> Work {
    let counts = vlie_name_resolution::counters::snapshot();
    let hir = vlie_hir_queries::counters::snapshot();
    let count = |name| {
        counts
            .iter()
            .chain(&hir)
            .find(|c| c.name == name)
            .expect("invariant: the resolution counters are registered")
            .value
    };
    Work {
        names: count("names_resolved"),
        enumerations: count("scopes_enumerated"),
        probes: count("scope_probes"),
        layers: count("nonlocal_lookups"),
    }
}

fn measure(n: usize) -> Work {
    // Repeated declarations model a block being edited. None is in scope
    // in the sibling, where x denotes the field. Each vN is a distinct local.
    let shadows: String = (0..n).map(|i| format!("int x = {i};\n")).collect();
    let locals: String = (0..n).map(|i| format!("int v{i} = {i};\n")).collect();
    let uses: String = (0..n).map(|i| format!("x = v{i};\n")).collect();
    let source =
        format!("class A {{ int x; void f() {{ {{\n{shadows}}} {{\n{locals}{uses}}} }} }}");
    let (mut db, file) = TestDb::single_java(&source);
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 1);
    let body = function_body(db, func);
    let map = vlie_name_resolution::import_map::file_import_map(db, file);
    let before = work();
    let mut uses = 0;
    for (id, expr) in body.body.exprs.iter() {
        let Expr::Path(path) = expr else { continue };
        let name = &path.segments[0];
        let scope = body.scopes.expr_scopes[&id];
        let found = resolve_name_in_body(
            db,
            &map,
            func,
            &body,
            scope,
            name,
            Namespace::Value,
            &WrittenFacts,
        );
        if name == "x" {
            assert!(matches!(
                found.as_slice(),
                [ResolvedName::Member {
                    member_index: 0,
                    ..
                }]
            ));
        } else {
            let [ResolvedName::Local(binding)] = found.as_slice() else {
                panic!("{name}: {found:?}");
            };
            assert_eq!(body.body.bindings[*binding].name, *name);
        }
        if uses < 2 {
            let visible =
                visible_names_at(db, func, scope, Namespace::Value, Some("x"), &WrittenFacts);
            assert_eq!(visible.len(), 1);
        }
        uses += 1;
    }
    assert_eq!(uses, 2 * n);
    let after = work();
    Work {
        names: after.names - before.names,
        enumerations: after.enumerations - before.enumerations,
        probes: after.probes - before.probes,
        layers: after.layers - before.layers,
    }
}

#[test]
fn doubling_the_body_keeps_lookup_work_linear() {
    let _counters = COUNTERS.lock();
    let small = measure(256);
    let large = measure(512);
    for (n, work) in [(256, &small), (512, &large)] {
        assert_eq!(work.names, 2 * n, "{work:?}");
        assert_eq!(work.enumerations, 1, "{work:?}");
        assert_eq!(work.layers, 1, "{work:?}");
        assert!(work.probes >= n && work.probes <= 6 * n, "{work:?}");
    }
    assert!(
        large.probes <= 2 * small.probes + 8,
        "{small:?} vs {large:?}"
    );
}

fn path_expr_scope<'db>(bws: &BodyWithSourceMap<'db>, ident: &str) -> ScopeIdx<'db> {
    bws.body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Path(p) if p.segments.first().is_some_and(|s| s.as_str() == ident) => Some(
                bws.scopes
                    .expr_scopes
                    .get(&id)
                    .copied()
                    .unwrap_or(bws.scopes.root),
            ),
            _ => None,
        })
        .expect("expected path expression for identifier")
}

fn resolve_type<'db>(
    db: &'db TestDb,
    map: &vlie_name_resolution::FileImportMap<'db>,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    scope: ScopeIdx<'db>,
    name: &str,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    resolve_name_in_body(
        db.db(),
        map,
        func,
        body,
        scope,
        name,
        Namespace::Type,
        &WrittenFacts,
    )
}

#[test]
fn negative_dependency_invalidates_scope_answers_memo_when_new_file_is_added() {
    let _counters = COUNTERS.lock();
    let mut db = TestDb::new();
    let (j_sf, _) = db.add_java("package p; class User { void m() { Object x = Added; } }");
    let (k_sf, _) = db.add_kotlin("package p\nfun use() { val x = Added }");
    db.seal_workspace();

    let nonlocal_lookups = || work().layers;

    // Query at the actual `Expr::Path("Added")` scope so `scope_answers` holds
    // the negative entry in both Java and Kotlin, and verify the second lookup
    // hits the memo (zero additional `nonlocal_lookups`).
    for (label, sf) in [("Java", j_sf), ("Kotlin", k_sf)] {
        let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let bws = function_body(db.db(), func);
        let map = file_import_map(db.db(), sf);
        let scope = path_expr_scope(&bws, "Added");

        let before = nonlocal_lookups();
        assert!(resolve_type(&db, &map, func, &bws, scope, "Added").is_empty());
        let after_first = nonlocal_lookups();
        assert!(
            after_first > before,
            "{label}: first lookup should populate scope_answers"
        );
        assert!(resolve_type(&db, &map, func, &bws, scope, "Added").is_empty());
        let after_second = nonlocal_lookups();
        assert_eq!(
            after_second, after_first,
            "{label}: second lookup at Expr::Path scope must hit memoized scope_answers"
        );
        assert!(
            !visible_names_at(
                db.db(),
                func,
                scope,
                Namespace::Type,
                Some("Added"),
                &WrittenFacts
            )
            .iter()
            .any(|c| c.name == "Added")
        );
    }

    db.add_java("package p; public class Added {}");
    db.seal_workspace();

    for (label, sf) in [("Java", j_sf), ("Kotlin", k_sf)] {
        let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
        let bws = function_body(db.db(), func);
        let map = file_import_map(db.db(), sf);
        let scope = path_expr_scope(&bws, "Added");
        assert!(
            matches!(
                resolve_type(&db, &map, func, &bws, scope, "Added").as_slice(),
                [ResolvedName::Type(_)]
            ),
            "{label}: memoized negative scope_answers must invalidate after adding file"
        );
        assert!(
            visible_names_at(
                db.db(),
                func,
                scope,
                Namespace::Type,
                Some("Added"),
                &WrittenFacts,
            )
            .iter()
            .any(|c| c.name == "Added" && matches!(c.kind, CompletionCandidateKind::Type(_))),
            "{label}: visible_names_in_scope must invalidate after adding file"
        );
    }
}
