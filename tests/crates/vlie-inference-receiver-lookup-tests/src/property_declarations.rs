// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, java, kotlin};
use vlie_inference_receiver_lookup::property_declarations::*;

#[test]
fn ordinary_functions_and_java_methods_are_not_property_bodies() {
    let (fixture, file) = kotlin("fun f() {}");
    let ctx = context(fixture.db(), file, 0, 0);
    assert!(property_under_inference(&ctx).is_none());
    assert_eq!(accessor_setter(&ctx), None);
    let (fixture, file) = java("class X { int f() { return 1; } }");
    let ctx = context(fixture.db(), file, 0, 0);
    assert!(property_under_inference(&ctx).is_none());
    assert_eq!(accessor_setter(&ctx), None);
}

#[test]
fn initializer_property_owns_its_typing_body() {
    let (fixture, file) = kotlin("val p = 1");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let property = property_under_inference(&ctx).expect("property initializer");
    assert!(property.has_value());
    let source = db.lookup_file(file).unwrap();
    let loc = vlie_declaration_types::ItemLoc::top_level(0);
    assert_eq!(typing_body(db, source, &loc, 0, &property), Some(ctx.func));
    assert_eq!(accessor_setter(&ctx), None);
}

#[test]
fn getter_body_supplies_omitted_type_but_explicit_type_stops_typing() {
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_inference_receiver_lookup::convention_receiver_context::body_context;
    let (fixture, file) = kotlin(
        "val inferred get() = 1\nval explicit: Int get() = 2\nvar both: Int get() = 3; set(value) {} ",
    );
    let db = fixture.db();
    let sf = db.lookup_file(file).unwrap();
    for (index, expected) in [(0, true), (1, false), (2, false)] {
        let loc = ItemLoc::top_level(index);
        let getter = FunctionLoc::accessor(db, file, loc.clone(), 0, false);
        let ctx = body_context(db, getter).expect("getter context");
        let property = property_under_inference(&ctx).expect("getter's owning property");
        assert_eq!(accessor_setter(&ctx), Some(false));
        assert_eq!(
            typing_body(db, sf, &loc, 0, &property),
            expected.then_some(getter)
        );
        assert_eq!(
            omitted_property_body(db, ctx.view, sf, &loc, 0),
            expected.then_some(getter)
        );
        let declared = if expected {
            getter
        } else {
            FunctionLoc::of_member(db, file, loc.clone(), 0)
        };
        assert_eq!(
            declared_member_function(db, ctx.view, sf, &loc, 0),
            declared
        );
    }
    let setter = FunctionLoc::accessor(db, file, ItemLoc::top_level(2), 0, true);
    let ctx = body_context(db, setter).expect("setter context");
    assert_eq!(accessor_setter(&ctx), Some(true));
    assert!(property_under_inference(&ctx).is_some());
}

#[test]
fn omitted_member_type_without_result_does_not_record_an_edge() {
    use crate::fixture::kotlin;
    use vlie_item_tree::TypeRef;
    let (fixture, file) = kotlin("class C { val p = 1 }\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    assert_eq!(omitted_member_type(&ctx, owner, 0, &TypeRef::Error), None);
    let (result, _) = ctx.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    assert!(result.implicit_returns_read().is_empty());
}

#[test]
fn scripted_omitted_member_type_records_only_the_selected_property_body() {
    use crate::fixture::kotlin;
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_item_tree::{Name, TypeRef};
    use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};
    use vlie_type_model::{PrimitiveType, Type};
    let (fixture, file) = kotlin("class C { val p = 1; val q = 2 }\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let body = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    with_body_types(
        db,
        &[(body, MockBodyType::Primitive(PrimitiveType::Int))],
        || {
            assert_eq!(omitted_member_type(&ctx, owner, 1, &TypeRef::Error), None);
            assert_eq!(
                omitted_member_type(&ctx, owner, 0, &TypeRef::named([], Name::new("Int"))),
                None
            );
            assert_eq!(
                omitted_member_type(&ctx, owner, 0, &TypeRef::Error),
                Some(Type::new_primitive(db, PrimitiveType::Int))
            );
        },
    );
    assert_eq!(omitted_member_type(&ctx, owner, 0, &TypeRef::Error), None);
    let (result, _) = ctx.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    assert_eq!(result.implicit_returns_read(), &[body]);
}
