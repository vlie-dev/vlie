// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Setter pairing, writability, wildcard fallback, and getter read tests for `java_property_lookup`.

use vlie_declaration_index::declared_nested_type_id;
use vlie_diagnostics::DiagnosticKind;
use vlie_inference_candidate_preparation::java_property_lookup::{
    JavaPropertyOps as _, find, read,
};
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;
use vlie_type_model::{InferTy, Nullability, TypeArg};

use crate::common::{applied_ty, member_index_named, resolve_class};

use super::{applied_with_outer, base_of, caller_ctx, setup_db};

#[test]
fn setter_pairs_exact_get_is_and_fluent_setters() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class MutableBean {\n\
             public String getName() { return null; }\n\
             public void setName(String name) {}\n\
             public boolean isOpen() { return false; }\n\
             public void setOpen(boolean open) {}\n\
             public String getURL() { return null; }\n\
             public MutableBean setURL(String url) { return this; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun edit(b: MutableBean) { b }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let bean = resolve_class(db.db(), "p", "MutableBean");
    let recv = applied_ty(db.db(), bean, &[], Nullability::NotNull);

    let name = find(&ctx, expr, recv, "name", Getters::Any).expect("name");
    assert_eq!(
        name.setter(&ctx, expr),
        Some((bean, member_index_named(db.db(), bean, "setName")))
    );
    assert_eq!(name.is_writable(&ctx, expr), Some(true));

    let open = find(&ctx, expr, recv, "isOpen", Getters::Any).expect("isOpen");
    assert_eq!(
        open.setter(&ctx, expr),
        Some((bean, member_index_named(db.db(), bean, "setOpen")))
    );
    assert_eq!(open.is_writable(&ctx, expr), Some(true));

    let url = find(&ctx, expr, recv, "url", Getters::Any).expect("url");
    assert_eq!(
        url.setter(&ctx, expr),
        Some((bean, member_index_named(db.db(), bean, "setURL")))
    );
    assert_eq!(url.is_writable(&ctx, expr), Some(true));
}

#[test]
fn setter_rejects_static_varargs_generic_wrong_arity_and_type_mismatch() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class BadSetters {\n\
             public String getA() { return null; }\n\
             public static void setA(String v) {}\n\
             public String getB() { return null; }\n\
             public void setB(String... v) {}\n\
             public String getC() { return null; }\n\
             public <T> void setC(T v) {}\n\
             public String getD() { return null; }\n\
             public void setD(String a, String b) {}\n\
             public String getE() { return null; }\n\
             public void setE(int v) {}\n\
             public String getF() { return null; }\n\
             public void setF() {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(b: BadSetters) { b }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let cls = resolve_class(db.db(), "p", "BadSetters");
    let recv = applied_ty(db.db(), cls, &[], Nullability::NotNull);

    for prop_name in ["a", "b", "c", "d", "e", "f"] {
        let prop = find(&ctx, expr, recv, prop_name, Getters::Any)
            .unwrap_or_else(|| panic!("expected property `{prop_name}`"));
        assert_eq!(
            prop.setter(&ctx, expr),
            None,
            "expected no setter for `{prop_name}`"
        );
        assert_eq!(prop.is_writable(&ctx, expr), Some(false));
    }
}

#[test]
fn setter_matches_mapped_types_and_nullability_rules() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         import java.util.List;\n\
         public class JavaLists {\n\
             public List<String> getItems() { return null; }\n\
             public String getTitle() { return null; }\n\
             public String getStrict() { return null; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class KtLists : JavaLists() {\n\
             fun setItems(v: List<String>) {}\n\
             fun setTitle(v: String?) {}\n\
             override fun getStrict(): String = \"x\"\n\
             fun setStrict(v: String?) {}\n\
         }\n\
         fun inspect(k: KtLists) { k }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 1, 0);
    let kt_lists = resolve_class(db.db(), "p", "KtLists");
    let recv = applied_ty(db.db(), kt_lists, &[], Nullability::NotNull);

    let items = find(&ctx, expr, recv, "items", Getters::Any).expect("items");
    assert_eq!(
        items.setter(&ctx, expr),
        Some((kt_lists, member_index_named(db.db(), kt_lists, "setItems")))
    );

    let title = find(&ctx, expr, recv, "title", Getters::Any).expect("title");
    assert_eq!(
        title.setter(&ctx, expr),
        Some((kt_lists, member_index_named(db.db(), kt_lists, "setTitle")))
    );

    // Kotlin `getStrict(): String` (NotNull) vs `setStrict(v: String?)` (Nullable):
    // `String <: String?` and `JavaLists` has no `setStrict`, so `paired_above` is false.
    let strict = find(&ctx, expr, recv, "strict", Getters::Any).expect("strict");
    assert_eq!(strict.setter(&ctx, expr), None);
}

#[test]
fn setter_pairs_narrowed_covariant_getter_when_supertype_pairs_accessors() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class BasePart {\n\
             public Object getPart() { return null; }\n\
             public void setPart(Object part) {}\n\
         }\n\
         public class NarrowPart extends BasePart {\n\
             @Override public String getPart() { return \"narrow\"; }\n\
         }\n\
         public class StandaloneNarrow {\n\
             public String getPart() { return \"only\"; }\n\
             public void setPart(Object part) {}\n\
         }\n\
         public class SetterOnlyBase {\n\
             public void setPart(Object part) {}\n\
         }\n\
         public class UnpairedSub extends SetterOnlyBase {\n\
             public String getPart() { return \"unpaired\"; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(n: NarrowPart) { n }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let base = resolve_class(db.db(), "p", "BasePart");
    let narrow = resolve_class(db.db(), "p", "NarrowPart");
    let standalone = resolve_class(db.db(), "p", "StandaloneNarrow");
    let unpaired = resolve_class(db.db(), "p", "UnpairedSub");

    let narrow_recv = applied_ty(db.db(), narrow, &[], Nullability::NotNull);
    let narrow_prop = find(&ctx, expr, narrow_recv, "part", Getters::Any).expect("narrow part");
    assert_eq!(
        narrow_prop.getter_member(),
        (narrow, member_index_named(db.db(), narrow, "getPart"))
    );
    assert_eq!(
        narrow_prop.setter(&ctx, expr),
        Some((base, member_index_named(db.db(), base, "setPart")))
    );
    assert_eq!(narrow_prop.is_writable(&ctx, expr), Some(true));

    let standalone_recv = applied_ty(db.db(), standalone, &[], Nullability::NotNull);
    let standalone_prop =
        find(&ctx, expr, standalone_recv, "part", Getters::Any).expect("standalone part");
    assert_eq!(standalone_prop.setter(&ctx, expr), None);
    assert_eq!(standalone_prop.is_writable(&ctx, expr), Some(false));

    let unpaired_recv = applied_ty(db.db(), unpaired, &[], Nullability::NotNull);
    let unpaired_prop =
        find(&ctx, expr, unpaired_recv, "part", Getters::Any).expect("unpaired part");
    assert_eq!(unpaired_prop.setter(&ctx, expr), None);
}

#[test]
fn setter_pairs_narrowed_getter_through_multi_level_and_generic_supertypes() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class GrandNum {\n\
             public Number getAmount() { return null; }\n\
             public void setAmount(Number n) {}\n\
         }\n\
         public class MidNum extends GrandNum {}\n\
         public class LeafInt extends MidNum {\n\
             @Override public Integer getAmount() { return null; }\n\
         }\n\
         public class GenericHolder<T> {\n\
             public T getItem() { return null; }\n\
             public void setItem(T v) {}\n\
         }\n\
         public class NumberHolder extends GenericHolder<Number> {\n\
             @Override public Integer getItem() { return null; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(a: LeafInt, b: NumberHolder) { a }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let grand = resolve_class(db.db(), "p", "GrandNum");
    let leaf = resolve_class(db.db(), "p", "LeafInt");
    let leaf_recv = applied_ty(db.db(), leaf, &[], Nullability::NotNull);

    let amount = find(&ctx, expr, leaf_recv, "amount", Getters::Any).expect("amount");
    assert_eq!(
        amount.getter_member(),
        (leaf, member_index_named(db.db(), leaf, "getAmount"))
    );
    assert_eq!(
        amount.setter(&ctx, expr),
        Some((grand, member_index_named(db.db(), grand, "setAmount")))
    );

    let holder = resolve_class(db.db(), "p", "GenericHolder");
    let num_holder = resolve_class(db.db(), "p", "NumberHolder");
    let nh_recv = applied_ty(db.db(), num_holder, &[], Nullability::NotNull);
    let item = find(&ctx, expr, nh_recv, "item", Getters::Any).expect("item");
    assert_eq!(
        item.getter_member(),
        (
            num_holder,
            member_index_named(db.db(), num_holder, "getItem")
        )
    );
    assert_eq!(
        item.setter(&ctx, expr),
        Some((holder, member_index_named(db.db(), holder, "setItem")))
    );
}

#[test]
fn setter_uses_identity_class_fallback_for_wildcard_and_projected_receivers() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Box<T> {\n\
             public T getValue() { return null; }\n\
             public void setValue(T v) {}\n\
         }\n\
         public class MismatchedBox<T> {\n\
             public T getValue() { return null; }\n\
             public void setValue(Integer v) {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(b: Box<*>) { b }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let box_tid = resolve_class(db.db(), "p", "Box");
    let mismatch_tid = resolve_class(db.db(), "p", "MismatchedBox");
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let expected_setter = Some((box_tid, member_index_named(db.db(), box_tid, "setValue")));

    for arg in [
        TypeArg::Star,
        TypeArg::Covariant(kt_str),
        TypeArg::Contravariant(kt_str),
    ] {
        let recv = applied_ty(db.db(), box_tid, &[arg], Nullability::NotNull);
        let prop = find(&ctx, expr, recv, "value", Getters::Any).expect("projected value");
        assert_eq!(prop.setter(&ctx, expr), expected_setter);
        assert_eq!(prop.is_writable(&ctx, expr), Some(true));
    }

    // Invariant `MismatchedBox<String>` has no wildcard args and fails exact check directly.
    let inv_recv = applied_ty(
        db.db(),
        mismatch_tid,
        &[TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );
    let inv_prop = find(&ctx, expr, inv_recv, "value", Getters::Any).expect("invariant value");
    assert_eq!(inv_prop.setter(&ctx, expr), None);
    assert_eq!(inv_prop.is_writable(&ctx, expr), Some(false));
}

#[test]
fn is_writable_returns_none_when_no_setter_and_supertype_unresolved() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class MysteryReadOnly extends MissingBase {\n\
             public String getLabel() { return null; }\n\
         }\n\
         public class MysteryWritable extends MissingBase {\n\
             public String getLabel() { return null; }\n\
             public void setLabel(String v) {}\n\
         }\n\
         public class KnownReadOnly {\n\
             public String getLabel() { return null; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(a: MysteryReadOnly, b: MysteryWritable, c: KnownReadOnly) { a }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);

    let mystery_ro = resolve_class(db.db(), "p", "MysteryReadOnly");
    let ro_prop = find(
        &ctx,
        expr,
        applied_ty(db.db(), mystery_ro, &[], Nullability::NotNull),
        "label",
        Getters::Any,
    )
    .expect("mystery read-only");
    assert_eq!(ro_prop.setter(&ctx, expr), None);
    assert_eq!(ro_prop.is_writable(&ctx, expr), None);

    let mystery_rw = resolve_class(db.db(), "p", "MysteryWritable");
    let rw_prop = find(
        &ctx,
        expr,
        applied_ty(db.db(), mystery_rw, &[], Nullability::NotNull),
        "label",
        Getters::Any,
    )
    .expect("mystery writable");
    assert!(rw_prop.setter(&ctx, expr).is_some());
    assert_eq!(rw_prop.is_writable(&ctx, expr), Some(true));

    let known_ro = resolve_class(db.db(), "p", "KnownReadOnly");
    let known_prop = find(
        &ctx,
        expr,
        applied_ty(db.db(), known_ro, &[], Nullability::NotNull),
        "label",
        Getters::Any,
    )
    .expect("known read-only");
    assert_eq!(known_prop.is_writable(&ctx, expr), Some(false));
}

#[test]
fn use_getter_and_read_record_resolution_receiver_property_and_diagnostics() {
    let mut db = setup_db();
    db.add_java(
        "package other;\n\
         public class Records {\n\
             public String getPublicName() { return \"ok\"; }\n\
             private String getPrivateName() { return \"secret\"; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         import other.Records\n\
         fun consume(r: Records) {\n\
             val a = r.publicName\n\
             val b = r.privateName\n\
         }\n",
    );
    db.seal_workspace();

    let mut ctx = crate::common::context_for(db.db(), kt_sf, 0, 0);
    let accesses = crate::common::find_all_exprs_sorted(&ctx, |e| {
        matches!(e, vlie_hir_queries::Expr::FieldAccess { .. })
    });
    assert_eq!(accesses.len(), 2);

    let records = resolve_class(db.db(), "other", "Records");
    let recv = applied_ty(db.db(), records, &[], Nullability::NotNull);

    let pub_prop = find(&ctx, accesses[0], recv, "publicName", Getters::Any).expect("publicName");
    let pub_member = pub_prop.getter_member();
    let expected_pub_ty = pub_prop.ty(&ctx);
    let read_res = read(&mut ctx, accesses[0], pub_prop);
    assert_eq!(read_res, InferTy::Resolved(expected_pub_ty));
    assert_eq!(
        ctx.in_progress.call_resolutions.get(accesses[0]),
        Some(&Some(pub_member))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&accesses[0]),
        Some(&recv)
    );
    assert!(ctx.java_properties.contains_key(&accesses[0]));
    assert!(!ctx.java_property_calls.contains(&accesses[0]));
    assert!(ctx.in_progress.diagnostics.is_empty());

    let priv_prop =
        find(&ctx, accesses[1], recv, "privateName", Getters::Any).expect("privateName");
    assert!(priv_prop.is_hidden(&ctx));
    let priv_member = priv_prop.getter_member();
    let priv_ty = read(&mut ctx, accesses[1], priv_prop);
    assert!(matches!(priv_ty, InferTy::Resolved(_)));
    assert_eq!(
        ctx.in_progress.call_resolutions.get(accesses[1]),
        Some(&Some(priv_member))
    );
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&accesses[1]),
        Some(&recv)
    );
    assert!(ctx.java_properties.contains_key(&accesses[1]));
    assert!(
        ctx.in_progress
            .diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KInvisibleReference),
        "expected KInvisibleReference diagnostic for private getter"
    );
}

#[test]
fn use_getter_projects_enclosing_outer_type_on_inner_class_property() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Envelope<T> {\n\
             public class Entry {\n\
                 public T getContent() { return null; }\n\
             }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(e: Envelope<String>) { e }\n",
    );
    db.seal_workspace();

    let (mut ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let outer = resolve_class(db.db(), "p", "Envelope");
    let inner = declared_nested_type_id(db.db(), outer, "Entry").expect("Entry");
    let kt_str = resolve_class(db.db(), "kotlin", "String");
    let java_str = resolve_class(db.db(), "java.lang", "String");
    let outer_ty = applied_ty(
        db.db(),
        outer,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            kt_str,
            &[],
            Nullability::NotNull,
        ))],
        Nullability::NotNull,
    );
    let inner_recv = applied_with_outer(db.db(), inner, &[], Some(outer_ty), Nullability::NotNull);

    let prop = find(&ctx, expr, inner_recv, "content", Getters::Any).expect("content");
    let used_ty = prop.use_getter(&mut ctx, expr);
    assert_eq!(
        ctx.in_progress.dispatch_receiver_types.get(&expr),
        Some(&inner_recv)
    );
    assert!(
        matches!(base_of(db.db(), used_ty), Some(b) if b == kt_str || b == java_str)
            || matches!(
                used_ty.kind(db.db()),
                vlie_type_model::TypeKind::TypeParam { .. }
            )
    );
}
