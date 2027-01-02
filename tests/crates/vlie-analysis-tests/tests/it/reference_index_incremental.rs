// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_references::references::file_references;
use vlie_core::Language;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;

#[salsa::tracked(returns(copy))]
fn external_uses(db: &dyn Db, declaring: SourceFile, reader: SourceFile) -> usize {
    let index = file_references(db, reader);
    index
        .iter()
        .filter(|(symbol, _)| {
            vlie_analysis_symbols::navigation::def_location(db, symbol)
                .is_some_and(|location| location.file == declaring.file_id(db))
        })
        .map(|(_, refs)| refs.len())
        .sum()
}

#[test]
fn diagnostic_stage_reads_and_revalidates_another_files_index() {
    let mut db = TestDb::new();
    let (declaring, _) = db.add_file_at(
        "Target.java",
        "class Target { static void work() {} }",
        Language::Java,
    );
    let (reader, _) = db.add_file_at(
        "Reader.java",
        "class Reader { void f() { Target.work(); } }",
        Language::Java,
    );
    db.seal_workspace();
    let count = external_uses(db.db(), declaring, reader);
    assert!(count >= 1);
    db.set_file_text(reader, "class Reader { void f() {} }");
    assert_eq!(external_uses(db.db(), declaring, reader), 0);
}
