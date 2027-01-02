// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes around a class that is a member of another one in a body.

use crate::common::local;
use vlie_declaration_resolution::hierarchy::body_scopes;
use vlie_salsa::TestDb;

#[test]
fn the_scopes_of_deeply_nested_body_classes_end_at_the_class_of_the_file() {
    // Each class is a member of the one before it, all in one body.
    const DEPTH: usize = 40;
    let mut nested = String::new();
    for depth in (0..DEPTH).rev() {
        nested = format!("class L{depth} {{ {nested} }}");
    }
    let (mut db, file) = TestDb::single_java(&format!("class Host {{ void f() {{ {nested} }} }}"));
    db.seal_workspace();
    let db = db.db();
    for depth in [0, 1, DEPTH - 1] {
        let owner = local(db, file, &format!("L{depth}"));
        let (func, _) = vlie_hir_queries::declaring_body(db, owner).expect("a body class");
        let mut expected: Vec<_> = (0..depth)
            .rev()
            .map(|outer| local(db, file, &format!("L{outer}")))
            .collect();
        expected.push(crate::common::class(db, "Host"));
        assert_eq!(body_scopes(db, func, owner), expected, "L{depth}");
    }
}
