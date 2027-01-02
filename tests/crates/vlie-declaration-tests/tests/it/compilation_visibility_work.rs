// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The queries a visibility check runs over a large project model. How much
//! each of them does is in `visibility_allocations.rs`.

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::{SmolStr, format_smolstr};
use vlie_declaration_visibility::compilation_sees;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, FileId, ModuleAssignments, TestDb, VlieDatabase,
};

const MODULES: usize = 30;
const COMPILATIONS: usize = 8;
/// How many of the modules after it each module depends on.
const REACH: usize = 6;

fn id(module: usize, compilation: usize) -> CompilationId {
    CompilationId {
        module: format_smolstr!("m{module}"),
        name: format_smolstr!("c{compilation}"),
    }
}

/// How often `run` executes the graph query and the closure query.
fn executed(log: &Mutex<Option<Vec<String>>>, run: impl FnOnce()) -> [usize; 2] {
    *log.lock() = Some(Vec::new());
    run();
    let events = log.lock().take().expect("the log set above");
    ["compilation_graph(", "own_module_closure_of("]
        .map(|query| events.iter().filter(|event| event.contains(query)).count())
}

#[test]
fn a_check_builds_the_graph_once_and_the_readers_closure_alone() {
    let log = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(Arc::clone(&log));
    let mut by_file = BTreeMap::new();
    let mut table = BTreeMap::new();
    let mut module_of = BTreeMap::new();
    let mut edges: BTreeMap<SmolStr, Vec<SmolStr>> = BTreeMap::new();
    let mut files: BTreeMap<(usize, usize), FileId> = BTreeMap::new();
    for module in 0..MODULES {
        let targets: Vec<_> = (module + 1..=module + REACH)
            .filter(|target| *target < MODULES)
            .map(|target| id(target, 0))
            .collect();
        let depended = targets.iter().map(|target| target.module.clone());
        edges.insert(id(module, 0).module, depended.collect());
        for compilation in 0..COMPILATIONS {
            let text = format!("package p{module}; class C{module}_{compilation} {{}}");
            let (_, file) = db.add_java(&text);
            let own = id(module, compilation);
            module_of.insert(file, own.module.clone());
            by_file.insert(file, own.clone());
            files.insert((module, compilation), file);
            // Each compilation reads the one before it in its module.
            let before = compilation.checked_sub(1).map(|before| id(module, before));
            let depends_on = before.into_iter().chain(targets.clone()).collect();
            let compilation = Compilation {
                depends_on,
                ..Compilation::default()
            };
            table.insert(own, compilation);
        }
    }
    db.seal_workspace();
    let compilations = FileCompilations::new(db.db(), by_file, table);
    db.db_mut().set_file_compilations(compilations);
    let assignments = ModuleAssignments::new(db.db(), module_of, edges);
    db.db_mut().set_module_assignments(assignments);
    let db: &VlieDatabase = db.db();
    let sees = |from, to| compilation_sees(db, files[&from], files[&to]);

    let first = executed(&log, || assert!(sees((0, 7), (1, 0))));
    assert_eq!(first, [1, 1]);

    let reused = executed(&log, || {
        assert!(sees((0, 7), (0, 0)));
        assert!(!sees((0, 7), (10, 0)));
        assert!(sees((0, 7), (6, 0)));
    });
    assert_eq!(reused, [0, 0]);

    // Another reader walks its own module over the same graph.
    let another = executed(&log, || {
        assert!(sees((20, 7), (25, 0)));
        assert!(!sees((20, 7), (0, 0)));
    });
    assert_eq!(another, [0, 1]);
}
