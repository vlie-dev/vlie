// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{applied, context, java, kotlin, nominal};
use vlie_declaration_index::resolve_type_id;
use vlie_hir_queries::Expr;
use vlie_inference_receiver_lookup::kotlin_member_signatures::*;
use vlie_name_resolution::ResolvedName;
use vlie_type_model::{PrimitiveType, Type};

#[test]
fn primitive_recognition_handles_java_boxes_and_kotlin_types() {
    let (fixture, _) = kotlin("fun f() {}");
    let db = fixture.db();
    assert_eq!(
        number_or_box(db, Type::new_primitive(db, PrimitiveType::Int)),
        Some(PrimitiveType::Int)
    );
    assert_eq!(
        number_or_box(db, applied(db, nominal(db, "java.lang", "Long"), &[])),
        Some(PrimitiveType::Long)
    );
    assert_eq!(
        number_or_box(db, applied(db, nominal(db, "kotlin", "Byte"), &[])),
        Some(PrimitiveType::Byte)
    );
    assert_eq!(
        number_or_box(db, applied(db, nominal(db, "p", "Long"), &[])),
        None
    );
    assert_eq!(number_or_box(db, Type::new_error(db)), None);
}

#[test]
fn java_parameter_boxing_reads_the_declared_form_not_the_argument() {
    let (fixture, file) = java("class X { void f(int a, Integer b) {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = resolve_type_id(db, "", "X").unwrap();
    let method = ResolvedName::Member {
        owner,
        member_index: 0,
    };
    assert_eq!(java_parameter_is_boxed(&ctx, &method, 0), Some(false));
    assert_eq!(java_parameter_is_boxed(&ctx, &method, 1), Some(true));
    assert_eq!(java_parameter_is_boxed(&ctx, &method, 2), None);
    assert_eq!(java_parameter_is_boxed(&ctx, &ResolvedName::Error, 0), None);
    assert!(classpath_parameters(&ctx, &ResolvedName::Error).is_none());
}

#[test]
fn super_call_recognizes_only_super_receiver() {
    let (fixture, file) = kotlin("class X { fun f() { super.toString(); this.toString(); f() } }");
    let ctx = context(fixture.db(), file, 0, 0);
    let calls: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Call { .. }))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        calls.iter().filter(|id| is_super_call(&ctx, **id)).count(),
        1
    );
    assert_eq!(calls.len(), 3);
}

#[test]
fn explicit_type_argument_count_accepts_elided_arguments_and_exact_arity() {
    use vlie_inference_context::state::OwnTypeParams;
    use vlie_inference_receiver_lookup::call_site::function_invoke_candidate;
    let (fixture, file) = kotlin("fun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = nominal(db, "p", "Method");
    let mut candidate =
        function_invoke_candidate(&ctx, Type::new_error(db), vec![], Type::new_unit(db));
    assert!(explicit_type_arg_count_fits(&candidate, 0));
    assert!(!explicit_type_arg_count_fits(&candidate, 1));
    candidate.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into(), "U".into()]),
        bounds: vec![vec![], vec![]],
        rigid_params: None,
    });
    for (count, expected) in [(0, true), (1, false), (2, true), (3, false)] {
        assert_eq!(explicit_type_arg_count_fits(&candidate, count), expected);
    }
}

#[test]
fn supertype_lookup_keeps_the_parameterization_of_an_ancestor() {
    use vlie_type_model::{TypeArg, TypeKind};
    let (fixture, file) =
        kotlin("open class Parent<T>\nclass Child: Parent<Int>()\nclass Other\nfun f() {}");
    let db = fixture.db();
    let ctx = context(db, file, 3, 0);
    let parent = resolve_type_id(db, "", "Parent").unwrap();
    let child = resolve_type_id(db, "", "Child").unwrap();
    let other = resolve_type_id(db, "", "Other").unwrap();
    let sub = applied(db, child, &[]);
    let ancestor = supertype_of(&ctx, sub, parent).expect("parent supertype");
    let TypeKind::Applied { base, args, .. } = ancestor.kind(db) else {
        panic!("expected applied parent")
    };
    assert_eq!(*base, parent);
    assert_eq!(
        &**args,
        &[TypeArg::Invariant(ctx.value_type(PrimitiveType::Int))]
    );
    assert_eq!(supertype_of(&ctx, sub, other), None);
}
