// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::property_assignment_types`
//! (and `explicit_property_fields` through `assigned_type`).

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_candidate_mapping::property_assignment_types::assigned_type;
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    StubWalk, add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for,
    find_all_exprs_sorted, find_expr, member_index_named, resolve_class,
};

fn assign_targets<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    find_all_exprs_sorted(ctx, |e| matches!(e, Expr::Assign { .. }))
        .into_iter()
        .map(|id| match &ctx.bwsm.body.exprs[id] {
            Expr::Assign { target, .. } => *target,
            _ => unreachable!(),
        })
        .collect()
}

fn binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> vlie_hir_queries::BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

#[test]
fn local_ref_returns_resolved_binding_type_and_fresh_var_for_error_var_or_missing() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         fun caller() {\n\
             var ok: Int = 1\n\
             var err = 1\n\
             var open = 1\n\
             var unset = 1\n\
             ok = 2\n\
             err = 2\n\
             open = 2\n\
             unset = 2\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 0, 0);
    let targets = assign_targets(&ctx);
    assert_eq!(targets.len(), 4);

    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let b_ok = binding_named(&ctx, "ok");
    let b_err = binding_named(&ctx, "err");
    let b_open = binding_named(&ctx, "open");
    let fresh = ctx.table.fresh_var();

    ctx.binding_types.insert(b_ok, InferTy::Resolved(int_ty));
    ctx.binding_types
        .insert(b_err, InferTy::Resolved(Type::new_error(db.db())));
    ctx.binding_types.insert(b_open, fresh);

    // Resolved non-error binding type returns `InferTy::Resolved(int_ty)`.
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, targets[0]),
        InferTy::Resolved(ty) if ty == int_ty
    ));
    // Error binding type returns a fresh inference variable.
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, targets[1]),
        InferTy::Var(_)
    ));
    // Unresolved inference variable binding returns a fresh inference variable.
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, targets[2]),
        InferTy::Var(_)
    ));
    // Missing entry in `binding_types` returns a fresh inference variable.
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, targets[3]),
        InferTy::Var(_)
    ));
}

#[test]
fn member_property_path_returns_declared_type_with_generic_substitution_and_records_resolution() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box<T>(var item: T) {\n\
             var label: String = \"\"\n\
             fun update(v: T) {\n\
                 label = \"x\"\n\
                 item = v\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 0, 3);
    let targets = assign_targets(&ctx);
    assert_eq!(targets.len(), 2);

    let box_tid = resolve_class(db.db(), "demo", "Box");
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let t_param = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_tid,
            index: 0,
        },
        Nullability::NotNull,
    );

    let label_ty = assigned_type::<StubWalk>(&mut ctx, targets[0]);
    assert!(matches!(label_ty, InferTy::Resolved(ty) if ty == str_ty));
    assert_eq!(
        ctx.in_progress.path_resolutions.get(targets[0]),
        Some(&ResolvedName::Member {
            owner: box_tid,
            member_index: member_index_named(db.db(), box_tid, "label"),
        })
    );

    let item_ty = assigned_type::<StubWalk>(&mut ctx, targets[1]);
    assert!(matches!(item_ty, InferTy::Resolved(ty) if ty == t_param));
    assert_eq!(
        ctx.in_progress.path_resolutions.get(targets[1]),
        Some(&ResolvedName::Member {
            owner: box_tid,
            member_index: member_index_named(db.db(), box_tid, "item"),
        })
    );
}

#[test]
fn explicit_backing_field_property_returns_fresh_var_while_ordinary_property_returns_declared_type()
{
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         open class Base\n\
         class Sub : Base()\n\
         class Holder {\n\
             val withExplicit: Base\n\
                 field: Sub = Sub()\n\
             var ordinary: Base = Base()\n\
             fun assignBoth() {\n\
                 withExplicit = Sub()\n\
                 ordinary = Base()\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 2, 2);
    let targets = assign_targets(&ctx);
    assert_eq!(targets.len(), 2);

    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let base_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Base"),
        &[],
        Nullability::NotNull,
    );

    // Property with explicit backing field: `has_explicit_field` is true, so `assigned_type`
    // returns a fresh inference variable while still recording the resolved member.
    let explicit_ty = assigned_type::<StubWalk>(&mut ctx, targets[0]);
    assert!(matches!(explicit_ty, InferTy::Var(_)));
    assert_eq!(
        ctx.in_progress.path_resolutions.get(targets[0]),
        Some(&ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "withExplicit"),
        })
    );

    // Ordinary property without explicit backing field returns its declared `Base` type.
    let ordinary_ty = assigned_type::<StubWalk>(&mut ctx, targets[1]);
    assert!(matches!(ordinary_ty, InferTy::Resolved(ty) if ty == base_ty));
    assert_eq!(
        ctx.in_progress.path_resolutions.get(targets[1]),
        Some(&ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "ordinary"),
        })
    );
}

#[test]
fn nearer_lambda_receiver_property_shadows_enclosing_class_member_property() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Inner {\n\
             var value: Int = 0\n\
         }\n\
         fun withInner(block: Inner.() -> Unit) {}\n\
         class Outer {\n\
             var value: String = \"\"\n\
             fun run() {\n\
                 withInner {\n\
                     value = 1\n\
                 }\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 2, 1);
    let targets = assign_targets(&ctx);
    assert_eq!(targets.len(), 1);
    let target = targets[0];

    let inner_tid = resolve_class(db.db(), "demo", "Inner");
    let inner_ty = applied_ty(db.db(), inner_tid, &[], Nullability::NotNull);
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let lambda_expr = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let lambda_scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&target)
        .and_then(|&s| ctx.bwsm.scopes.lambda_scopes(s).next())
        .expect("expected lambda scope");
    ctx.lambda_receiver_scopes.insert(
        lambda_scope,
        LambdaReceiver {
            lambda: lambda_expr,
            ty: inner_ty,
        },
    );

    // Nearer lambda receiver (`Inner`) provides `ImplicitProperty::Declared` of type `Int`,
    // overriding `Outer.value: String` and recording `Inner.value` in `path_resolutions`.
    let res = assigned_type::<StubWalk>(&mut ctx, target);
    assert!(matches!(res, InferTy::Resolved(ty) if ty == int_ty));
    assert_eq!(
        ctx.in_progress.path_resolutions.get(target),
        Some(&ResolvedName::Extension {
            receiver: inner_tid,
            member_index: member_index_named(db.db(), inner_tid, "value"),
        })
    );
}

#[test]
fn nearer_lambda_receiver_resolves_extension_property_and_java_bean_property() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package demo;\n\
         public class JBean {\n\
             public int getCount() { return 0; }\n\
             public void setCount(int value) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box<T>\n\
         var <T> Box<T>.extSlot: T\n\
             get() = throw Exception()\n\
             set(v) {}\n\
         fun withBox(block: Box<String>.() -> Unit) {}\n\
         fun withBean(block: JBean.() -> Unit) {}\n\
         fun runExt() {\n\
             withBox {\n\
                 extSlot = \"hi\"\n\
             }\n\
         }\n\
         fun runJava() {\n\
             withBean {\n\
                 count = 5\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let box_tid = resolve_class(db.db(), "demo", "Box");
    let jbean_tid = resolve_class(db.db(), "demo", "JBean");
    let str_ty = applied_ty(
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
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let jbean_ty = applied_ty(db.db(), jbean_tid, &[], Nullability::NotNull);

    // 1. ImplicitProperty::Extension via lambda receiver `Box<String>`.
    let mut ctx_ext = context_for(db.db(), sf, 4, 0);
    let target_ext = assign_targets(&ctx_ext)[0];
    let lam_ext = find_expr(&ctx_ext, |e| matches!(e, Expr::Lambda { .. }));
    let scope_ext = ctx_ext
        .bwsm
        .scopes
        .expr_scopes
        .get(&target_ext)
        .and_then(|&s| ctx_ext.bwsm.scopes.lambda_scopes(s).next())
        .expect("expected lambda scope");
    ctx_ext.lambda_receiver_scopes.insert(
        scope_ext,
        LambdaReceiver {
            lambda: lam_ext,
            ty: box_str,
        },
    );
    let res_ext = assigned_type::<StubWalk>(&mut ctx_ext, target_ext);
    assert!(matches!(res_ext, InferTy::Resolved(ty) if ty == str_ty));
    assert!(
        ctx_ext
            .in_progress
            .path_resolutions
            .get(target_ext)
            .is_some()
    );

    // 2. ImplicitProperty::Java via lambda receiver `JBean`.
    let mut ctx_java = context_for(db.db(), sf, 5, 0);
    let target_java = assign_targets(&ctx_java)[0];
    let lam_java = find_expr(&ctx_java, |e| matches!(e, Expr::Lambda { .. }));
    let scope_java = ctx_java
        .bwsm
        .scopes
        .expr_scopes
        .get(&target_java)
        .and_then(|&s| ctx_java.bwsm.scopes.lambda_scopes(s).next())
        .expect("expected lambda scope");
    ctx_java.lambda_receiver_scopes.insert(
        scope_java,
        LambdaReceiver {
            lambda: lam_java,
            ty: jbean_ty,
        },
    );
    let res_java = assigned_type::<StubWalk>(&mut ctx_java, target_java);
    assert!(matches!(
        res_java,
        InferTy::Resolved(ty) if ty.with_nullability_stripped(db.db()) == int_ty.with_nullability_stripped(db.db())
    ));
}

#[test]
fn unresolved_path_multi_segment_path_and_non_path_targets_return_fresh_var() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box { var field: Int = 0 }\n\
         class Broken { var bad: MissingType = null }\n\
         fun caller(b: Box, arr: Array<Int>) {\n\
             unknownVar = 1\n\
             b.field = 2\n\
             arr[0] = 3\n\
         }\n\
         fun brokenAssign() {\n\
             val x = 1\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 2, 0);
    let targets = assign_targets(&ctx);
    assert_eq!(targets.len(), 3);

    // 1. Unresolved single-segment path -> fresh var, and `ResolvedName::Error` is NOT stored.
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, targets[0]),
        InferTy::Var(_)
    ));
    assert!(ctx.in_progress.path_resolutions.get(targets[0]).is_none());

    // 2. FieldAccess (`b.field`) -> `_ => None` -> fresh var.
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, targets[1]),
        InferTy::Var(_)
    ));

    // 3. Index (`arr[0]`) -> `_ => None` -> fresh var.
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, targets[2]),
        InferTy::Var(_)
    ));

    // 4. Literal expression (non-LocalRef, non-Path) -> fresh var.
    let lit = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert!(matches!(
        assigned_type::<StubWalk>(&mut ctx, lit),
        InferTy::Var(_)
    ));
}

#[test]
fn member_property_with_unresolved_declared_type_falls_back_to_fresh_var() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Holder {\n\
             var broken: NoSuchType = null\n\
             fun assign() {\n\
                 broken = 1\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = context_for(db.db(), sf, 0, 1);
    let target = assign_targets(&ctx)[0];
    let holder_tid = resolve_class(db.db(), "demo", "Holder");

    // Declared type has `TypeKind::Error` (`ty.has_error(db) == true`) -> returns fresh var.
    let ty = assigned_type::<StubWalk>(&mut ctx, target);
    assert!(matches!(ty, InferTy::Var(_)));
    assert_eq!(
        ctx.in_progress.path_resolutions.get(target),
        Some(&ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "broken"),
        })
    );
}
