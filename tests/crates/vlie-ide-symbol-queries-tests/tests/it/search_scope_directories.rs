// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use vlie_core::Language;
use vlie_ide_symbol_queries::SearchScope;
use vlie_test_mocks::TestDb;

#[test]
fn a_file_is_under_its_directories_only() {
    let mut db = TestDb::new();
    let good = db
        .add_file_at("/w/core/src/p/A.java", "class A {}", Language::Java)
        .1;
    let sibling = db
        .add_file_at("/w/core/src/A.java", "class B {}", Language::Java)
        .1;
    db.add_file_at("/w/core/srcgen/p/A.java", "class C {}", Language::Java);
    db.add_file_at("/w/core/src", "class D {}", Language::Java);
    db.seal_workspace();
    for root in ["/w/core/src", "/w/core/src/"] {
        let files = SearchScope::SourceRoot(PathBuf::from(root))
            .files(db.db())
            .unwrap();
        assert_eq!(
            files,
            [good, sibling]
                .into_iter()
                .collect::<rustc_hash::FxHashSet<_>>()
        );
    }
}
