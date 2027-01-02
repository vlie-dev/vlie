// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use parking_lot::Mutex;
use salsa::Setter;
use vlie_salsa::ModuleAssignments;
use vlie_test_mocks::TestDb;

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_item_tree::{SymbolUnit, symbol_units, unit_files};
use vlie_salsa::Db;

#[salsa::tracked(returns(copy))]
fn partition_file_count<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> usize {
    unit_files(db, unit).len()
}

#[test]
fn moving_a_file_backdates_the_unaffected_module_partition() {
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut fixture = TestDb::with_logs(logs.clone());
    let (_, java) = fixture.add_java("class A {}");
    let (_, kotlin) = fixture.add_kotlin("class B");
    let (_, loose) = fixture.add_java("class C {}");
    fixture.seal_workspace();
    let assignments = ModuleAssignments::new(
        fixture.db(),
        BTreeMap::from([(java, "java".into()), (kotlin, "kotlin".into())]),
        BTreeMap::new(),
    );
    fixture.db_mut().set_module_assignments(assignments);
    let snapshot =
        |db: &dyn Db, name: &str| unit_files(db, SymbolUnit::new(db, SmolStr::new(name)));
    let before = snapshot(fixture.db(), "java");
    assert_eq!(&*before, &[java]);
    assert_eq!(&*snapshot(fixture.db(), ""), &[loose]);
    let count =
        |db: &dyn Db, name: &str| partition_file_count(db, SymbolUnit::new(db, SmolStr::new(name)));
    assert_eq!(count(fixture.db(), "java"), 1);
    assert_eq!(count(fixture.db(), "kotlin"), 1);
    logs.lock().as_mut().unwrap().clear();
    assignments
        .set_by_file(fixture.db_mut())
        .to(BTreeMap::from([
            (java, "java".into()),
            (kotlin, "kotlin".into()),
            (loose, "kotlin".into()),
        ]));
    let db = fixture.db();
    assert_eq!(&*before, &*snapshot(db, "java"));
    assert_eq!(count(db, "java"), 1);
    {
        let logs = logs.lock();
        let executed = logs.as_ref().unwrap();
        assert!(
            !executed
                .iter()
                .any(|entry| entry.contains("partition_file_count")),
            "{executed:#?}"
        );
    }
    assert_eq!(count(db, "kotlin"), 2);
    assert_eq!(&*snapshot(db, "kotlin"), &[kotlin, loose]);
    assert!(snapshot(db, "").is_empty());
    assert_eq!(
        symbol_units(db)
            .iter()
            .map(|unit| unit.module(db).as_str())
            .collect::<Vec<_>>(),
        ["java", "kotlin"]
    );
}
