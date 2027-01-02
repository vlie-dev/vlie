// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{applied, context, kotlin, nominal};
use vlie_declaration_index::resolve_type_id;
use vlie_inference_receiver_lookup::convention_receiver_context::*;
use vlie_type_model::{PrimitiveType, Type};

#[test]
fn boolean_convention_requires_nonnull_boolean() {
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    assert!(is_boolean(
        &ctx,
        Type::new_primitive(db, PrimitiveType::Boolean)
    ));
    assert!(!is_boolean(
        &ctx,
        Type::new_primitive(db, PrimitiveType::Int)
    ));
    for (package, name) in [("java.lang", "Boolean"), ("kotlin", "Boolean")] {
        let ty = applied(db, nominal(db, package, name), &[]);
        assert!(is_boolean(&ctx, ty));
        assert!(!is_boolean(&ctx, ty.or_null(db)));
    }
    assert!(!is_boolean(&ctx, Type::new_error(db)));
}

#[test]
fn member_convention_checks_kind_index_and_name() {
    let (fixture, file) = kotlin("class C { fun next() = 1; val count = 0 }\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = resolve_type_id(db, "", "C").unwrap();
    assert!(member_is_method_named(&ctx, owner, 0, "next"));
    assert!(!member_is_method_named(&ctx, owner, 0, "other"));
    assert!(!member_is_method_named(&ctx, owner, 1, "count"));
    assert!(!member_is_method_named(&ctx, owner, u32::MAX, "next"));
    let rebuilt = body_context(db, ctx.func).expect("known body");
    assert_eq!(rebuilt.func, ctx.func);
}
