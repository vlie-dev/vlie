// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_semantic_context::semantic::{
    SemanticContext, anonymous_class_at, anonymous_classes,
};

#[test]
fn anonymous_creations_are_indexed_once_per_context() {
    let mut source = String::from(
        "enum E { ONE {}, TWO {} } class C { Object field = new Object() {}; void run() {",
    );
    for _ in 0..64 {
        source.push_str("new Object() {};");
    }
    source.push_str("} }");
    let (mut db, file) = vlie_test_mocks::TestDb::single_java(&source);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let classes = anonymous_classes(&cx);
    assert_eq!(classes.len(), 67);
    let again = anonymous_classes(&cx);
    assert_eq!(
        classes.as_ptr(),
        again.as_ptr(),
        "reuse the declaration order"
    );
    for anonymous in classes {
        let found = anonymous_class_at(&cx, anonymous.at).expect("position lookup");
        assert!(std::ptr::eq(found, anonymous));
        let body = vlie_hir_queries::function_body(cx.db(), found.declaring);
        let expr = found.creation.expect("anonymous creation");
        assert!(matches!(
            &body.body.exprs[expr],
            vlie_hir_queries::Expr::NewAnonymous { anonymous_type_id, .. }
                if *anonymous_type_id == found.class
        ));
    }
}
