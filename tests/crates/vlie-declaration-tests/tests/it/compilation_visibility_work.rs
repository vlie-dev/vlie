// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_declaration_visibility::compilation_scope::{
    compilation_sees, edge_visit_counters, reset_edge_visit_counters,
};
use vlie_salsa::TestDb;

#[test]
fn compilation_visibility_closures_are_linear_and_lazy() {
    use std::collections::BTreeMap;

    let mut db = TestDb::new();
    let modules_count = 30usize;
    let comps_per_module = 8usize;
    let mut by_file = BTreeMap::new();
    let mut table = BTreeMap::new();
    let mut module_by_file = BTreeMap::new();
    let mut module_deps = BTreeMap::new();
    let mut files = Vec::new();
    let mut total_edges = 0usize;

    let comp_id = |m: usize, c: usize| vlie_salsa::CompilationId {
        module: smol_str::format_smolstr!("m{m}"),
        name: smol_str::format_smolstr!("c{c}"),
    };

    for m in 0..modules_count {
        let mod_name = smol_str::format_smolstr!("m{m}");
        let mut deps_for_module = Vec::new();
        // Each module depends on up to 6 later modules.
        for offset in 1..=6 {
            if m + offset < modules_count {
                deps_for_module.push(smol_str::format_smolstr!("m{}", m + offset));
            }
        }
        module_deps.insert(mod_name.clone(), deps_for_module);

        for c in 0..comps_per_module {
            let (_, file_id) = db.add_java(&format!("package p{m}; class C_{m}_{c} {{}}"));
            let id = comp_id(m, c);
            by_file.insert(file_id, id.clone());
            module_by_file.insert(file_id, mod_name.clone());
            if c == 0 || c == comps_per_module - 1 {
                files.push((m, c, file_id));
            }

            let mut depends_on = Vec::new();
            // Same-module chain: c -> c-1 -> ... -> 0.
            if c > 0 {
                depends_on.push(comp_id(m, c - 1));
            }
            // Cross-module edges from every compilation to the module's cross-module targets.
            for offset in 1..=6 {
                if m + offset < modules_count {
                    depends_on.push(comp_id(m + offset, 0));
                }
            }
            total_edges += depends_on.len();
            table.insert(
                id,
                vlie_salsa::Compilation {
                    depends_on,
                    ..Default::default()
                },
            );
        }
    }
    db.seal_workspace();

    let compilations = vlie_salsa::FileCompilations::new(db.db(), by_file, table);
    db.db_mut().set_file_compilations(compilations);
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), module_by_file, module_deps);
    db.db_mut().set_module_assignments(assignments);

    let file_of = |m: usize, c: usize| {
        files
            .iter()
            .find(|&&(fm, fc, _)| fm == m && fc == c)
            .unwrap()
            .2
    };

    reset_edge_visit_counters();
    // Query a single cross-module visibility check from (m0, c7) to (m1, c0).
    assert!(compilation_sees(db.db(), file_of(0, 7), file_of(1, 0)));
    let (graph_visits, closure_visits) = edge_visit_counters();

    // Graph build is strictly linear O(V + E).
    assert_eq!(graph_visits, total_edges);
    // Lazy closure only walks m0's own 7 same-module edges plus at most 1 matching
    // cross-module edge to m1 (stops at the first visible edge).
    assert_eq!(
        closure_visits, 8,
        "expected only m0's 7 same-module edges + 1 matching cross-module edge, got {closure_visits}"
    );

    // Subsequent queries reuse memoized compilation_graph and m0's closure.
    reset_edge_visit_counters();
    assert!(compilation_sees(db.db(), file_of(0, 7), file_of(0, 0)));
    assert!(!compilation_sees(db.db(), file_of(0, 7), file_of(10, 0)));
    assert!(compilation_sees(db.db(), file_of(0, 7), file_of(6, 0)));
    let (graph_visits_2, closure_visits_2) = edge_visit_counters();
    assert_eq!(graph_visits_2, 0);
    // Only the single matching cross-module edge to m6 is visited (m10 has no edges from m0).
    assert_eq!(closure_visits_2, 1);

    // Unrelated module m20 still sees its own dependency m25 and not m0.
    assert!(compilation_sees(db.db(), file_of(20, 7), file_of(25, 0)));
    assert!(!compilation_sees(db.db(), file_of(20, 7), file_of(0, 0)));
}
