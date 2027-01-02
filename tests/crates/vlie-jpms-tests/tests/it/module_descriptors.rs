// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Descriptor merging for a module declared by only test compilations.
use crate::graphs::compilation_id;
use std::collections::{BTreeMap, BTreeSet};
use vlie_core::Language;
use vlie_jpms::module_graph;
use vlie_salsa::{Compilation, FileCompilations};

/// REQ-2856: a module only test compilations declare has their
/// descriptors as what other modules read.
#[test]
fn a_module_only_tests_declare_keeps_their_directives() {
    let mut db = vlie_salsa::TestDb::new();
    let (_, file) = db.add_file_at(
        "t/module-info.java",
        "module t { requires java.sql; exports t.kit; }\n",
        Language::Java,
    );
    db.seal_workspace();
    let id = compilation_id(":t/test");
    let table = FileCompilations::builder(
        BTreeMap::from([(file, id.clone())]),
        BTreeMap::from([(id.clone(), Compilation::default())]),
    )
    .tests(BTreeSet::from([id]))
    .new(db.db());
    db.db_mut().set_file_compilations(table);
    let graph = module_graph(db.db());
    let node = graph
        .modules
        .iter()
        .find(|module| module.name == "t")
        .unwrap();
    assert_eq!(node.requires[0].name, "java.sql");
    assert_eq!(node.exports[0].package, "t.kit");
    assert!(node.descriptors[0].test);
}
