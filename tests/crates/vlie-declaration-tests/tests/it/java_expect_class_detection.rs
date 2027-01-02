// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use vlie_salsa::{Compilation, CompilationId, FileCompilations};
use vlie_test_mocks::TestDb;

use vlie_declaration_index::actuals::has_expect_classes;

fn id(name: &str) -> CompilationId {
    CompilationId {
        module: "app".into(),
        name: name.into(),
    }
}

fn sets(jvm_refines: &[&str]) -> BTreeMap<CompilationId, Compilation> {
    let refining = |parents: &[&str]| Compilation {
        kmp_depends_on: parents.iter().map(|parent| id(parent)).collect(),
        ..Compilation::default()
    };
    BTreeMap::from([
        (id("common"), refining(&[])),
        (id("jvm"), refining(jvm_refines)),
        (id("native"), refining(&["common"])),
    ])
}

#[test]
fn java_files_in_shared_source_set_have_no_expect_classes() {
    let mut fixture = TestDb::new();
    let (_, common) = fixture.add_java("package p; public class C {}");
    let (_, jvm) = fixture.add_kotlin("package p\nclass D");
    fixture.seal_workspace();
    let by_file = [(common, id("common")), (jvm, id("jvm"))];
    let table = FileCompilations::new(fixture.db(), by_file.into(), sets(&["common"]));
    fixture.db_mut().set_file_compilations(table);
    assert!(!has_expect_classes(fixture.db()));
}
