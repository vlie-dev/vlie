// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `SelectionLookup`, `creation_constructors`,
//! `class_has_only_api_unavailable_constructors`, and `sam_constructor_applicable`.

use vlie_hir_queries::Expr;
use vlie_inference_invocation_checks::receiver_and_constructor_selection::{
    SelectionLookup, class_has_only_api_unavailable_constructors, creation_constructors,
    sam_constructor_applicable,
};
use vlie_inference_receiver_constraints::receiver_call_constraints::ReceiverCall;
use vlie_inference_type_attribution::invocation_types::Pass;
use vlie_item_tree::{Name, TypeRef, Visibility};
use vlie_salsa::TestDb;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr, resolve_class,
};

// ── SelectionLookup ────────────────────────────────────────────────────────

#[test]
fn selection_lookup_builds_outer_supers_class_name_flag_and_receiver_type() {
    let (mut db, sf) = TestDb::single_java(
        "interface Base<T> {}\n\
         class Outer<O> {\n\
             class Inner<I> implements Base<I> {}\n\
         }\n\
         class Use { void m() { f(); } void f() {} }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let rc = ReceiverCall {
        expr_id: call_expr,
        method_name: "f",
        args: &[],
        arg_tys: &[],
        type_args: &[],
        pass: Pass::Final,
    };

    let base_id = resolve_class(ctx.db, "", "Base");
    let outer_id = resolve_class(ctx.db, "", "Outer");
    let inner_id = vlie_declaration_index::declared_nested_type_id(ctx.db, outer_id, "Inner")
        .expect("Outer.Inner");
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "String"),
        &[],
        Nullability::Unknown,
    );
    let number_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Number"),
        &[],
        Nullability::Unknown,
    );

    let outer_ty = applied_ty(
        ctx.db,
        outer_id,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );
    let inner_site = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([TypeArg::Invariant(number_ty)]),
            outer: Some(outer_ty),
        },
        Nullability::NotNull,
    );

    // at_site preserves outer, written site, parameterized supers, and clears through_class_name.
    let lookup = SelectionLookup::at_site(&ctx, &rc, inner_site).expect("Applied site succeeds");
    assert_eq!(lookup.tid, inner_id);
    assert_eq!(lookup.outer, Some(outer_ty));
    assert_eq!(lookup.site, inner_site);
    assert_eq!(lookup.written, Some(inner_site));
    assert!(!lookup.through_class_name);
    assert!(
        lookup
            .supers
            .iter()
            .any(|s| matches!(s.kind(ctx.db), TypeKind::Applied { base, args, .. } if *base == base_id && args.len() == 1)),
        "supers must include parameterized Base<Number>, got {:?}",
        lookup.supers
    );

    // receiver_type strips `outer` while keeping `tid` and `receiver_args`.
    let recv_ty = lookup.receiver_type(&ctx);
    assert!(matches!(
        recv_ty.kind(ctx.db),
        TypeKind::Applied { base, args, outer: None } if *base == inner_id && args.len() == 1
    ));

    // at_class_name sets through_class_name = true.
    let class_lookup =
        SelectionLookup::at_class_name(&ctx, &rc, inner_site).expect("at_class_name succeeds");
    assert!(class_lookup.through_class_name);

    // Non-Applied types return None from at_site and at_class_name.
    let int_ty = Type::new(
        ctx.db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    assert!(SelectionLookup::at_site(&ctx, &rc, int_ty).is_none());
    assert!(SelectionLookup::at_class_name(&ctx, &rc, int_ty).is_none());

    // SelectionLookup::new with site = None leaves written = None and outer = None.
    let bare = SelectionLookup::new(&ctx, &rc, inner_id, &[TypeArg::Invariant(number_ty)], None);
    assert!(bare.outer.is_none());
    assert!(bare.written.is_none());
    assert!(!bare.through_class_name);
}

// ── creation_constructors & class_has_only_api_unavailable_constructors ────

#[test]
fn creation_constructors_handles_java_default_and_visibility_for_simple_vs_anonymous_creation() {
    let (mut db, caller_sf) = TestDb::single_java(
        "package caller;\n\
         class Sub extends other.Ctors {\n\
             void m() {}\n\
         }\n\
         class Unrelated {\n\
             void m() {}\n\
         }",
    );
    let (other_sf, _) = db.add_java(
        "package other;\n\
         public class ImplicitDefault {}\n\
         public class Ctors {\n\
             public Ctors(int a) {}\n\
             protected Ctors(String s) {}\n\
             Ctors(long l) {}\n\
             private Ctors(boolean b) {}\n\
         }\n\
         class SamePkg {\n\
             void m() {}\n\
         }",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();

    let sub_ctx = context_for(db.db(), caller_sf, 0, 0);
    let unrelated_ctx = context_for(db.db(), caller_sf, 1, 0);
    let same_pkg_ctx = context_for(db.db(), other_sf, 2, 0);

    let default_id = resolve_class(sub_ctx.db, "other", "ImplicitDefault");
    let ctors_id = resolve_class(sub_ctx.db, "other", "Ctors");

    // Source class with no explicit constructors yields default_only = true.
    let default_info =
        creation_constructors(&sub_ctx, default_id, true).expect("default class info");
    assert!(default_info.default_only);
    assert!(default_info.candidates.is_empty());
    assert!(default_info.hidden.is_empty());
    assert!(default_info.first_visibility.is_none());
    assert!(!default_info.had_unavailable_api);

    // Subclass in another package with `simple_creation = true`: JLS 6.6.2.2 hides protected too!
    let sub_simple = creation_constructors(&sub_ctx, ctors_id, true).expect("ctors info");
    assert!(!sub_simple.default_only);
    assert_eq!(sub_simple.first_visibility, Some(Visibility::Public));
    assert_eq!(sub_simple.candidates.len(), 1);
    assert_eq!(sub_simple.hidden.len(), 3);

    // Subclass in another package with `simple_creation = false` (anonymous subclass): protected is accessible.
    let sub_anon = creation_constructors(&sub_ctx, ctors_id, false).expect("ctors info");
    assert_eq!(sub_anon.candidates.len(), 2);
    assert_eq!(sub_anon.hidden.len(), 2);

    // Unrelated class in another package with `simple_creation = true`: only public is accessible.
    let unrel_simple = creation_constructors(&unrelated_ctx, ctors_id, true).expect("ctors info");
    assert_eq!(unrel_simple.candidates.len(), 1);
    assert_eq!(unrel_simple.hidden.len(), 3);

    // Anonymous subclass creation (`simple_creation = false`) creates a subclass of `other.Ctors`,
    // so JLS 6.6.2.2 grants access to `protected` constructors even from an unrelated enclosing class.
    let unrel_anon = creation_constructors(&unrelated_ctx, ctors_id, false).expect("ctors info");
    assert_eq!(unrel_anon.candidates.len(), 2);
    assert_eq!(unrel_anon.hidden.len(), 2);

    // Same-package peer: public, protected, and package-private are accessible; only private is hidden.
    let peer = creation_constructors(&same_pkg_ctx, ctors_id, true).expect("ctors info");
    assert_eq!(peer.candidates.len(), 3);
    assert_eq!(peer.hidden.len(), 1);
    assert_eq!(peer.hidden[0].1, Visibility::Private);
}

#[test]
fn creation_constructors_supports_local_java_classes_and_kotlin_api_hidden_constructors() {
    // 1. Java local class inside method body (DeclOrigin::Local).
    let (mut jdb, jsf) = TestDb::single_java(
        "class Host {\n\
             void m() {\n\
                 class LocalWithCtor { LocalWithCtor(int x) {} }\n\
                 class LocalDefault {}\n\
             }\n\
         }",
    );
    add_java_lang_stubs(&mut jdb);
    jdb.seal_workspace();
    let jctx = context_for(jdb.db(), jsf, 0, 0);
    assert_eq!(jctx.bwsm.body.local_classes.len(), 2);
    let local_with_ctor =
        vlie_hir_queries::local_class_type_id(jctx.db, &jctx.bwsm.body, jctx.func, 0)
            .expect("local class 0");
    let local_default =
        vlie_hir_queries::local_class_type_id(jctx.db, &jctx.bwsm.body, jctx.func, 1)
            .expect("local class 1");

    let info_ctor =
        creation_constructors(&jctx, local_with_ctor, true).expect("local class with ctor");
    assert!(!info_ctor.default_only);
    assert_eq!(info_ctor.candidates.len(), 1);

    let info_def = creation_constructors(&jctx, local_default, true).expect("local default class");
    assert!(info_def.default_only);
    assert!(info_def.candidates.is_empty());

    // 2. Kotlin class with only DeprecationLevel.HIDDEN constructor vs mixed vs Kotlin annotation.
    let (mut kdb, ksf) = TestDb::single_kotlin(
        "class OnlyHidden {\n\
             @Deprecated(\"hidden\", level = DeprecationLevel.HIDDEN)\n\
             constructor(x: Int)\n\
         }\n\
         class MixedHidden {\n\
             @Deprecated(\"hidden\", level = DeprecationLevel.HIDDEN)\n\
             constructor(x: Int)\n\
             constructor(s: String)\n\
         }\n\
         class ProtOnly protected constructor()\n\
         annotation class MyAnn\n\
         fun use() {}",
    );
    add_kotlin_stdlib_stubs(&mut kdb);
    kdb.seal_workspace();
    let kctx = context_for(kdb.db(), ksf, 4, 0);

    let only_hidden = resolve_class(kctx.db, "", "OnlyHidden");
    let mixed_hidden = resolve_class(kctx.db, "", "MixedHidden");
    let prot_only = resolve_class(kctx.db, "", "ProtOnly");
    let my_ann = resolve_class(kctx.db, "", "MyAnn");

    assert!(class_has_only_api_unavailable_constructors(
        &kctx,
        only_hidden
    ));
    assert!(!class_has_only_api_unavailable_constructors(
        &kctx,
        mixed_hidden
    ));
    assert!(!class_has_only_api_unavailable_constructors(
        &kctx, prot_only
    ));

    let prot_info = creation_constructors(&kctx, prot_only, true).expect("ProtOnly info");
    assert!(prot_info.candidates.is_empty());
    assert_eq!(prot_info.hidden.len(), 1);
    assert_eq!(prot_info.hidden[0].1, Visibility::Protected);

    let ann_info = creation_constructors(&kctx, my_ann, true).expect("Kotlin annotation info");
    assert!(ann_info.default_only);
}

// ── sam_constructor_applicable ─────────────────────────────────────────────

#[test]
fn sam_constructor_applicable_checks_arity_function_compatibility_and_explicit_type_args() {
    let (mut db, sf) = TestDb::single_kotlin(
        "fun interface Mapper<A, B> { fun map(a: A): B }\n\
         class NotSam\n\
         fun use() {\n\
             Mapper<String, Int> { 1 }\n\
         }",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let call_expr = find_expr(&ctx, |e| matches!(e, Expr::Call { .. }));
    let mapper_id = resolve_class(ctx.db, "", "Mapper");
    let not_sam_id = resolve_class(ctx.db, "", "NotSam");
    let string_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let good_fn = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([string_ty]),
            ret: int_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let bad_fn = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty]),
            ret: string_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );

    let type_args = [
        TypeRef::named([], Name::new("String")),
        TypeRef::named([], Name::new("Int")),
    ];

    // Wrong arity (0 args or 2 args) -> false.
    let zero_call = ReceiverCall {
        expr_id: call_expr,
        method_name: "Mapper",
        args: &[],
        arg_tys: &[],
        type_args: &type_args,
        pass: Pass::Final,
    };
    assert!(!sam_constructor_applicable(&ctx, &zero_call, mapper_id));

    let two_tys = [InferTy::Resolved(good_fn), InferTy::Resolved(good_fn)];
    let two_call = ReceiverCall {
        expr_id: call_expr,
        method_name: "Mapper",
        args: &[],
        arg_tys: &two_tys,
        type_args: &type_args,
        pass: Pass::Final,
    };
    assert!(!sam_constructor_applicable(&ctx, &two_call, mapper_id));

    // Compatible single function argument with matching explicit type args -> true.
    let good_tys = [InferTy::Resolved(good_fn)];
    let good_call = ReceiverCall {
        expr_id: call_expr,
        method_name: "Mapper",
        args: &[],
        arg_tys: &good_tys,
        type_args: &type_args,
        pass: Pass::Final,
    };
    assert!(sam_constructor_applicable(&ctx, &good_call, mapper_id));

    // Non-SAM class -> false.
    assert!(!sam_constructor_applicable(&ctx, &good_call, not_sam_id));

    // Incompatible function argument `(Int) -> String` for `Mapper<String, Int>` -> false.
    let bad_tys = [InferTy::Resolved(bad_fn)];
    let bad_call = ReceiverCall {
        expr_id: call_expr,
        method_name: "Mapper",
        args: &[],
        arg_tys: &bad_tys,
        type_args: &type_args,
        pass: Pass::Final,
    };
    assert!(!sam_constructor_applicable(&ctx, &bad_call, mapper_id));
}
