// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_overload_applicability::source_extension_property`].

use vlie_declaration_index::{
    declared_nested_type_id, locate_class_path, source_declarations, source_facade,
};
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, local_class_type_id};
use vlie_inference_constraints::Bound;
use vlie_inference_overload_applicability::source_extension_property::{Property, source_property};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    member_index_named, resolve_class,
};

#[test]
fn source_property_finds_kotlin_top_level_facade_properties_and_rejects_others() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         val topVal: String = \"ok\"\n\
         val String.topExt: Int get() = 1\n\
         fun helper() { val x = 1 }\n\
         class Marker\n",
    );
    db.seal_workspace();

    let facade = source_facade(db.db(), sf).expect("Kotlin file facade");
    let ctx = context_for(db.db(), sf, 2, 0);

    let (file0, loc0, idx0, prop0) =
        source_property(&ctx, facade, 0).expect("topVal should be found");
    assert!(file0 == sf);
    assert_eq!(loc0, ItemLoc::top_level(0));
    assert_eq!(idx0, 0);
    assert_eq!(prop0.name.as_str(), "topVal");
    assert!(prop0.receiver_type.is_none());

    let (file1, loc1, idx1, prop1) =
        source_property(&ctx, facade, 1).expect("topExt should be found");
    assert!(file1 == sf);
    assert_eq!(loc1, ItemLoc::top_level(1));
    assert_eq!(idx1, 0);
    assert_eq!(prop1.name.as_str(), "topExt");
    assert!(prop1.receiver_type.is_some());

    // Function, class, and out-of-bounds indices return None.
    assert!(source_property(&ctx, facade, 2).is_none());
    assert!(source_property(&ctx, facade, 3).is_none());
    assert!(source_property(&ctx, facade, 99).is_none());
}

#[test]
fn source_property_finds_kotlin_class_and_nested_member_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Outer {\n\
             val memberVal: Int = 1\n\
             val String.memberExt: Int get() = 2\n\
             fun method() {}\n\
             class Nested {\n\
                 val nestedVal: String = \"n\"\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let outer_id = resolve_class(db.db(), "demo", "Outer");
    let nested_id = declared_nested_type_id(db.db(), outer_id, "Nested").expect("Nested");

    let member_val_idx = member_index_named(db.db(), outer_id, "memberVal");
    let member_ext_idx = member_index_named(db.db(), outer_id, "memberExt");
    let method_idx = member_index_named(db.db(), outer_id, "method");
    let nested_val_idx = member_index_named(db.db(), nested_id, "nestedVal");

    let ctx = context_for(db.db(), sf, 0, method_idx);

    let (file, loc, idx, prop) =
        source_property(&ctx, outer_id, member_val_idx).expect("memberVal");
    assert!(file == sf);
    assert_eq!(loc, ItemLoc::top_level(0));
    assert_eq!(idx, member_val_idx);
    assert_eq!(prop.name.as_str(), "memberVal");

    let (_, _, ext_idx, ext_prop) =
        source_property(&ctx, outer_id, member_ext_idx).expect("memberExt");
    assert_eq!(ext_idx, member_ext_idx);
    assert_eq!(ext_prop.name.as_str(), "memberExt");
    assert!(ext_prop.receiver_type.is_some());

    let tree = source_declarations(db.db(), sf);
    let expected_nested_loc =
        locate_class_path(tree, &nested_id.fqn(db.db()).class_path).expect("Nested loc");
    let (n_file, n_loc, n_idx, n_prop) =
        source_property(&ctx, nested_id, nested_val_idx).expect("nestedVal");
    assert!(n_file == sf);
    assert_eq!(n_loc, expected_nested_loc);
    assert_eq!(n_idx, nested_val_idx);
    assert_eq!(n_prop.name.as_str(), "nestedVal");

    // Method and out-of-bounds indices return None.
    assert!(source_property(&ctx, outer_id, method_idx).is_none());
    assert!(source_property(&ctx, outer_id, 999).is_none());
}

#[test]
fn source_property_returns_none_for_java_fields_local_classes_and_error_owners() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public class JavaBean {\n\
             public int count;\n\
             public void run() {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package demo\n\
         fun host() {\n\
             class Local {\n\
                 val inside: Int = 1\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let bean_id = resolve_class(db.db(), "demo", "JavaBean");
    let count_idx = member_index_named(db.db(), bean_id, "count");
    let run_idx = member_index_named(db.db(), bean_id, "run");

    let java_ctx = context_for(db.db(), java_sf, 0, run_idx);
    assert!(source_property(&java_ctx, bean_id, count_idx).is_none());
    assert!(source_property(&java_ctx, bean_id, run_idx).is_none());

    let kt_ctx = context_for(db.db(), kt_sf, 0, 0);
    // Cross-file Java class still returns None from Kotlin context.
    assert!(source_property(&kt_ctx, bean_id, count_idx).is_none());

    // Local class has DeclOrigin::Local, not DeclOrigin::Source -> None.
    let local_id =
        local_class_type_id(db.db(), &kt_ctx.bwsm.body, kt_ctx.func, 0).expect("local class");
    assert!(source_property(&kt_ctx, local_id, 0).is_none());

    // Error origin owner returns None.
    let error_owner = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("missing", &["Ghost"]),
    );
    assert!(source_property(&kt_ctx, error_owner, 0).is_none());
}

#[test]
fn check_dispatch_reports_k12004_only_for_nullable_dispatch_receiver() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Scope {\n\
             val String.tag: Int get() = 1\n\
         }\n\
         fun host() { val x = 1 }\n",
    );
    db.seal_workspace();

    let scope_id = resolve_class(db.db(), "demo", "Scope");
    let string_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let scope_non_null = applied_ty(db.db(), scope_id, &[], Nullability::NotNull);
    let scope_platform = applied_ty(db.db(), scope_id, &[], Nullability::Unknown);
    let scope_nullable = applied_ty(db.db(), scope_id, &[], Nullability::Nullable);

    let prop_name = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db.db(), scope_id, "tag"),
    };

    // None dispatch emits no diagnostics.
    let mut ctx_none = context_for(db.db(), sf, 1, 0);
    let expr_none = find_expr(&ctx_none, |e| matches!(e, Expr::Literal(_)));
    let prop_none = Property {
        name: prop_name.clone(),
        ty: int_ty,
        receiver: string_ty,
        dispatch: None,
    };
    prop_none.check_dispatch(&mut ctx_none, expr_none);
    assert!(ctx_none.in_progress.diagnostics.is_empty());

    // Non-null and platform dispatch receivers emit no diagnostics.
    let mut ctx_safe = context_for(db.db(), sf, 1, 0);
    let expr_safe = find_expr(&ctx_safe, |e| matches!(e, Expr::Literal(_)));
    for safe_dispatch in [scope_non_null, scope_platform] {
        let prop = Property {
            name: prop_name.clone(),
            ty: int_ty,
            receiver: string_ty,
            dispatch: Some(safe_dispatch),
        };
        prop.check_dispatch(&mut ctx_safe, expr_safe);
    }
    assert!(ctx_safe.in_progress.diagnostics.is_empty());

    // Nullable dispatch receiver emits K12004 (DiagnosticKind::KUnsafeCall) at expr's range.
    let mut ctx_unsafe = context_for(db.db(), sf, 1, 0);
    let expr_unsafe = find_expr(&ctx_unsafe, |e| matches!(e, Expr::Literal(_)));
    let prop_unsafe = Property {
        name: prop_name,
        ty: int_ty,
        receiver: string_ty,
        dispatch: Some(scope_nullable),
    };
    prop_unsafe.check_dispatch(&mut ctx_unsafe, expr_unsafe);

    assert_eq!(ctx_unsafe.in_progress.diagnostics.len(), 1);
    let diag = &ctx_unsafe.in_progress.diagnostics[0];
    assert_eq!(diag.kind, DiagnosticKind::KUnsafeCall);
    assert_eq!(diag.range, ctx_unsafe.expr_diagnostic_range(expr_unsafe));
}

#[test]
fn check_dispatch_records_postponed_constraints_for_non_generic_and_generic_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box<T>\n\
         class Pair<A, B>\n\
         val Box<String>.boxTag: Int get() = 1\n\
         val <T : Any> Pair<T, Int>.pairTag: Int get() = 2\n\
         fun host() { val x = 1 }\n",
    );
    db.seal_workspace();

    let facade = source_facade(db.db(), sf).expect("facade");
    let box_id = resolve_class(db.db(), "demo", "Box");
    let pair_id = resolve_class(db.db(), "demo", "Pair");
    let string_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let string_nullable = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::Nullable,
    );
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );

    // Non-generic extension property `Box<String>.boxTag` (item 2) constrains `Box<α>` -> `α = String`.
    let mut ctx = context_for(db.db(), sf, 4, 0);
    let expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    let var_a = ctx.pcla.variable(expr, 0);
    let var_a_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: var_a,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let box_prop = Property {
        name: ResolvedName::Member {
            owner: facade,
            member_index: 2,
        },
        ty: int_ty,
        receiver: applied_ty(
            db.db(),
            box_id,
            &[TypeArg::Invariant(var_a_ty)],
            Nullability::NotNull,
        ),
        dispatch: None,
    };
    box_prop.check_dispatch(&mut ctx, expr);

    let bounds_a: Vec<Bound<'_>> = ctx.pcla.bounds(var_a).collect();
    assert!(
        bounds_a.iter().any(|b| b.ty == string_ty),
        "expected postponed bound to String, got {bounds_a:?}"
    );
    assert!(ctx.postponed_consumed_args.contains(&expr));

    // Generic extension property `<T : Any> Pair<T, Int>.pairTag` (item 3) solves T = String
    // and constrains `Pair<String, β>` -> `β = Int`.
    let mut ctx_gen = context_for(db.db(), sf, 4, 0);
    let expr_gen = find_expr(&ctx_gen, |e| matches!(e, Expr::Literal(_)));
    let var_b = ctx_gen.pcla.variable(expr_gen, 0);
    let var_b_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: var_b,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let pair_prop = Property {
        name: ResolvedName::Member {
            owner: facade,
            member_index: 3,
        },
        ty: int_ty,
        receiver: applied_ty(
            db.db(),
            pair_id,
            &[TypeArg::Invariant(string_ty), TypeArg::Invariant(var_b_ty)],
            Nullability::NotNull,
        ),
        dispatch: None,
    };
    pair_prop.check_dispatch(&mut ctx_gen, expr_gen);

    let bounds_b: Vec<Bound<'_>> = ctx_gen.pcla.bounds(var_b).collect();
    assert!(
        bounds_b.iter().any(|b| b.ty == int_ty),
        "expected postponed bound to Int, got {bounds_b:?}"
    );

    // When receiver solving fails (`String?` violates `<T : Any>`), no postponed bound is recorded.
    let mut ctx_fail = context_for(db.db(), sf, 4, 0);
    let expr_fail = find_expr(&ctx_fail, |e| matches!(e, Expr::Literal(_)));
    let var_c = ctx_fail.pcla.variable(expr_fail, 0);
    let var_c_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: var_c,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let failing_prop = Property {
        name: ResolvedName::Member {
            owner: facade,
            member_index: 3,
        },
        ty: int_ty,
        receiver: applied_ty(
            db.db(),
            pair_id,
            &[
                TypeArg::Invariant(string_nullable),
                TypeArg::Invariant(var_c_ty),
            ],
            Nullability::NotNull,
        ),
        dispatch: None,
    };
    failing_prop.check_dispatch(&mut ctx_fail, expr_fail);
    assert_eq!(ctx_fail.pcla.bounds(var_c).count(), 0);
}
