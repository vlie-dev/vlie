// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn postponed_argument_path_outside_joined_calls_is_absent() {
    use attribution::java_postponed_arguments::{hop_to, hop_to_mut};
    use vlie_inference_context::state::Joined;
    use vlie_inference_receiver_lookup::java_invocation_parts::Hop;
    let mut joined: Vec<Joined<'_>> = Vec::new();
    for hop in [
        Hop {
            joined: 0,
            result: None,
        },
        Hop {
            joined: 0,
            result: Some(0),
        },
        Hop {
            joined: usize::MAX,
            result: None,
        },
    ] {
        assert!(hop_to(&joined, hop).is_none());
        assert!(hop_to_mut(&mut joined, hop).is_none());
    }
}

#[test]
fn nested_invocation_hops_select_the_call_and_reject_wrong_shapes() {
    use attribution::java_postponed_arguments::{hop_to, hop_to_mut};
    use vlie_inference_context::state::{
        Joined, JoinedKind, JoinedLambda, LambdaResult, NestedCall,
    };
    use vlie_inference_receiver_lookup::java_invocation_parts::Hop;
    let (mut fixture, file) = TestDb::single_java("class A { void f() { g(); } }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let expr = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
    let answer = NestedCall {
        call: expr,
        owner,
        declared_bounds: vec![],
        pairs: vec![],
        joined: vec![],
        ret: int(ctx.db),
        throws: vec![],
        exact: vec![],
        recorded: vec![],
        pending: vec![],
    };
    let mut joined = vec![
        Joined {
            pair: 0,
            kind: JoinedKind::Call(Box::new(answer.clone())),
        },
        Joined {
            pair: 1,
            kind: JoinedKind::Lambda(JoinedLambda {
                params: None,
                results: vec![
                    LambdaResult::Type(int(ctx.db)),
                    LambdaResult::Call(Box::new(answer)),
                    LambdaResult::Branches(Box::new([])),
                ],
            }),
        },
        Joined {
            pair: 2,
            kind: JoinedKind::Branches(vec![]),
        },
    ];
    for hop in [
        Hop {
            joined: 0,
            result: None,
        },
        Hop {
            joined: 1,
            result: Some(1),
        },
    ] {
        assert_eq!(hop_to(&joined, hop).expect("nested call").call, expr);
        hop_to_mut(&mut joined, hop).expect("nested call").ret = Type::new_unit(ctx.db);
        assert_eq!(
            hop_to(&joined, hop).expect("nested call").ret,
            Type::new_unit(ctx.db)
        );
    }
    for hop in [
        Hop {
            joined: 0,
            result: Some(0),
        },
        Hop {
            joined: 1,
            result: None,
        },
        Hop {
            joined: 1,
            result: Some(0),
        },
        Hop {
            joined: 1,
            result: Some(2),
        },
        Hop {
            joined: 1,
            result: Some(3),
        },
        Hop {
            joined: 2,
            result: None,
        },
    ] {
        assert!(hop_to(&joined, hop).is_none());
        assert!(hop_to_mut(&mut joined, hop).is_none());
    }
}

#[test]
fn poly_argument_detection_tracks_conditional_and_creation_forms() {
    use attribution::application_diagnostics::call_has_explicit_type_args;
    use attribution::invocation_types::is_poly_argument;
    let (mut fixture, file) = TestDb::single_java(
        "class A<T> { void f(boolean flag) { Object a = new A<>(); Object b = new A<String>(); Object c = flag ? g() : 1; Object d = flag ? 1 : 2; this.<String>g(); } }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let mut diamond = 0;
    let mut fixed = 0;
    let mut conditional = 0;
    let mut witnesses = 0;
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::New { diamond: true, .. } => {
                assert!(is_poly_argument(&ctx, id));
                diamond += 1;
            }
            Expr::New { diamond: false, .. } => {
                assert!(!is_poly_argument(&ctx, id));
                fixed += 1;
            }
            Expr::If { then_branch, .. } => {
                assert_eq!(
                    is_poly_argument(&ctx, id),
                    matches!(ctx.bwsm.body.exprs[*then_branch], Expr::Call { .. })
                );
                conditional += 1;
            }
            Expr::Call { type_args, .. } => {
                assert_eq!(call_has_explicit_type_args(&ctx, id), !type_args.is_empty());
                witnesses += usize::from(!type_args.is_empty());
            }
            _ => {}
        }
    }
    assert_eq!((diamond, fixed, conditional, witnesses), (1, 1, 2, 1));
}

#[test]
fn erasure_and_unchecked_conversion_respect_raw_and_wildcard_classes() {
    use attribution::application_diagnostics::{erasure, unchecked_conversion};
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) = fixture.add_java("class Box<T> { void f() {} } class Value {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "", "Box").expect("Box");
    let value = vlie_declaration_index::resolve_type_id(ctx.db, "", "Value").expect("Value");
    let raw = applied(ctx.db, owner, vec![]);
    let typed = applied(
        ctx.db,
        owner,
        vec![TypeArg::Invariant(applied(ctx.db, value, vec![]))],
    );
    let wildcard = applied(ctx.db, owner, vec![TypeArg::Star]);
    assert_eq!(erasure(&ctx, typed), raw);
    assert_eq!(erasure(&ctx, wildcard), raw);
    assert_eq!(erasure(&ctx, raw), raw);
    let array = |element| Type::new(ctx.db, TypeKind::Array(element), Nullability::Nullable);
    assert_eq!(erasure(&ctx, array(typed)), array(raw));
    assert!(unchecked_conversion(&ctx, raw, typed));
    assert!(!unchecked_conversion(&ctx, raw, wildcard));
    assert!(!unchecked_conversion(&ctx, typed, raw));
    assert!(!unchecked_conversion(&ctx, typed, typed));
}

#[test]
fn argument_classification_distinguishes_unresolved_expression_from_missing_target() {
    use attribution::application_diagnostics::{
        functional_result, has_erroneous_argument, met_by_form, selected_by_form_or_type,
    };
    let (mut fixture, file) =
        TestDb::single_java("class A { void f() { g(() -> 1, missing, 2); } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let args = args.to_vec();
    assert_eq!(args.len(), 3);
    let error = InferTy::Resolved(Type::new_error(ctx.db));
    let valid = InferTy::Resolved(int(ctx.db));
    ctx.in_progress.record_expr(args[0], error.clone());
    ctx.in_progress.record_expr(args[1], error.clone());
    ctx.in_progress.record_expr(args[2], valid.clone());
    assert_eq!(functional_result(&ctx, args[0]), Some(args[0]));
    assert_eq!(functional_result(&ctx, args[1]), None);
    assert!(met_by_form(&ctx, args[0]));
    assert!(!met_by_form(&ctx, args[1]));
    assert!(!has_erroneous_argument(
        &ctx,
        &args[..1],
        std::slice::from_ref(&error)
    ));
    assert!(has_erroneous_argument(
        &ctx,
        &args[1..2],
        std::slice::from_ref(&error)
    ));
    assert!(!has_erroneous_argument(
        &ctx,
        &args[2..],
        std::slice::from_ref(&valid)
    ));
    assert!(selected_by_form_or_type(&ctx, args[0]));
    assert!(!selected_by_form_or_type(&ctx, args[1]));
    assert!(selected_by_form_or_type(&ctx, args[2]));
}

#[test]
fn classifier_invocation_distinguishes_objects_companions_and_plain_classes() {
    use attribution::invocation_types::{
        classifier_invoke_receiver, object_or_interface_call_is_illegal,
    };
    let (mut fixture, file) = TestDb::single_kotlin(
        "object PlainObject\nobject Callable { operator fun invoke() {} }\ninterface CompanionClass { companion object { operator fun invoke() {} } }\nclass PlainClass\nfun f() {} ",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 4);
    for (name, legal, has_receiver) in [
        ("PlainObject", false, true),
        ("Callable", true, true),
        ("CompanionClass", true, true),
        ("PlainClass", false, false),
    ] {
        let class = vlie_declaration_index::resolve_type_id(ctx.db, "", name).expect("classifier");
        let ty = applied(ctx.db, class, vec![]);
        assert_eq!(
            classifier_invoke_receiver(&ctx, class).is_some(),
            has_receiver,
            "{name}"
        );
        if name != "PlainClass" {
            assert_eq!(
                object_or_interface_call_is_illegal(&ctx, class, &InferTy::Resolved(ty)),
                !legal,
                "{name}"
            );
        }
    }
}

#[test]
fn local_function_parameters_preserve_names_defaults_and_varargs() {
    use attribution::invocation_types::{is_lexical_function_value, local_function_parameters};
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun f() { fun local(first: Int = 1, vararg rest: Int) {} ; val value = { n: Int -> n } }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let binding = |name| {
        ctx.bwsm
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
            .expect("binding")
    };
    let declared = binding("local");
    let value = binding("value");
    let params = local_function_parameters(&ctx.bwsm, declared, 2);
    assert_eq!(params.len(), 2);
    assert_eq!(params[0].name.as_str(), "first");
    assert!(params[0].has_default);
    assert!(!params[0].is_vararg);
    assert_eq!(params[1].name.as_str(), "rest");
    assert!(!params[1].has_default);
    assert!(params[1].is_vararg);
    let params = local_function_parameters(&ctx.bwsm, value, 1);
    assert!(params[0].name.is_empty());
    assert!(!params[0].has_default);
    assert!(!params[0].is_vararg);
    assert!(!is_lexical_function_value(
        &ctx,
        &ResolvedName::Local(declared)
    ));
    assert!(is_lexical_function_value(&ctx, &ResolvedName::Local(value)));
}

#[test]
fn extension_function_lookup_reads_only_declaration_receivers() {
    use attribution::invocation_types::is_extension_function;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, file) =
        TestDb::single_kotlin("class A\nfun A.extend() {}\nfun plain() {}\nfun f() {} ");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 3);
    let file = file.file_id(ctx.db);
    assert!(is_extension_function(
        &ctx,
        &ResolvedName::TopLevelFn {
            file,
            item_index: 1
        }
    ));
    assert!(!is_extension_function(
        &ctx,
        &ResolvedName::TopLevelFn {
            file,
            item_index: 2
        }
    ));
    assert!(!is_extension_function(
        &ctx,
        &ResolvedName::TopLevelFn {
            file,
            item_index: u32::MAX
        }
    ));
    assert!(!is_extension_function(&ctx, &ResolvedName::Error));
}

#[test]
fn diamond_argument_types_default_literals_and_preserve_resolved_types() {
    use attribution::invocation_types::diamond_arg_types;
    let (mut fixture, file) =
        TestDb::single_java("class A { void f() { call(1, 2L, 3f, 4d, true, missing); } }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    let call = expression(&ctx, |expr| matches!(expr, Expr::Call { .. }));
    let Expr::Call { args, .. } = &ctx.bwsm.body.exprs[call] else {
        panic!("call")
    };
    let args = args.clone();
    let boolean = Type::new_primitive(ctx.db, P::Boolean);
    let unsolved = ctx.table.fresh_var();
    for (&expr, inferred) in args.iter().zip([
        InferTy::IntLiteral,
        InferTy::LongLiteral,
        InferTy::FloatLiteral,
        InferTy::DoubleLiteral,
        InferTy::Resolved(boolean),
        unsolved,
    ]) {
        ctx.in_progress.record_expr(expr, inferred);
    }
    let expected =
        [P::Int, P::Long, P::Float, P::Double, P::Boolean].map(|kind| ctx.value_type(kind));
    let actual = diamond_arg_types(&ctx, &args);
    assert_eq!(&actual[..5], &expected);
    assert!(actual[5].has_error(ctx.db));
    assert!(diamond_arg_types(&ctx, &[]).is_empty());
}

#[test]
fn receiver_classifier_selection_uses_concrete_bounds_and_lexical_class_scope() {
    use attribution::invocation_types::receiver_classes;
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    let (file, _) =
        fixture.add_kotlin("interface A\ninterface B\nclass Owner { class Nested; fun f() {} }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(2), 1);
    let ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    let named = |name| TypeRef::named([], Name::new(name));
    let owner = |name| vlie_declaration_index::resolve_type_id(db, "", name).expect("class");
    let bounds = [TypeRef::Intersection(Box::new([
        named("A"),
        named("B"),
        named("U"),
        TypeRef::named([Name::new("java"), Name::new("lang")], Name::new("Object")),
        named("Missing"),
    ]))];
    let parameters = [("T", bounds.as_slice()), ("U", &[][..])];
    let receiver = |name, path| receiver_classes(&ctx, ctx.fim(), &named(name), &parameters, path);
    assert_eq!(receiver("T", &[]).as_slice(), [owner("A"), owner("B")]);
    assert!(receiver("U", &[]).is_empty());
    assert_eq!(receiver("A", &[]).as_slice(), [owner("A")]);
    assert!(receiver("Missing", &[]).is_empty());
    let nested =
        vlie_declaration_index::declared_nested_type_id_in(db, ctx.view, owner("Owner"), "Nested")
            .expect("nested class");
    assert_eq!(receiver("Nested", &["Owner".into()]).as_slice(), [nested]);
}

#[test]
fn function_expected_diagnostic_renders_literal_and_resolved_callee_types() {
    use attribution::invocation_types::report_function_expected;
    use vlie_diagnostics::DiagnosticKind;
    let (mut fixture, file) = TestDb::single_kotlin("class Box<T>\nfun f() { value() }");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let call = expression(&ctx, |expr| matches!(expr, Expr::Call { .. }));
    let unsolved = ctx.table.fresh_var();
    let db = ctx.db;
    let box_id = vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box");
    let incomplete = applied(db, box_id, vec![TypeArg::Invariant(Type::new_error(db))]);
    for (ty, label) in [
        (InferTy::IntLiteral, "Int"),
        (InferTy::LongLiteral, "Long"),
        (InferTy::FloatLiteral, "Float"),
        (InferTy::DoubleLiteral, "Double"),
        (unsolved, "?"),
        (InferTy::Resolved(int(db)), "Int"),
    ] {
        report_function_expected(&mut ctx, call, "value", &ty);
        let diagnostic = ctx.in_progress.diagnostics.last().expect("diagnostic");
        assert_eq!(
            diagnostic.kind,
            DiagnosticKind::KFunctionExpected,
            "{label}"
        );
        assert_eq!(diagnostic.range, ctx.expr_diagnostic_range(call), "{label}");
        assert_eq!(diagnostic.args[0], "value");
        assert_eq!(diagnostic.args[1], label);
    }
    report_function_expected(&mut ctx, call, "value", &InferTy::Resolved(incomplete));
    assert_eq!(ctx.in_progress.diagnostics.len(), 7);
    assert!(ctx.in_progress.diagnostics[6].args[1].starts_with("Box"));
    report_function_expected(
        &mut ctx,
        call,
        "value",
        &InferTy::Resolved(Type::new_error(db)),
    );
    assert_eq!(ctx.in_progress.diagnostics.len(), 7);
}

#[test]
fn callable_value_lookup_keeps_local_binding_and_excludes_local_function_declaration() {
    use attribution::invocation_types::value_name_in_scope;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun f(callback: () -> Int) {
             fun local(): Int { return 1 }
             val anchor = 42
         }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let use_site = expression(
        &ctx,
        |expr| matches!(expr, Expr::Literal(literal) if literal.kind == vlie_hir_queries::LiteralKind::Int(42)),
    );
    let binding = |name| {
        ctx.bwsm
            .body
            .bindings
            .iter()
            .find(|(_, binding)| binding.name.as_str() == name)
            .expect("binding")
            .0
    };
    let callback = binding("callback");
    let local = binding("local");
    assert_eq!(
        value_name_in_scope(&ctx, use_site, "callback"),
        Some(ResolvedName::Local(callback))
    );
    let callee = vlie_name_resolution::resolve_callee_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        ctx.bwsm.scopes.scope_of(use_site),
        "local",
        &ctx.resolution_facts(),
    );
    assert_eq!(callee.first(), Some(&ResolvedName::Local(local)));
    assert_eq!(value_name_in_scope(&ctx, use_site, "local"), None);
    assert_eq!(value_name_in_scope(&ctx, use_site, "missing"), None);
}

#[test]
fn delegation_replaces_superclass_member_directly_and_through_inheritance() {
    use attribution::invocation_types::replaced_by_delegation;
    let mut fixture = TestDb::new();
    let (file,_)=fixture.add_kotlin("interface I { fun f() }\nopen class Base { open fun f() {}; fun other() {} }\nopen class Delegate(i: I): Base(), I by i\nclass Child(i: I): Delegate(i)\nfun use() {} ");
    let (java, _) = fixture.add_java("class Reader { void use() {} }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 4);
    let get = |name| vlie_declaration_index::resolve_type_id(ctx.db, "", name).unwrap();
    let base = get("Base");
    let delegated = get("Delegate");
    let child = get("Child");
    let member = |name| {
        ctx.type_decl(base)
            .members(ctx.db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .unwrap()
            .member_index
    };
    let f = (base, member("f"));
    let other = (base, member("other"));
    assert!(replaced_by_delegation(&ctx, delegated, &[], f));
    assert!(replaced_by_delegation(
        &ctx,
        child,
        &[applied(ctx.db, delegated, vec![])],
        f
    ));
    assert!(!replaced_by_delegation(
        &ctx,
        child,
        &[applied(ctx.db, delegated, vec![])],
        other
    ));
    assert!(!replaced_by_delegation(&ctx, base, &[], f));
    let java_ctx = context(&fixture, java, 0);
    assert!(!replaced_by_delegation(&java_ctx, delegated, &[], f));
}
