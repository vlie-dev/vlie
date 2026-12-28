// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Process-isolated work-counter benchmark for REQ-7424 and REQ-8554.

use vlie_hir::{Expr, FunctionLoc, ItemLoc, function_body};
use vlie_resolve::{Namespace, ResolvedName, WrittenFacts, resolve_name_in_body, visible_names_at};
use vlie_salsa::TestDb;

#[derive(Debug)]
struct Work {
    names: u64,
    enumerations: u64,
    probes: u64,
    layers: u64,
}

fn work() -> Work {
    let counts = vlie_resolve::counters::snapshot();
    let hir = vlie_hir::counters::snapshot();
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
    let map = vlie_resolve::import_map::file_import_map(db, file);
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
