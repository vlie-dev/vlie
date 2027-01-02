// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_overload_applicability::receiver_reachability`].

use vlie_declaration_index::{declared_nested_type_id, locate_class_path, source_declarations};
use vlie_hir_queries::{Expr, FunctionLoc, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::Site;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_name_resolution::ResolvedName;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, member_index_named, resolve_class,
};

struct TowerFixture {
    db: TestDb,
    sf: SourceFile,
}

fn tower_fixture() -> TowerFixture {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Box<T>\n\
         open class Scope<T> {\n\
             fun Box<T>.consume() {}\n\
             fun plainMethod() {}\n\
         }\n\
         class PlainOwner {\n\
             fun Box<String>.plainExt() {}\n\
         }\n\
         class GenericOuter<T> {\n\
             inner class InnerHelper {\n\
                 fun Box<T>.innerExt() {}\n\
             }\n\
         }\n\
         class SubIntScope : Scope<Int>()\n\
         class Unrelated\n\
         class DualHost : Scope<String>() {\n\
             fun Scope<Int>.inExtension() {\n\
                 val probe = 1\n\
             }\n\
             inner class InnerScope : Scope<Int>() {\n\
                 fun inInner() {\n\
                     val probe = 2\n\
                 }\n\
             }\n\
         }\n\
         class NoScopeHost {\n\
             fun isolated() {\n\
                 val probe = 3\n\
             }\n\
         }\n\
         fun Box<String>.topExt() {}\n\
         fun topHost() {\n\
             val probe = 4\n\
         }\n",
    );
    db.seal_workspace();
    TowerFixture { db, sf }
}

fn context_for_class_method<'db>(
    db: &'db TestDb,
    sf: SourceFile,
    owner: TypeId<'db>,
    method_name: &str,
) -> InferenceContext<'db> {
    let tree = source_declarations(db.db(), sf);
    let loc = locate_class_path(tree, &owner.fqn(db.db()).class_path)
        .expect("expected class in item tree");
    let member_idx = member_index_named(db.db(), owner, method_name);
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), loc, member_idx);
    let bwsm = function_body(db.db(), func);
    let fim = file_import_map(db.db(), sf);
    InferenceContext::new(db.db(), func, bwsm, fim)
}

fn dispatch_base<'db>(db: &'db TestDb, ty: Type<'db>) -> TypeId<'db> {
    match ty.kind(db.db()) {
        TypeKind::Applied { base, .. } => *base,
        other => panic!("expected Applied dispatch type, got {other:?}"),
    }
}

#[test]
fn declared_has_no_dispatch_and_derefs_to_resolved_name() {
    let fx = tower_fixture();
    let db = fx.db.db();
    let scope_id = resolve_class(db, "demo", "Scope");
    let consume_idx = member_index_named(db, scope_id, "consume");

    let name = ResolvedName::Member {
        owner: scope_id,
        member_index: consume_idx,
    };
    let reached = Reached::declared(name.clone());

    assert_eq!(reached.name, name);
    assert_eq!(&*reached, &name);
    assert_eq!(reached.dispatch, None);
    assert_eq!(reached.dispatch_type(), None);
    assert!(!reached.is_dispatched());
}

#[test]
fn through_attaches_dispatch_only_for_generic_owners_and_enclosing_generics() {
    let fx = tower_fixture();
    let db = fx.db.db();

    let scope_id = resolve_class(db, "demo", "Scope");
    let plain_id = resolve_class(db, "demo", "PlainOwner");
    let gen_outer_id = resolve_class(db, "demo", "GenericOuter");
    let inner_helper_id =
        declared_nested_type_id(db, gen_outer_id, "InnerHelper").expect("InnerHelper");
    let str_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let scope_str = applied_ty(
        db,
        scope_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let plain_ty = applied_ty(db, plain_id, &[], Nullability::NotNull);
    let inner_ty = applied_ty(db, inner_helper_id, &[], Nullability::NotNull);

    let no_scope_id = resolve_class(db, "demo", "NoScopeHost");
    let ctx = context_for_class_method(&fx.db, fx.sf, no_scope_id, "isolated");

    let scope_ext = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };
    let via_scope = Reached::through(&ctx, scope_ext.clone(), scope_str);
    assert!(via_scope.is_dispatched());
    assert_eq!(via_scope.dispatch_type(), Some(scope_str));
    assert_eq!(&*via_scope, &scope_ext);

    // Extension variant on generic owner also retains dispatch.
    let ext_variant = ResolvedName::Extension {
        receiver: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };
    let via_ext_variant = Reached::through(&ctx, ext_variant, scope_str);
    assert_eq!(via_ext_variant.dispatch_type(), Some(scope_str));

    // Inner class of a generic outer class has generic_owner == Some(InnerHelper).
    let inner_ext = ResolvedName::Member {
        owner: inner_helper_id,
        member_index: member_index_named(db, inner_helper_id, "innerExt"),
    };
    let via_inner = Reached::through(&ctx, inner_ext, inner_ty);
    assert!(via_inner.is_dispatched());
    assert_eq!(via_inner.dispatch_type(), Some(inner_ty));

    // Non-generic owner drops dispatch.
    let plain_ext = ResolvedName::Member {
        owner: plain_id,
        member_index: member_index_named(db, plain_id, "plainExt"),
    };
    let via_plain = Reached::through(&ctx, plain_ext, plain_ty);
    assert!(!via_plain.is_dispatched());
    assert_eq!(via_plain.dispatch_type(), None);

    // Top-level function has no generic owner and drops dispatch.
    let tree = source_declarations(db, fx.sf);
    let top_idx = tree
        .items
        .iter()
        .position(|i| matches!(i, vlie_item_tree::Item::Function(f) if f.name.as_str() == "topExt"))
        .expect("topExt") as u32;
    let top_name = ResolvedName::TopLevelFn {
        file: fx.sf.file_id(db),
        item_index: top_idx,
    };
    let via_top = Reached::through(&ctx, top_name, scope_str);
    assert!(!via_top.is_dispatched());
    assert_eq!(via_top.dispatch_type(), None);
}

#[test]
fn site_projects_dispatched_receiver_and_falls_back_to_declared() {
    let fx = tower_fixture();
    let db = fx.db.db();

    let scope_id = resolve_class(db, "demo", "Scope");
    let sub_int_id = resolve_class(db, "demo", "SubIntScope");
    let unrelated_id = resolve_class(db, "demo", "Unrelated");
    let int_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let scope_int = applied_ty(
        db,
        scope_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let sub_int = applied_ty(db, sub_int_id, &[], Nullability::NotNull);
    let unrelated = applied_ty(db, unrelated_id, &[], Nullability::NotNull);

    let no_scope_id = resolve_class(db, "demo", "NoScopeHost");
    let ctx = context_for_class_method(&fx.db, fx.sf, no_scope_id, "isolated");

    let consume = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };

    // Declared candidate produces Site::Declared.
    assert!(matches!(
        Reached::declared(consume.clone()).site(&ctx),
        Site::Declared
    ));

    // Direct Scope<Int> dispatch produces Site::Receiver with ty == Scope<Int>.
    let direct = Reached::through(&ctx, consume.clone(), scope_int);
    match direct.site(&ctx) {
        Site::Receiver(recv) => {
            assert_eq!(recv.ty, scope_int);
            assert_eq!(recv.whole, scope_int);
            assert_eq!(recv.written, Some(scope_int));
        }
        other => panic!("expected Site::Receiver, got {other:?}"),
    }

    // Subtype SubIntScope : Scope<Int> keeps whole == SubIntScope and projects ty.
    let via_sub = Reached::through(&ctx, consume.clone(), sub_int);
    match via_sub.site(&ctx) {
        Site::Receiver(recv) => {
            assert_eq!(recv.whole, sub_int);
            assert_eq!(recv.written, Some(sub_int));
        }
        other => panic!("expected Site::Receiver for subtype dispatch, got {other:?}"),
    }

    // Unrelated dispatch type cannot supply Scope's members -> Site::Declared.
    let via_unrelated = Reached::through(&ctx, consume, unrelated);
    assert!(matches!(via_unrelated.site(&ctx), Site::Declared));
}

#[test]
fn among_returns_matching_reached_entry_or_falls_back_to_declared() {
    let fx = tower_fixture();
    let db = fx.db.db();

    let scope_id = resolve_class(db, "demo", "Scope");
    let plain_id = resolve_class(db, "demo", "PlainOwner");
    let int_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let scope_int = applied_ty(
        db,
        scope_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let scope_str = applied_ty(
        db,
        scope_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );

    let consume = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };
    let other = ResolvedName::Member {
        owner: plain_id,
        member_index: member_index_named(db, plain_id, "plainExt"),
    };

    let list = [
        Reached {
            name: consume.clone(),
            dispatch: Some(scope_int),
        },
        Reached {
            name: consume.clone(),
            dispatch: Some(scope_str),
        },
    ];

    let found = Reached::among(&list, &consume);
    assert_eq!(found.dispatch_type(), Some(scope_int));

    let missing = Reached::among(&list, &other);
    assert_eq!(missing, Reached::declared(other));
}

#[test]
fn find_and_refused_follow_innermost_first_and_outermost_last_order() {
    let fx = tower_fixture();
    let db = fx.db.db();

    let scope_id = resolve_class(db, "demo", "Scope");
    let dual_host_id = resolve_class(db, "demo", "DualHost");
    let int_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let scope_int = applied_ty(
        db,
        scope_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );

    let consume = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };
    let plain_method = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "plainMethod"),
    };

    // Inside `DualHost.inExtension`: implicit receivers are `[Scope<Int>, DualHost]`.
    let ctx = context_for_class_method(&fx.db, fx.sf, dual_host_id, "inExtension");
    let expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    // `find` with permissive predicate picks innermost (`Scope<Int>`).
    let innermost = Reached::find(&ctx, expr, &consume, &|_| true).expect("innermost match");
    assert_eq!(
        innermost.dispatch_type(),
        Some(scope_int),
        "got {:?}, expected {:?}",
        innermost
            .dispatch_type()
            .map(|t| (t.kind(db), t.nullability(db))),
        (scope_int.kind(db), scope_int.nullability(db))
    );

    // `find` skipping innermost picks outer (`DualHost`).
    let outer = Reached::find(&ctx, expr, &consume, &|cand| {
        cand.dispatch_type()
            .is_some_and(|ty| dispatch_base(&fx.db, ty) == dual_host_id)
    })
    .expect("outer match");
    assert_eq!(
        outer.dispatch_type().map(|ty| dispatch_base(&fx.db, ty)),
        Some(dual_host_id)
    );

    // `find` rejecting all returns None.
    assert_eq!(Reached::find(&ctx, expr, &consume, &|_| false), None);

    // `refused` pops the last sighting (outermost `DualHost`).
    let refused = Reached::refused(&ctx, expr, &consume);
    assert_eq!(
        refused.dispatch_type().map(|ty| dispatch_base(&fx.db, ty)),
        Some(dual_host_id)
    );

    // Non-extension member of generic class is never dispatched even when
    // implicit receivers match its owner.
    let non_ext = Reached::find(&ctx, expr, &plain_method, &|_| true).expect("non-extension");
    assert_eq!(non_ext, Reached::declared(plain_method.clone()));
    assert_eq!(
        Reached::refused(&ctx, expr, &plain_method),
        Reached::declared(plain_method)
    );

    // Inside `NoScopeHost.isolated`: no implicit receiver matches `Scope`, so
    // both `find` and `refused` fall back to `Reached::declared`.
    let no_scope_id = resolve_class(db, "demo", "NoScopeHost");
    let isolated_ctx = context_for_class_method(&fx.db, fx.sf, no_scope_id, "isolated");
    let isolated_expr = find_expr(&isolated_ctx, |e| matches!(e, Expr::Literal(_)));
    assert_eq!(
        Reached::find(&isolated_ctx, isolated_expr, &consume, &|_| true),
        Some(Reached::declared(consume.clone()))
    );
    assert_eq!(
        Reached::refused(&isolated_ctx, isolated_expr, &consume),
        Reached::declared(consume)
    );
}

#[test]
fn all_selects_matching_dispatch_across_names_and_falls_back_to_innermost() {
    let fx = tower_fixture();
    let db = fx.db.db();

    let scope_id = resolve_class(db, "demo", "Scope");
    let plain_id = resolve_class(db, "demo", "PlainOwner");
    let dual_host_id = resolve_class(db, "demo", "DualHost");
    let inner_scope_id =
        declared_nested_type_id(db, dual_host_id, "InnerScope").expect("InnerScope");

    let consume = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };
    let plain_ext = ResolvedName::Member {
        owner: plain_id,
        member_index: member_index_named(db, plain_id, "plainExt"),
    };

    // Inside `DualHost.InnerScope.inInner`: implicit receivers are `[InnerScope, DualHost]`.
    let ctx = context_for_class_method(&fx.db, fx.sf, inner_scope_id, "inInner");
    let expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    // Predicate picks outer `DualHost` for `consume`; single-sighting `plain_ext`
    // stays declared even though predicate returns false for it.
    let picked = Reached::all(&ctx, expr, [consume.clone(), plain_ext.clone()], &|cand| {
        cand.dispatch_type()
            .is_some_and(|ty| dispatch_base(&fx.db, ty) == dual_host_id)
    });
    assert_eq!(picked.len(), 2);
    assert_eq!(
        picked[0]
            .dispatch_type()
            .map(|ty| dispatch_base(&fx.db, ty)),
        Some(dual_host_id)
    );
    assert_eq!(picked[1], Reached::declared(plain_ext.clone()));

    // When predicate accepts none of the multiple sightings, `all` falls back to
    // index 0 (innermost `InnerScope`).
    let fallback = Reached::all(&ctx, expr, [consume.clone(), plain_ext.clone()], &|_| false);
    assert_eq!(fallback.len(), 2);
    assert_eq!(
        fallback[0]
            .dispatch_type()
            .map(|ty| dispatch_base(&fx.db, ty)),
        Some(inner_scope_id)
    );
    assert_eq!(fallback[1], Reached::declared(plain_ext));
}

#[test]
fn on_value_picks_innermost_implicit_receiver_whose_extension_accepts_value() {
    let fx = tower_fixture();
    let db = fx.db.db();

    let scope_id = resolve_class(db, "demo", "Scope");
    let box_id = resolve_class(db, "demo", "Box");
    let dual_host_id = resolve_class(db, "demo", "DualHost");
    let int_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let bool_ty = applied_ty(
        db,
        resolve_class(db, "kotlin", "Boolean"),
        &[],
        Nullability::NotNull,
    );

    let scope_int = applied_ty(
        db,
        scope_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let box_int = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let box_str = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let box_bool = applied_ty(
        db,
        box_id,
        &[TypeArg::Invariant(bool_ty)],
        Nullability::NotNull,
    );

    let consume = ResolvedName::Member {
        owner: scope_id,
        member_index: member_index_named(db, scope_id, "consume"),
    };

    // Inside `DualHost.inExtension`: innermost is `Scope<Int>`, outer is `DualHost : Scope<String>`.
    let ctx = context_for_class_method(&fx.db, fx.sf, dual_host_id, "inExtension");
    let expr = find_expr(&ctx, |e| matches!(e, Expr::Literal(_)));

    // Box<Int> fits innermost `Scope<Int>`.
    let for_int = Reached::on_value(&ctx, expr, &consume, box_int);
    assert_eq!(for_int.dispatch_type(), Some(scope_int));

    // Box<String> fails `Scope<Int>` and fits outer `DualHost : Scope<String>`.
    let for_str = Reached::on_value(&ctx, expr, &consume, box_str);
    assert_eq!(
        for_str.dispatch_type().map(|ty| dispatch_base(&fx.db, ty)),
        Some(dual_host_id)
    );

    // Box<Boolean> fits neither, so `on_value` falls back to the innermost (`Scope<Int>`).
    let for_bool = Reached::on_value(&ctx, expr, &consume, box_bool);
    assert_eq!(for_bool.dispatch_type(), Some(scope_int));

    // Top-level context with no implicit receivers returns `Reached::declared`.
    let tree = source_declarations(db, fx.sf);
    let top_idx = tree
        .items
        .iter()
        .position(
            |i| matches!(i, vlie_item_tree::Item::Function(f) if f.name.as_str() == "topHost"),
        )
        .expect("topHost") as u32;
    let top_ctx = context_for(db, fx.sf, top_idx, 0);
    let top_expr = find_expr(&top_ctx, |e| matches!(e, Expr::Literal(_)));
    let at_top = Reached::on_value(&top_ctx, top_expr, &consume, box_str);
    assert_eq!(at_top, Reached::declared(consume));
}
