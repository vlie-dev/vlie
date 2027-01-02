// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn throws_selects_declared_variables_in_declaration_order() {
    use attribution::candidate_throws_types::throws_type_params;
    use vlie_type_relations::member_parameters::DeclaredSignature;
    let named = |name| TypeRef::named([], Name::new(name));
    let mut signature = DeclaredSignature {
        name: "run".into(),
        params: vec![],
        type_params: vec![
            ("A".into(), Box::new([])),
            ("B".into(), Box::new([])),
            ("C".into(), Box::new([])),
        ],
        varargs: false,
        polymorphic_signature: false,
        ret: None,
        throws: vec![named("C"), named("A"), named("C"), named("Unknown")],
        constructor: false,
        expression_body: false,
    };
    assert_eq!(throws_type_params(&signature), [0, 2]);
    signature.throws = vec![TypeRef::TypeVariable {
        name: Name::new("B"),
        nullable: Nullability::Unknown,
    }];
    assert_eq!(throws_type_params(&signature), [1]);
    signature.throws = vec![TypeRef::named([Name::new("p")], Name::new("A"))];
    assert!(throws_type_params(&signature).is_empty());
    signature.throws.clear();
    assert!(throws_type_params(&signature).is_empty());
}

#[test]
fn callable_parameter_shapes_require_correct_arity() {
    use attribution::function_value_shapes::{
        extension_function_of, function_value_params, is_receiver_function,
    };
    let (mut fixture, file) = TestDb::single_kotlin("fun use() { 1 }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let expr = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    let integer = int(ctx.db);
    let unit = Type::new_unit(ctx.db);
    let plain = function(ctx.db, None, &[integer], unit);
    assert_eq!(
        function_value_params(&ctx, expr, plain, 1),
        Some((vec![integer], unit))
    );
    assert_eq!(function_value_params(&ctx, expr, plain, 0), None);
    assert_eq!(function_value_params(&ctx, expr, plain, 2), None);
    assert_eq!(function_value_params(&ctx, expr, integer, 0), None);
    assert!(!is_receiver_function(&ctx, plain));
    let extension = function(ctx.db, Some(integer), &[unit], integer);
    assert!(is_receiver_function(&ctx, extension));
    assert_eq!(
        function_value_params(&ctx, expr, extension, 2),
        Some((vec![integer, unit], integer))
    );
    assert_eq!(function_value_params(&ctx, expr, extension, 1), None);
    assert_eq!(extension_function_of(&ctx, plain), plain);
    let intersection = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([plain, extension])),
        Nullability::Nullable,
    );
    assert_eq!(
        extension_function_of(&ctx, intersection),
        extension.with_top_nullability(ctx.db, Nullability::Nullable)
    );
}

#[test]
fn informed_expected_frame_distinguishes_standalone_and_inferred_values() {
    use attribution::implicit_parameter_inference::{inform, is_open_result};
    let (mut fixture, file) = TestDb::single_kotlin("fun f() {} ");
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 0);
    assert!(matches!(inform(&mut ctx), Expected::Unknown));
    let resolved = InferTy::Resolved(int(ctx.db));
    ctx.push_expected(Expected::Inferred(resolved.clone()));
    assert!(matches!(inform(&mut ctx), Expected::Type(ty) if ty == resolved));
    ctx.push_expected(Expected::Type(resolved.clone()));
    assert!(matches!(inform(&mut ctx), Expected::Type(ty) if ty == resolved));
    assert!(!is_open_result(&ctx, int(ctx.db)));
}

#[test]
fn java_accessor_type_checks_distinguish_nullness_variance_and_array_shape() {
    use attribution::java_accessor_type_checks::same_type_bounded as same;
    let (mut fixture, file) = TestDb::single_kotlin("class Box<T>\nfun f() {} ");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 1);
    let base = vlie_declaration_index::resolve_type_id(ctx.db, "", "Box").expect("Box");
    let t = applied(ctx.db, base, vec![TypeArg::Star]);
    let nullable = t.with_top_nullability(ctx.db, Nullability::Nullable);
    let unknown = t.with_top_nullability(ctx.db, Nullability::Unknown);
    assert!(same(&ctx, t, t, 0));
    assert!(same(&ctx, unknown, nullable, 0));
    assert!(!same(&ctx, t, nullable, 0));
    assert!(same(&ctx, t, Type::new_error(ctx.db), 0));
    let a = applied(ctx.db, base, vec![TypeArg::Invariant(t)]);
    let b = applied(ctx.db, base, vec![TypeArg::Covariant(t)]);
    assert!(!same(&ctx, a, b, 0));
    let c = applied(ctx.db, base, vec![TypeArg::Invariant(unknown)]);
    assert!(same(&ctx, a, c, 0));
    let array = |element| Type::new(ctx.db, TypeKind::Array(element), Nullability::NotNull);
    assert!(same(&ctx, array(a), array(c), 0));
    assert!(!same(&ctx, array(a), array(b), 0));
    assert!(!same(&ctx, a, c, usize::MAX));
}

#[test]
fn variable_membership_uses_owner_and_index() {
    use attribution::java_postponed_arguments::variables_in;
    let (mut fixture, file) = TestDb::single_java("class A<T> { void f() {} } class B<T> {}");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let a = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
    let b = vlie_declaration_index::resolve_type_id(ctx.db, "", "B").expect("B");
    let variable = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner: a, index: 0 },
        Nullability::Unknown,
    );
    for inputs in [false, true] {
        assert_eq!(variables_in(&ctx, a, 2, variable, inputs), [0]);
        assert!(variables_in(&ctx, b, 2, variable, inputs).is_empty());
        assert!(variables_in(&ctx, a, 0, variable, inputs).is_empty());
        assert!(variables_in(&ctx, a, 2, int(ctx.db), inputs).is_empty());
    }
}

#[test]
fn kotlin_parameter_matching_distinguishes_numeric_nullness_and_kind() {
    use attribution::kotlin_parameter_comparison::is_same_parameter;
    use vlie_name_resolution::ResolvedName;
    let (mut fixture, file) = TestDb::single_kotlin("fun f() {} ");
    fixture.add_kotlin("package kotlin\nclass Int");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let t = int(ctx.db);
    let box_id = vlie_declaration_index::resolve_type_id_in_view(ctx.db, ctx.view, "kotlin", "Int")
        .expect("Int");
    let boxed = applied(ctx.db, box_id, vec![]);
    let nullable = boxed.with_top_nullability(ctx.db, Nullability::Nullable);
    let unknown = boxed.with_top_nullability(ctx.db, Nullability::Unknown);
    let unboxed = ResolvedName::Error;
    let same = |a, b| is_same_parameter(&ctx, 0, (&unboxed, a), (&unboxed, b));
    assert!(same(t, t));
    assert!(same(t, unknown));
    assert!(!same(t, nullable));
    assert!(!same(t, Type::new_primitive(ctx.db, P::Long)));
    let unit = Type::new_unit(ctx.db);
    assert!(same(unit, unit));
    assert!(!same(t, unit));
}

#[test]
fn candidate_equivalence_renames_only_candidate_owned_variables() {
    use attribution::functional_targets::same_candidate_type_within as same;
    let (mut fixture, _) = TestDb::single_java("class A<T> {} class B<S> {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let a = vlie_declaration_index::resolve_type_id(db, "", "A").expect("A");
    let b = vlie_declaration_index::resolve_type_id(db, "", "B").expect("B");
    let var = |owner, index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::Unknown,
        )
    };
    let x = var(a, 0);
    let y = var(b, 0);
    assert!(same(db, x, Some(a), y, Some(b), 0));
    assert!(!same(db, x, None, y, None, 0));
    assert!(!same(db, x, Some(a), var(b, 1), Some(b), 0));
    assert!(!same(db, x, Some(a), y, Some(b), 32));
    assert!(same(db, x, None, x, None, 32));
    assert!(!same(
        db,
        x,
        Some(a),
        y.with_top_nullability(db, Nullability::Nullable),
        Some(b),
        0
    ));
    let fun_a = function(db, None, &[x], int(db));
    let fun_b = function(db, None, &[y], int(db));
    assert!(same(db, fun_a, Some(a), fun_b, Some(b), 0));
    assert!(!same(
        db,
        fun_a,
        Some(a),
        function(db, Some(y), &[y], int(db)),
        Some(b),
        0
    ));
    let with_a = applied(db, a, vec![TypeArg::Invariant(x)]);
    let with_b = applied(db, a, vec![TypeArg::Covariant(y)]);
    assert!(!same(db, with_a, Some(a), with_b, Some(b), 0));
    let star = applied(db, a, vec![TypeArg::Star]);
    assert!(same(db, star, Some(a), star, Some(b), 0));
}

#[test]
fn explicit_type_variable_detection_descends_through_arguments_and_arrays() {
    use attribution::application_diagnostics::names_type_variable;
    use attribution::invocation_types::{mentions_raw_class_type, mentions_type_variable};
    let (mut fixture, file) = TestDb::single_java("class A<T> { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let db = ctx.db;
    let a = vlie_declaration_index::resolve_type_id(db, "", "A").expect("A");
    let variable = Type::new(
        db,
        TypeKind::TypeParam { owner: a, index: 0 },
        Nullability::Unknown,
    );
    let generic = applied(db, a, vec![TypeArg::Covariant(variable)]);
    let raw = applied(db, a, vec![]);
    let array = |element| Type::new(db, TypeKind::Array(element), Nullability::Unknown);
    for ty in [variable, generic, array(generic)] {
        assert!(names_type_variable(db, ty));
        assert!(mentions_type_variable(db, ty));
    }
    for ty in [raw, array(raw), int(db)] {
        assert!(!names_type_variable(db, ty));
        assert!(!mentions_type_variable(db, ty));
    }
    assert!(mentions_raw_class_type(db, ctx.view, raw));
    assert!(mentions_raw_class_type(db, ctx.view, array(raw)));
    assert!(!mentions_raw_class_type(db, ctx.view, generic));
}

#[test]
fn named_refs_respect_type_structure() {
    use attribution::member_type_projection::{type_ref_mentions_name, visibility_word};
    let x = TypeRef::Array {
        element: Box::new(TypeRef::named([], Name::new("T"))),
        nullable: Nullability::Unknown,
    };
    assert!(type_ref_mentions_name(&x, &|n| n == "T"));
    assert!(!type_ref_mentions_name(&x, &|n| n == "U"));
    assert!(!type_ref_mentions_name(
        &TypeRef::named([Name::new("p")], Name::new("T")),
        &|n| n == "T"
    ));
    for (visibility, word) in [
        (Visibility::Private, "private"),
        (Visibility::PackagePrivate, "package-private"),
        (Visibility::Protected, "protected"),
        (Visibility::Internal, "internal"),
        (Visibility::Public, "public"),
    ] {
        assert_eq!(visibility_word(visibility), word);
    }
}

#[test]
fn source_class_throws_does_not_add_a_class_parameter_constraint() {
    use attribution::candidate_throws_types::class_file_thrown_params;
    let (mut fixture, file) =
        TestDb::single_java("class A<T extends Exception> { void f() throws T {} }");
    fixture.seal_workspace();
    let ctx = context(&fixture, file, 0);
    let owner = vlie_declaration_index::resolve_type_id(ctx.db, "", "A").expect("A");
    let params = vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner);
    assert_eq!(params.len(), 1);
    assert!(!params[0].bounds.is_empty());
    assert!(class_file_thrown_params(&ctx, owner, &params).is_empty());
}
