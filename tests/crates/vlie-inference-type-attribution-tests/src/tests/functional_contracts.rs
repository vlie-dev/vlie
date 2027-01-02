// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn lambda_values_are_discarded_only_for_kotlin_unit_lambdas() {
    use attribution::lambda_values::discarded_lambda_values;
    let (mut fixture, file) = TestDb::single_kotlin("fun f() { val a = { 1 }; val b = { 2 } }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .collect();
    assert_eq!(lambdas.len(), 2);
    let mut types = vec![None; ctx.bwsm.body.exprs.len()];
    let slot = |id: ExprId<'_>| id.into_raw().into_u32() as usize;
    types[slot(lambdas[0])] = Some(function(ctx.db, None, &[], Type::new_unit(ctx.db)));
    types[slot(lambdas[1])] = Some(function(ctx.db, None, &[], int(ctx.db)));
    assert_eq!(discarded_lambda_values(&ctx, &types), [lambdas[0]]);
    assert!(discarded_lambda_values(&ctx, &[]).is_empty());
    let (mut java, source) =
        TestDb::single_java("class A { void run() { Runnable r = () -> {}; } }");
    java.seal_workspace();
    let java = context(&java, source, 0);
    let types = vec![
        Some(function(java.db, None, &[], Type::new_unit(java.db)));
        java.bwsm.body.exprs.len()
    ];
    assert!(discarded_lambda_values(&java, &types).is_empty());
}

#[test]
fn lambda_result_compatibility_distinguishes_expression_and_block_bodies() {
    use attribution::application_diagnostics::lambda_body_compatibility;
    use attribution::functional_targets::lambda_result_expressions;
    let (mut fixture, file) = TestDb::single_java(
        "class A { void f() { F a = () -> 1; F b = () -> g(); F c = () -> { return 1; }; F d = () -> { return; }; } }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let bodies: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Lambda { body, .. } => Some(*body),
            _ => None,
        })
        .collect();
    assert_eq!(bodies.len(), 4);
    for body in bodies {
        match &ctx.bwsm.body.exprs[body] {
            Expr::Literal(_) => {
                assert_eq!(lambda_body_compatibility(&ctx, body), (true, false));
                assert_eq!(lambda_result_expressions(&ctx, body), Some(vec![body]));
            }
            Expr::Call { .. } => {
                assert_eq!(lambda_body_compatibility(&ctx, body), (true, true));
                assert_eq!(lambda_result_expressions(&ctx, body), Some(vec![body]));
            }
            Expr::Block { .. } => {
                let result = lambda_result_expressions(&ctx, body);
                if let Some(values) = result {
                    assert_eq!(values.len(), 1);
                    assert!(matches!(ctx.bwsm.body.exprs[values[0]], Expr::Literal(_)));
                    assert_eq!(lambda_body_compatibility(&ctx, body), (true, false));
                } else {
                    assert_eq!(lambda_body_compatibility(&ctx, body), (false, true));
                }
            }
            _ => panic!("unexpected lambda body"),
        }
    }
}

#[test]
fn override_eligibility_checks_visibility_and_interface_staticness() {
    use attribution::application_diagnostics::overridable_in;
    let mut fixture = TestDb::new();
    fixture.add_java("package p; public class Owner { private void hidden() {} void samePackage() {} protected void inherited() {} public void visible() {} } interface Methods { void ordinary(); static void utility() {} } class Sibling {}");
    let (file, _) = fixture.add_java("package q; class Consumer { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let find = |package, name| {
        vlie_declaration_index::resolve_type_id(ctx.db, package, name).expect("owner")
    };
    let owner = find("p", "Owner");
    let interface = find("p", "Methods");
    let sibling = find("p", "Sibling");
    let consumer = find("q", "Consumer");
    let member = |class, name| {
        ctx.type_decl(class)
            .members(ctx.db)
            .iter()
            .find(|m| m.name.as_str() == name)
            .expect("member")
            .member_index
    };
    for (name, same_package, other_package, from_interface) in [
        ("hidden", false, false, false),
        ("samePackage", true, false, false),
        ("inherited", true, true, false),
        ("visible", true, true, true),
    ] {
        let index = member(owner, name);
        assert_eq!(
            overridable_in(&ctx, owner, index, sibling),
            same_package,
            "{name}"
        );
        assert_eq!(
            overridable_in(&ctx, owner, index, consumer),
            other_package,
            "{name}"
        );
        assert_eq!(
            overridable_in(&ctx, owner, index, interface),
            from_interface,
            "{name}"
        );
    }
    assert!(overridable_in(
        &ctx,
        interface,
        member(interface, "ordinary"),
        consumer
    ));
    assert!(!overridable_in(
        &ctx,
        interface,
        member(interface, "utility"),
        consumer
    ));
    assert!(!overridable_in(&ctx, owner, u32::MAX, sibling));
}

#[test]
fn anonymous_function_arity_counts_written_receiver_and_preserves_lambda_receiver() {
    use attribution::functional_targets::{
        kotlin_sam_target, literal_input_counts_fit, literal_meets_function_type,
    };
    let (mut fixture, file) = TestDb::single_kotlin(
        "fun interface Extension { fun Int.apply(): Int }
         fun f() {
             consume(fun(): Int = 1,
                     fun(x: Int): Int = x,
                     fun Int.(): Int = this,
                     fun Int.(x: Int): Int = x,
                     { -> 1 }, { x -> x }, { it })
         }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let integer = int(db);
    let extension = function(db, Some(integer), &[], integer);
    let plain = function(db, None, &[integer], integer);
    let mut literals: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .collect();
    literals.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(literals.len(), 7);
    let sam = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "Extension").expect("interface"),
        vec![],
    );
    ctx.push_expected(Expected::Type(InferTy::Resolved(sam)));
    use attribution::application_diagnostics::lambda_arity_fits;
    assert!(lambda_arity_fits(&ctx, sam, plain));
    assert!(lambda_arity_fits(&ctx, sam, extension));
    assert!(!lambda_arity_fits(
        &ctx,
        sam,
        function(db, None, &[], integer)
    ));
    assert!(!lambda_arity_fits(
        &ctx,
        sam,
        function(db, Some(integer), &[integer], integer)
    ));
    for (index, arity, meets_extension, meets_plain) in [
        (0, 0, false, false),
        (1, 1, true, true),
        (2, 0, true, true),
        (3, 1, false, false),
        (4, 0, true, false),
        (5, 1, false, true),
        (6, 0, true, true),
    ] {
        let literal = literals[index];
        assert_eq!(
            literal_meets_function_type(&ctx, literal, arity, extension),
            Some(meets_extension),
            "extension target, literal {index}"
        );
        assert_eq!(
            literal_meets_function_type(&ctx, literal, arity, plain),
            Some(meets_plain),
            "ordinary target, literal {index}"
        );
        assert_eq!(
            literal_meets_function_type(&ctx, literal, arity, sam),
            Some(meets_extension),
            "SAM target, literal {index}"
        );
        assert_eq!(
            kotlin_sam_target(&ctx, literal, arity),
            meets_extension.then_some((sam, integer)),
            "SAM conversion, literal {index}"
        );
        assert_eq!(
            literal_input_counts_fit(&ctx, &[literal], &[extension]),
            meets_extension
        );
    }
    assert!(literal_input_counts_fit(
        &ctx,
        &[literals[1], literals[4]],
        &[extension, extension]
    ));
    assert!(!literal_input_counts_fit(
        &ctx,
        &[literals[1], literals[5]],
        &[extension, extension]
    ));
    assert!(literal_input_counts_fit(
        &ctx,
        &[literals[5]],
        &[Type::new_error(db)]
    ));
}

#[test]
fn method_reference_override_search_prefers_subtype_and_unoverridden_concrete_superclass() {
    use attribution::functional_targets::overridden_in;
    use vlie_inference_receiver_lookup::callback_signatures::CandidateOverrideInfo;
    let (mut fixture, file) = TestDb::single_java(
        "interface Face {} class Parent {} class Child extends Parent implements Face { void f() {} }",
    );
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 2);
    let owner = |name| vlie_declaration_index::resolve_type_id(ctx.db, "", name).expect("owner");
    let face = owner("Face");
    let parent = owner("Parent");
    let child = owner("Child");
    let candidate = |owner,
                     is_interface,
                     is_static,
                     is_concrete_instance,
                     parameter: Option<&str>| CandidateOverrideInfo {
        owner,
        index: 0,
        is_static,
        is_interface,
        is_concrete_instance,
        erasures: parameter.map(|parameter| Box::from([parameter.to_owned()]) as Box<[String]>),
    };
    let supers = [(child, [face, parent].into_iter().collect())]
        .into_iter()
        .collect();
    let base = candidate(face, true, false, false, Some("int"));
    assert!(!overridden_in(&base, &[], &supers));
    assert!(!overridden_in(
        &base,
        &[candidate(face, true, false, false, Some("int"))],
        &supers
    ));
    assert!(!overridden_in(
        &base,
        &[candidate(child, false, true, false, Some("int"))],
        &supers
    ));
    assert!(!overridden_in(
        &base,
        &[candidate(child, false, false, true, Some("long"))],
        &supers
    ));
    assert!(overridden_in(
        &base,
        &[candidate(child, false, false, false, Some("int"))],
        &supers
    ));
    let concrete = candidate(parent, false, false, true, Some("int"));
    assert!(overridden_in(&base, &[concrete], &supers));
    let parent_method = candidate(parent, false, false, false, Some("int"));
    assert!(!overridden_in(
        &parent_method,
        &[candidate(face, true, false, false, Some("int"))],
        &supers
    ));
    let found = [candidate(child, false, false, true, Some("int"))];
    assert!(!overridden_in(
        &candidate(face, true, true, false, Some("int")),
        &found,
        &supers
    ));
    assert!(!overridden_in(
        &candidate(face, true, false, false, None),
        &found,
        &supers
    ));
    let parent_only = [(child, [parent].into_iter().collect())]
        .into_iter()
        .collect();
    assert!(!overridden_in(
        &base,
        &[
            candidate(parent, false, false, true, Some("int")),
            candidate(child, false, false, false, Some("int"))
        ],
        &parent_only
    ));
}

#[test]
fn enclosing_variables_require_an_ancestor_builder_and_walk_nested_types() {
    use attribution::functional_targets::only_enclosing_variables;
    use vlie_type_model::{InferVarFlavour, WarningEnhancementOrigin};
    let (mut fixture, file) =
        TestDb::single_kotlin("class Box<T>\nfun use() { outer(inner()); unrelated() }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let call = |name| {
        expression(
            &ctx,
            |e| matches!(e,Expr::Call{method_name,..} if method_name.as_str()==name),
        )
    };
    let outer = call("outer");
    let inner = call("inner");
    let unrelated = call("unrelated");
    let variable = |owner, flavour| {
        Type::new(
            ctx.db,
            TypeKind::InferVar {
                id: ctx.pcla.variable(owner, 0),
                flavour,
            },
            Nullability::NotNull,
        )
    };
    let good = variable(outer, InferVarFlavour::BuilderReceiver);
    let bad = variable(inner, InferVarFlavour::BuilderReceiver);
    let unrelated = variable(unrelated, InferVarFlavour::BuilderReceiver);
    assert!(only_enclosing_variables(&ctx, inner, good));
    assert!(!only_enclosing_variables(&ctx, inner, bad));
    assert!(!only_enclosing_variables(&ctx, inner, unrelated));
    assert!(!only_enclosing_variables(
        &ctx,
        inner,
        variable(outer, InferVarFlavour::Invocation)
    ));
    let base = vlie_declaration_index::resolve_type_id(ctx.db, "", "Box").unwrap();
    let nest = |ty| {
        applied(
            ctx.db,
            base,
            vec![TypeArg::Covariant(function(
                ctx.db,
                Some(good),
                &[Type::new(ctx.db, TypeKind::Array(ty), Nullability::NotNull)],
                good,
            ))],
        )
    };
    assert!(only_enclosing_variables(&ctx, inner, nest(good)));
    assert!(!only_enclosing_variables(&ctx, inner, nest(bad)));
    let plain = int(ctx.db);
    assert!(only_enclosing_variables(&ctx, inner, plain));
    assert!(only_enclosing_variables(
        &ctx,
        inner,
        plain.with_warning_enhancement(ctx.db, good, WarningEnhancementOrigin::JavaAnnotation)
    ));
    assert!(!only_enclosing_variables(
        &ctx,
        inner,
        plain.with_warning_enhancement(ctx.db, bad, WarningEnhancementOrigin::JavaAnnotation)
    ));
}
