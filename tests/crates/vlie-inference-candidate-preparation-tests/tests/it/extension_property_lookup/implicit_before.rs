// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `extension_property_lookup::before` and `ImplicitProperty`.

use vlie_hir_queries::{BindingId, Expr};
use vlie_inference_candidate_preparation::extension_property_lookup::{ImplicitProperty, before};
use vlie_inference_candidate_preparation::java_property_lookup::JavaPropertyOps as _;
use vlie_inference_context::context::{InferenceContext, LambdaReceiver};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::Nullability;

use super::{FirstWalk, find_path_expr, lambda_scopes_of};
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_all_exprs_sorted,
    find_expr, member_index_named, resolve_class,
};

fn binding_named<'db>(ctx: &InferenceContext<'db>, name: &str) -> BindingId<'db> {
    ctx.bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name.as_str() == name).then_some(id))
        .unwrap_or_else(|| panic!("expected binding `{name}`"))
}

// ── Precedence: declared member > Java getter > extension property ─────────

#[test]
fn before_orders_declared_property_before_java_getter_before_extension_on_lambda_receiver() {
    let mut db = TestDb::new();
    let (_jsf, _) = db.add_java(
        "public class JavaBean {\n\
             public String getTitle() { return \"\"; }\n\
             public int getOnlyGetter() { return 1; }\n\
         }\n",
    );
    let (ksf, _) = db.add_kotlin(
        "class KtSub : JavaBean() {\n\
             val title: Int = 42\n\
         }\n\
         val JavaBean.title: Boolean get() = false\n\
         val JavaBean.onlyGetter: Boolean get() = false\n\
         val JavaBean.onlyExt: String get() = \"ext\"\n\
         fun runWith(f: KtSub.() -> Unit) {}\n\
         fun caller() {\n\
             runWith { title }\n\
         }\n",
    );
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let kt_sub_id = resolve_class(db.db(), "", "KtSub");
    let kt_sub_ty = applied_ty(db.db(), kt_sub_id, &[], Nullability::NotNull);
    let int_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let mut ctx = context_for(db.db(), ksf, 5, 0);
    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let expr = find_path_expr(&ctx, "title");
    let lam_scope = lambda_scopes_of(&ctx, expr)[0];
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam,
            ty: kt_sub_ty,
        },
    );

    // 1. Declared Kotlin property `KtSub.title: Int` beats both Java `getTitle()` and extension.
    match before::<FirstWalk>(&ctx, expr, "title", &[]).expect("Declared title") {
        ImplicitProperty::Declared(res, ty) => {
            assert!(
                matches!(res, ResolvedName::Extension { receiver, .. } if receiver == kt_sub_id)
            );
            assert_eq!(ty, int_ty);
        }
        _ => panic!("expected ImplicitProperty::Declared"),
    }

    // 2. Java getter `getOnlyGetter()` beats extension `JavaBean.onlyGetter`.
    match before::<FirstWalk>(&ctx, expr, "onlyGetter", &[]).expect("Java onlyGetter") {
        ImplicitProperty::Java(prop) => {
            assert_eq!(prop.name().as_str(), "onlyGetter");
            assert_eq!(prop.ty(&ctx), int_ty);
        }
        _ => panic!("expected ImplicitProperty::Java"),
    }

    // 3. Extension property `JavaBean.onlyExt` answers when neither member nor Java getter exists.
    match before::<FirstWalk>(&ctx, expr, "onlyExt", &[]).expect("Extension onlyExt") {
        ImplicitProperty::Extension(prop) => {
            assert_eq!(prop.ty, str_ty);
            assert_eq!(prop.receiver, kt_sub_ty);
        }
        _ => panic!("expected ImplicitProperty::Extension"),
    }

    // 4. Absent property returns None.
    assert!(before::<FirstWalk>(&ctx, expr, "absent", &[]).is_none());
}

// ── Found-boundary rules: local stops tower, non-value function does not ───

#[test]
fn before_stops_at_local_read_candidate_but_ignores_function_only_found_entries() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box { val value: String = \"ok\" }\n\
         fun value() {}\n\
         fun withBox(f: Box.() -> Unit) {}\n\
         fun caller(localVal: Int) {\n\
             withBox { value }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let box_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "", "Box"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let mut ctx = context_for(db.db(), sf, 3, 0);
    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let expr = find_path_expr(&ctx, "value");
    let lam_scope = lambda_scopes_of(&ctx, expr)[0];
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam,
            ty: box_ty,
        },
    );

    // Local variable in `found` stops implicit receiver search -> None.
    let local_b = binding_named(&ctx, "localVal");
    assert!(before::<FirstWalk>(&ctx, expr, "value", &[ResolvedName::Local(local_b)]).is_none());

    // Function-only `found` candidate is not a read candidate, so it does NOT stop the tower.
    let fn_found = ResolvedName::TopLevelFn {
        file: sf.file_id(ctx.db),
        item_index: 1,
    };
    match before::<FirstWalk>(&ctx, expr, "value", &[fn_found]).expect("Box.value past fn") {
        ImplicitProperty::Declared(_, ty) => assert_eq!(ty, str_ty),
        _ => panic!("expected ImplicitProperty::Declared"),
    }
}

// ── Nullable receiver skip when `found` is non-empty vs empty ──────────────

#[test]
fn before_skips_nullable_lambda_receiver_when_found_is_non_empty_but_uses_it_when_empty() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Box { val tag: String = \"inner\" }\n\
         fun withBox(f: Box?.() -> Unit) {}\n\
         class Host {\n\
             val tag: Int = 1\n\
             fun caller() {\n\
                 withBox { tag }\n\
             }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let host_id = resolve_class(db.db(), "", "Host");
    let box_id = resolve_class(db.db(), "", "Box");
    let tag_idx = member_index_named(db.db(), host_id, "tag");
    let caller_idx = member_index_named(db.db(), host_id, "caller");
    let box_q = applied_ty(db.db(), box_id, &[], Nullability::Nullable);
    let str_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let mut ctx = context_for(db.db(), sf, 2, caller_idx);
    let lam = find_expr(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let expr = find_path_expr(&ctx, "tag");
    let lam_scope = lambda_scopes_of(&ctx, expr)[0];
    ctx.lambda_receiver_scopes.insert(
        lam_scope,
        LambdaReceiver {
            lambda: lam,
            ty: box_q,
        },
    );

    let outer_found = ResolvedName::Member {
        owner: host_id,
        member_index: tag_idx,
    };

    // With non-empty `found` (Host.tag), nullable lambda receiver `Box?` is skipped -> None.
    assert!(before::<FirstWalk>(&ctx, expr, "tag", &[outer_found]).is_none());

    // With empty `found`, nullable lambda receiver `Box?` is NOT skipped -> finds `Box.tag`.
    match before::<FirstWalk>(&ctx, expr, "tag", &[]).expect("nullable lambda fallback") {
        ImplicitProperty::Declared(res, ty) => {
            assert!(matches!(res, ResolvedName::Extension { receiver, .. } if receiver == box_id));
            assert_eq!(ty, str_ty);
        }
        _ => panic!("expected ImplicitProperty::Declared on Box?"),
    }
}

// ── Denied member in `found` falls back to extension; hidden member fallback

#[test]
fn before_recovers_extension_when_found_member_is_denied_and_handles_hidden_fallback() {
    let mut db = TestDb::new();
    let (_j_sf, _) = db.add_java(
        "public class HiddenBean {\n\
             private String getSecret() { return \"\"; }\n\
         }\n",
    );
    let (k_sf, _) = db.add_kotlin(
        "class Vault {\n\
             private val locked: Int = 1\n\
         }\n\
         open class Base {\n\
             private val token: Int = 1\n\
         }\n\
         val Base.token: String get() = \"ext-token\"\n\
         fun withVault(f: Vault.() -> Unit) {}\n\
         fun withBean(f: HiddenBean.() -> Unit) {}\n\
         class Sub : Base() {\n\
             val openProp: Int = 0\n\
             fun caller() {\n\
                 withVault { locked }\n\
                 withBean { secret }\n\
                 token\n\
             }\n\
         }\n",
    );
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();

    let vault_id = resolve_class(db.db(), "", "Vault");
    let base_id = resolve_class(db.db(), "", "Base");
    let sub_id = resolve_class(db.db(), "", "Sub");
    let bean_id = resolve_class(db.db(), "", "HiddenBean");
    let vault_ty = applied_ty(db.db(), vault_id, &[], Nullability::NotNull);
    let bean_ty = applied_ty(db.db(), bean_id, &[], Nullability::NotNull);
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

    let token_idx = member_index_named(db.db(), base_id, "token");
    let open_idx = member_index_named(db.db(), sub_id, "openProp");
    let caller_idx = member_index_named(db.db(), sub_id, "caller");

    let mut ctx = context_for(db.db(), k_sf, 5, caller_idx);
    let locked_expr = find_path_expr(&ctx, "locked");
    let secret_expr = find_path_expr(&ctx, "secret");
    let token_expr = find_path_expr(&ctx, "token");

    let lambdas = find_all_exprs_sorted(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    assert_eq!(lambdas.len(), 2);

    let vault_scope = lambda_scopes_of(&ctx, locked_expr)[0];
    ctx.lambda_receiver_scopes.insert(
        vault_scope,
        LambdaReceiver {
            lambda: lambdas[0],
            ty: vault_ty,
        },
    );
    let bean_scope = lambda_scopes_of(&ctx, secret_expr)[0];
    ctx.lambda_receiver_scopes.insert(
        bean_scope,
        LambdaReceiver {
            lambda: lambdas[1],
            ty: bean_ty,
        },
    );

    // 1. Denied member `Base.token` in `found` falls back to in-scope extension `Base.token: String`.
    let denied_token = ResolvedName::Member {
        owner: base_id,
        member_index: token_idx,
    };
    match before::<FirstWalk>(&ctx, token_expr, "token", &[denied_token])
        .expect("extension fallback for denied member")
    {
        ImplicitProperty::Extension(prop) => {
            assert_eq!(prop.ty, str_ty);
        }
        _ => panic!("expected ImplicitProperty::Extension"),
    }

    // 2. Hidden property `Vault.locked` on lambda receiver returned as hidden fallback when `found` empty.
    match before::<FirstWalk>(&ctx, locked_expr, "locked", &[]).expect("hidden Vault.locked") {
        ImplicitProperty::Declared(res, ty) => {
            assert!(
                matches!(res, ResolvedName::Extension { receiver, .. } if receiver == vault_id)
            );
            assert_eq!(ty, int_ty);
        }
        _ => panic!("expected ImplicitProperty::Declared hidden fallback"),
    }

    // 3. When `found` has an accessible value (`Sub.openProp` or `ScriptProperty`), hidden fallback is suppressed!
    let accessible_found = ResolvedName::Member {
        owner: sub_id,
        member_index: open_idx,
    };
    assert!(before::<FirstWalk>(&ctx, locked_expr, "locked", &[accessible_found]).is_none());
    let script_found = ResolvedName::ScriptProperty {
        file: k_sf.file_id(ctx.db),
        item_index: 0,
    };
    assert!(before::<FirstWalk>(&ctx, locked_expr, "locked", &[script_found]).is_none());

    // 4. Hidden Java getter `HiddenBean.getSecret()` returned via `Getters::Any` fallback when `found` empty.
    match before::<FirstWalk>(&ctx, secret_expr, "secret", &[]).expect("hidden Java getter") {
        ImplicitProperty::Java(prop) => {
            assert_eq!(prop.name().as_str(), "secret");
            assert!(prop.is_hidden(&ctx));
        }
        _ => panic!("expected ImplicitProperty::Java hidden fallback"),
    }
}
