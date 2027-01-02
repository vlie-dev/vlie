// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How much a visibility check does as the project model grows, by how
//! often it allocates. A binary of its own, because it installs an
//! allocator that counts.

use vlie_test_support as _;

use std::collections::BTreeMap;

use smol_str::format_smolstr;
use vlie_declaration_visibility::compilation_sees;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, FileId, ModuleAssignments, TestDb};
use vlie_test_support::allocations::{CountingAllocator, allocations_in};

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn id(module: usize, compilation: usize) -> CompilationId {
    CompilationId {
        module: format_smolstr!("m{module}"),
        name: format_smolstr!("c{compilation}"),
    }
}

/// A model of `modules` modules of `compilations` compilations. Each reads
/// the one before it in its module, and the first compilation of the next
/// module. The files are those of the last compilation of the first module,
/// and of the first one of the second and the last.
fn model(modules: usize, compilations: usize) -> (TestDb, [FileId; 3]) {
    let mut db = TestDb::new();
    let places = [(0, compilations - 1), (1, 0), (modules - 1, 0)];
    let files = places.map(|_| db.add_java("class C {}").1);
    let mut table = BTreeMap::new();
    for module in 0..modules {
        for at in 0..compilations {
            let before = at.checked_sub(1).map(|before| id(module, before));
            let next = (module + 1 < modules).then(|| id(module + 1, 0));
            let compilation = Compilation {
                depends_on: before.into_iter().chain(next).collect(),
                ..Compilation::default()
            };
            table.insert(id(module, at), compilation);
        }
    }
    let owners = files.iter().copied().zip(places);
    let by_file: BTreeMap<_, _> = owners
        .map(|(file, (module, compilation))| (file, id(module, compilation)))
        .collect();
    let module_of = by_file
        .iter()
        .map(|(file, id)| (*file, id.module.clone()))
        .collect();
    let stated = (0..modules)
        .map(|module| (id(module, 0).module, Vec::new()))
        .collect();
    db.seal_workspace();
    let table = FileCompilations::new(db.db(), by_file, table);
    db.db_mut().set_file_compilations(table);
    let modules = ModuleAssignments::new(db.db(), module_of, stated);
    db.db_mut().set_module_assignments(modules);
    (db, files)
}

/// The allocations of the first check over a model, which builds the graph
/// and the reader's closure, and of a later one.
fn checks(modules: usize, compilations: usize) -> (usize, usize) {
    let (db, [reader, next, last]) = model(modules, compilations);
    let db = db.db();
    let (sees, first) = allocations_in(|| compilation_sees(db, reader, next));
    assert!(sees);
    assert!(!compilation_sees(db, reader, last));
    let (sees, later) = allocations_in(|| compilation_sees(db, reader, next));
    assert!(sees);
    (first, later)
}

/// Initial allocation growth is proportional to the module graph size.
#[test]
fn initial_graph_allocations_grow_with_the_module_count() {
    let [small, large] = [20, 80].map(|modules| checks(modules, 4).0);
    assert!(small > 20 * 4, "the count sees the graph: {small}");
    assert!(large <= small * 5, "{small} allocations grew to {large}");
}

/// A warm read allocates the same amount across different numbers of
/// matching edges.
#[test]
fn warm_check_allocations_do_not_grow_with_matching_edges() {
    let [few, many] = [4, 64].map(|compilations| checks(3, compilations).1);
    assert_eq!(few, many);
}
