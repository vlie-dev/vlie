// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, java};
use vlie_declaration_index::resolve_type_id;
use vlie_inference_receiver_lookup::java_accessor_shapes::{
    declares_function, has_accessor_shape, kotlin_side_of_mapped,
};

#[test]
fn getter_candidate_rejects_static_generic_wrong_arity_and_non_method() {
    let (fixture, file) = java(
        "class X { int getA() { return 1; } static int getB() { return 1; } <T> T getC() { return null; } int getD(int i) { return i; } int field; }",
    );
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = resolve_type_id(db, "", "X").unwrap();
    let decl = ctx.type_decl(owner);
    for (index, expected) in [(0, true), (1, false), (2, false), (3, false), (4, false)] {
        let member = decl.member(db, index).expect("declared member");
        assert_eq!(
            has_accessor_shape(&ctx, owner, &member, 0),
            expected,
            "member {index}"
        );
    }
    let setter_shape = decl.member(db, 3).unwrap();
    assert!(has_accessor_shape(&ctx, owner, &setter_shape, 1));
    assert!(declares_function(&ctx, owner, "getA"));
    assert!(!declares_function(&ctx, owner, "field"));
    assert!(kotlin_side_of_mapped(&ctx, owner).is_none());
}

#[test]
fn java_mapping_resolves_known_kotlin_builtins_and_rejects_nonmapped_names() {
    use crate::fixture::nominal;
    let mut fixture = vlie_test_mocks::TestDb::new();
    fixture.add_kotlin("package kotlin\nclass String");
    let (_, file) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let mapped = kotlin_side_of_mapped(&ctx, nominal(db, "java.lang", "String"))
        .expect("modeled Kotlin String");
    assert_eq!(mapped.fqn(db).display(), "kotlin.String");
    assert!(kotlin_side_of_mapped(&ctx, nominal(db, "java.lang", "Thread")).is_none());
    assert!(
        kotlin_side_of_mapped(&ctx, nominal(db, "java.lang", &"LongName".repeat(12))).is_none()
    );
}
