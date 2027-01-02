// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{applied, context, java, nominal};
use vlie_inference_receiver_lookup::candidate_signatures::{owner_arguments, thrown_names};
use vlie_item_tree::{Name, TypeRef};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg};
use vlie_type_relations::member_parameters::DeclaredSignature;

#[test]
fn thrown_names_exclude_qualified_generic_and_erroneous_types() {
    let signature = DeclaredSignature {
        name: "method".into(),
        params: vec![],
        type_params: vec![],
        varargs: false,
        polymorphic_signature: false,
        ret: None,
        throws: vec![
            TypeRef::named([], Name::new("IOException")),
            TypeRef::named([Name::new("p")], Name::new("IOException")),
            TypeRef::TypeVariable {
                name: Name::new("E"),
                nullable: Nullability::Unknown,
            },
            TypeRef::Error,
        ],
        constructor: false,
        expression_body: false,
    };
    assert_eq!(
        thrown_names(&signature).collect::<Vec<_>>(),
        vec!["IOException", "E"]
    );
}

#[test]
fn owner_arguments_are_absent_for_raw_or_unrelated_types() {
    let (fixture, file) = java("class X { void f() {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = nominal(db, "p", "A");
    let other = nominal(db, "p", "B");
    let value = Type::new_primitive(db, PrimitiveType::Int);
    let args = [TypeArg::Invariant(value), TypeArg::Star];
    assert_eq!(
        owner_arguments(&ctx, owner, applied(db, owner, &args)),
        Some(args.to_vec())
    );
    assert_eq!(owner_arguments(&ctx, owner, applied(db, owner, &[])), None);
    assert_eq!(owner_arguments(&ctx, owner, applied(db, other, &[])), None);
    assert_eq!(owner_arguments(&ctx, owner, value), None);
}

#[test]
fn owner_arguments_follow_the_receivers_parameterized_supertype() {
    use crate::fixture::kotlin;
    let (fixture, file) = kotlin("open class Base<T>\nclass Child: Base<Int>()\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 2, 0);
    let base = vlie_declaration_index::resolve_type_id(db, "", "Base").unwrap();
    let child = vlie_declaration_index::resolve_type_id(db, "", "Child").unwrap();
    assert_eq!(
        owner_arguments(&ctx, base, applied(db, child, &[])),
        Some(vec![TypeArg::Invariant(ctx.value_type(PrimitiveType::Int))])
    );
}

#[test]
fn expression_body_candidate_records_origin_without_eager_dependency() {
    use crate::fixture::kotlin;
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_inference_receiver_lookup::candidate_signatures::expression_body_result;
    let (fixture, file) = kotlin("class C { fun result() = 1; val property = 2 }\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let result = expression_body_result(&ctx, owner, 0).unwrap();
    let callee = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    assert_eq!(result.implicit_return, Some(callee));
    assert!(matches!(
        result.probe().kind(db),
        vlie_type_model::TypeKind::Error
    ));
    assert!(expression_body_result(&ctx, owner, 1).is_none());
    assert!(expression_body_result(&ctx, owner, u32::MAX).is_none());
    let (probe, _) = ctx.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    assert!(probe.implicit_returns_read().is_empty());
    let ctx = context(db, file, 1, 0);
    let chosen = expression_body_result(&ctx, owner, 0).unwrap();
    assert_eq!(chosen.read(&ctx), chosen.probe());
    let (selected, _) = ctx.fixup_with_lowering_facts(
        vec![],
        |_, _| vec![],
        |_| vlie_inference_context::state::BodyLoweringFacts::empty(),
    );
    assert!(selected.implicit_returns_read().contains(&callee));
}

#[test]
fn parameter_type_seen_by_caller_wraps_vararg_only() {
    use crate::fixture::kotlin;
    use vlie_hir_queries::MemberId;
    use vlie_inference_receiver_lookup::candidate_signatures::parameter_seen_by_caller;
    let (fixture, file) = kotlin("class C { fun f(vararg v: Int) {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let member = MemberId { owner, index: 0 };
    let ty = ctx.value_type(PrimitiveType::Int);
    assert_eq!(parameter_seen_by_caller(&ctx, member, ty, false), ty);
    let int_array = applied(db, nominal(db, "kotlin", "IntArray"), &[]);
    let variadic = parameter_seen_by_caller(&ctx, member, int_array, true);
    assert!(
        matches!(variadic.kind(db), vlie_type_model::TypeKind::Array(element) if *element == ty)
    );
}

#[test]
fn scripted_body_result_retains_origin_and_resolved_return_type() {
    use crate::fixture::kotlin;
    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::FunctionLoc;
    use vlie_inference_receiver_lookup::candidate_signatures::expression_body_result;
    use vlie_test_mocks::body_inference::{MockBodyType, with_body_types};
    let (fixture, file) = kotlin("class C { fun result() = 1 }\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let member = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    with_body_types(
        db,
        &[(member, MockBodyType::Primitive(PrimitiveType::Int))],
        || {
            let result = expression_body_result(&ctx, owner, 0).unwrap();
            assert_eq!(result.probe(), Type::new_primitive(db, PrimitiveType::Int));
            assert_eq!(result.implicit_return, Some(member));
        },
    );
    assert!(matches!(
        expression_body_result(&ctx, owner, 0)
            .unwrap()
            .probe()
            .kind(db),
        vlie_type_model::TypeKind::Error
    ));
}
