// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Getter lookup, accessor shape filtering, visibility, and mapped projection tests for `java_property_lookup`.

use vlie_declaration_index::declared_nested_type_id;
use vlie_inference_candidate_preparation::java_property_lookup::{
    JavaPropertyOps as _, accessors, find,
};
use vlie_inference_member_attribution::java_accessor_candidates::JavaPropertyAccessorOps as _;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{applied_ty, fn_ty, member_index_named, prim_ty, resolve_class};

use super::{applied_with_outer, base_of, caller_ctx, setup_db};

#[test]
fn accessors_returns_empty_for_non_class_receivers() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         fun probe(x: Any) { x }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let unit_ty = Type::new(db.db(), TypeKind::Unit, Nullability::NotNull);
    let err_ty = Type::new_error(db.db());
    let fn_t = fn_ty(db.db(), None, &[int_ty], unit_ty, false);

    assert!(accessors(&ctx, expr, int_ty, "getName", 0).is_empty());
    assert!(accessors(&ctx, expr, unit_ty, "getName", 0).is_empty());
    assert!(accessors(&ctx, expr, err_ty, "getName", 0).is_empty());
    assert!(accessors(&ctx, expr, fn_t, "invoke", 1).is_empty());
}

#[test]
fn accessors_filters_by_arity_static_varargs_and_own_type_params() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Shapes {\n\
             public String getA() { return null; }\n\
             public String getA(int idx) { return null; }\n\
             public static String getStatic() { return null; }\n\
             public String getVararg(String... xs) { return null; }\n\
             public <T> T getGeneric() { return null; }\n\
             public void setValid(String s) {}\n\
             public void setTwo(String a, int b) {}\n\
             public void setVararg(String... xs) {}\n\
             public <T> void setGeneric(T t) {}\n\
             public static void setStatic(String s) {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun useShapes(s: Shapes) { s }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let shapes = resolve_class(db.db(), "p", "Shapes");
    let recv = applied_ty(db.db(), shapes, &[], Nullability::NotNull);

    let zero_a = accessors(&ctx, expr, recv, "getA", 0);
    assert_eq!(zero_a.len(), 1);
    assert_eq!(zero_a[0].member.0, shapes);
    assert_eq!(zero_a[0].candidate.params.len(), 0);

    let one_a = accessors(&ctx, expr, recv, "getA", 1);
    assert_eq!(one_a.len(), 1);
    assert_eq!(one_a[0].candidate.params.len(), 1);

    assert!(accessors(&ctx, expr, recv, "getStatic", 0).is_empty());
    assert!(accessors(&ctx, expr, recv, "getVararg", 1).is_empty());
    assert!(accessors(&ctx, expr, recv, "getGeneric", 0).is_empty());

    let valid_setter = accessors(&ctx, expr, recv, "setValid", 1);
    assert_eq!(valid_setter.len(), 1);
    assert_eq!(
        valid_setter[0].member,
        (shapes, member_index_named(db.db(), shapes, "setValid"))
    );

    assert!(accessors(&ctx, expr, recv, "setTwo", 1).is_empty());
    assert!(accessors(&ctx, expr, recv, "setVararg", 1).is_empty());
    assert!(accessors(&ctx, expr, recv, "setGeneric", 1).is_empty());
    assert!(accessors(&ctx, expr, recv, "setStatic", 1).is_empty());
}

#[test]
fn accessors_inherits_and_overrides_from_superclass_and_interface() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public interface Tagged {\n\
             String getTag();\n\
         }\n\
         public class Base implements Tagged {\n\
             public String getTag() { return \"base\"; }\n\
             public Object getLabel() { return null; }\n\
             public int getCode() { return 1; }\n\
         }\n\
         public class Sub extends Base {\n\
             @Override public String getLabel() { return \"sub\"; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(s: Sub) { s }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let base = resolve_class(db.db(), "p", "Base");
    let sub = resolve_class(db.db(), "p", "Sub");
    let recv = applied_ty(db.db(), sub, &[], Nullability::NotNull);

    let labels = accessors(&ctx, expr, recv, "getLabel", 0);
    assert_eq!(labels.len(), 1);
    assert_eq!(
        labels[0].member,
        (sub, member_index_named(db.db(), sub, "getLabel"))
    );

    let codes = accessors(&ctx, expr, recv, "getCode", 0);
    assert_eq!(codes.len(), 1);
    assert_eq!(
        codes[0].member,
        (base, member_index_named(db.db(), base, "getCode"))
    );

    let tags = accessors(&ctx, expr, recv, "getTag", 0);
    assert_eq!(tags.len(), 1);
    assert_eq!(
        tags[0].member,
        (base, member_index_named(db.db(), base, "getTag"))
    );
}

#[test]
fn accessors_projects_generic_receiver_and_enclosing_outer_type() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Box<E> {\n\
             public E getItem() { return null; }\n\
         }\n\
         public class Outer<T> {\n\
             public class Inner {\n\
                 public T getPayload() { return null; }\n\
             }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun readBox(b: Box<String>) { b }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let kt_string = resolve_class(db.db(), "kotlin", "String");
    let java_string = resolve_class(db.db(), "java.lang", "String");
    let string_ty = applied_ty(db.db(), kt_string, &[], Nullability::NotNull);

    let box_tid = resolve_class(db.db(), "p", "Box");
    let box_recv = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );
    let box_accs = accessors(&ctx, expr, box_recv, "getItem", 0);
    assert_eq!(box_accs.len(), 1);
    assert!(matches!(
        base_of(db.db(), box_accs[0].result(&ctx)),
        Some(b) if b == kt_string || b == java_string
    ));

    let outer_tid = resolve_class(db.db(), "p", "Outer");
    let inner_tid = declared_nested_type_id(db.db(), outer_tid, "Inner").expect("Inner class");
    let outer_ty = applied_ty(
        db.db(),
        outer_tid,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );
    let inner_recv = applied_with_outer(
        db.db(),
        inner_tid,
        &[],
        Some(outer_ty),
        Nullability::NotNull,
    );
    let inner_accs = accessors(&ctx, expr, inner_recv, "getPayload", 0);
    assert_eq!(inner_accs.len(), 1);
    assert_eq!(inner_accs[0].member.0, inner_tid);
    let prop = find(&ctx, expr, inner_recv, "payload", Getters::Any).expect("payload property");
    assert_eq!(prop.name().as_str(), "payload");
    assert_eq!(prop.receiver(), inner_recv);
}

#[test]
fn find_matches_standard_get_and_is_boolean_getters() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Bean {\n\
             public String getName() { return \"x\"; }\n\
             public boolean isOpen() { return true; }\n\
             public Boolean isReady() { return null; }\n\
             public int getCount() { return 0; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(b: Bean) { b }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let bean = resolve_class(db.db(), "p", "Bean");
    let recv = applied_ty(db.db(), bean, &[], Nullability::NotNull);

    let name_prop = find(&ctx, expr, recv, "name", Getters::Any).expect("name");
    assert_eq!(name_prop.name().as_str(), "name");
    assert_eq!(name_prop.receiver(), recv);
    assert_eq!(
        name_prop.getter_member(),
        (bean, member_index_named(db.db(), bean, "getName"))
    );
    assert!(!name_prop.is_hidden(&ctx));

    let open_prop = find(&ctx, expr, recv, "isOpen", Getters::Any).expect("isOpen");
    assert_eq!(open_prop.name().as_str(), "isOpen");
    assert_eq!(
        open_prop.getter_member(),
        (bean, member_index_named(db.db(), bean, "isOpen"))
    );
    let kt_bool = resolve_class(db.db(), "kotlin", "Boolean");
    assert_eq!(base_of(db.db(), open_prop.ty(&ctx)), Some(kt_bool));

    let ready_prop = find(&ctx, expr, recv, "isReady", Getters::Any).expect("isReady");
    assert_eq!(
        ready_prop.getter_member(),
        (bean, member_index_named(db.db(), bean, "isReady"))
    );

    let count_prop = find(&ctx, expr, recv, "count", Getters::Any).expect("count");
    let kt_int = resolve_class(db.db(), "kotlin", "Int");
    assert_eq!(base_of(db.db(), count_prop.ty(&ctx)), Some(kt_int));

    assert!(find(&ctx, expr, recv, "open", Getters::Any).is_none());
}

#[test]
fn find_applies_acronym_decapitalization_and_rejects_non_getters() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Acronyms {\n\
             public String getURL() { return null; }\n\
             public String getHTMLText() { return null; }\n\
             public String getURLs() { return null; }\n\
             public String getA() { return null; }\n\
             public String get_x() { return null; }\n\
             public String getaway() { return null; }\n\
             public String get() { return null; }\n\
             public boolean is() { return false; }\n\
             public boolean island() { return false; }\n\
             public void getNothing() {}\n\
             public void isVoidFlag() {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(a: Acronyms) { a }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let cls = resolve_class(db.db(), "p", "Acronyms");
    let recv = applied_ty(db.db(), cls, &[], Nullability::NotNull);

    assert_eq!(
        find(&ctx, expr, recv, "url", Getters::Any)
            .expect("url")
            .getter_member(),
        (cls, member_index_named(db.db(), cls, "getURL"))
    );
    assert_eq!(
        find(&ctx, expr, recv, "htmlText", Getters::Any)
            .expect("htmlText")
            .getter_member(),
        (cls, member_index_named(db.db(), cls, "getHTMLText"))
    );
    assert_eq!(
        find(&ctx, expr, recv, "urLs", Getters::Any)
            .expect("urLs")
            .getter_member(),
        (cls, member_index_named(db.db(), cls, "getURLs"))
    );
    assert_eq!(
        find(&ctx, expr, recv, "a", Getters::Any)
            .expect("a")
            .getter_member(),
        (cls, member_index_named(db.db(), cls, "getA"))
    );
    assert_eq!(
        find(&ctx, expr, recv, "_x", Getters::Any)
            .expect("_x")
            .getter_member(),
        (cls, member_index_named(db.db(), cls, "get_x"))
    );

    assert!(find(&ctx, expr, recv, "away", Getters::Any).is_none());
    assert!(find(&ctx, expr, recv, "getaway", Getters::Any).is_none());
    assert!(find(&ctx, expr, recv, "", Getters::Any).is_none());
    assert!(find(&ctx, expr, recv, "is", Getters::Any).is_none());
    assert!(find(&ctx, expr, recv, "island", Getters::Any).is_none());
    assert!(find(&ctx, expr, recv, "nothing", Getters::Any).is_none());
    assert!(find(&ctx, expr, recv, "isVoidFlag", Getters::Any).is_none());
}

#[test]
fn find_excludes_kotlin_declared_getter_and_keeps_kotlin_override_of_java_getter() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class JavaBase {\n\
             public String getTitle() { return \"base\"; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class KtOnly {\n\
             fun getTitle(): String = \"kt\"\n\
         }\n\
         class KtSub : JavaBase() {\n\
             override fun getTitle(): String = \"sub\"\n\
         }\n\
         fun inspect(a: KtOnly, b: KtSub) { a }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 2, 0);
    let kt_only = resolve_class(db.db(), "p", "KtOnly");
    let kt_sub = resolve_class(db.db(), "p", "KtSub");

    let only_recv = applied_ty(db.db(), kt_only, &[], Nullability::NotNull);
    assert!(find(&ctx, expr, only_recv, "title", Getters::Any).is_none());

    let sub_recv = applied_ty(db.db(), kt_sub, &[], Nullability::NotNull);
    let prop = find(&ctx, expr, sub_recv, "title", Getters::Any).expect("overridden getter");
    assert_eq!(
        prop.getter_member(),
        (kt_sub, member_index_named(db.db(), kt_sub, "getTitle"))
    );
}

#[test]
fn find_exposes_kotlin_superclass_getter_through_java_subclass_only_when_accessible() {
    let mut db = setup_db();
    db.add_kotlin(
        "package p\n\
         open class KtBase {\n\
             open fun getLabel(): String = \"ok\"\n\
             private fun getSecret(): String = \"no\"\n\
             val directProp: String = \"p\"\n\
         }\n",
    );
    db.add_java(
        "package p;\n\
         public class JavaSub extends KtBase {}\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(s: JavaSub) { s }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let kt_base = resolve_class(db.db(), "p", "KtBase");
    let java_sub = resolve_class(db.db(), "p", "JavaSub");
    let recv = applied_ty(db.db(), java_sub, &[], Nullability::NotNull);

    let label = find(&ctx, expr, recv, "label", Getters::Any).expect("exposed Kt getter");
    assert_eq!(
        label.getter_member(),
        (kt_base, member_index_named(db.db(), kt_base, "getLabel"))
    );
    assert!(find(&ctx, expr, recv, "secret", Getters::Any).is_none());
    assert!(find(&ctx, expr, recv, "directProp", Getters::Any).is_none());
}

#[test]
fn find_projects_mapped_kotlin_throwable_to_java_throwable() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public class String {}\n\
         public class StackTraceElement {}\n\
         public class Throwable {\n\
             public String getLocalizedMessage() { return null; }\n\
             public StackTraceElement[] getStackTrace() { return null; }\n\
             public void setStackTrace(StackTraceElement[] trace) {}\n\
             public Throwable[] getSuppressed() { return null; }\n\
         }\n",
    );
    db.add_kotlin(
        "package kotlin\n\
         open class Any\n\
         class Unit\n\
         class String : Any()\n\
         class Array<T> : Any()\n\
         open class Throwable : Any()\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         fun inspect(t: Throwable) { t }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let kt_throwable = resolve_class(db.db(), "kotlin", "Throwable");
    let java_throwable = resolve_class(db.db(), "java.lang", "Throwable");
    let recv = applied_ty(db.db(), kt_throwable, &[], Nullability::NotNull);

    let localized = find(&ctx, expr, recv, "localizedMessage", Getters::Any)
        .expect("localizedMessage via mapped projection");
    assert_eq!(base_of(db.db(), localized.receiver()), Some(java_throwable));
    assert_eq!(
        localized.getter_member(),
        (
            java_throwable,
            member_index_named(db.db(), java_throwable, "getLocalizedMessage"),
        )
    );
    assert_eq!(localized.is_writable(&ctx, expr), Some(false));

    let stack_trace =
        find(&ctx, expr, recv, "stackTrace", Getters::Any).expect("stackTrace via mapped");
    assert_eq!(
        base_of(db.db(), stack_trace.receiver()),
        Some(java_throwable)
    );
    assert_eq!(
        stack_trace.setter(&ctx, expr),
        Some((
            java_throwable,
            member_index_named(db.db(), java_throwable, "setStackTrace"),
        ))
    );
    assert_eq!(stack_trace.is_writable(&ctx, expr), Some(true));
}

#[test]
fn find_excludes_mapped_collection_is_empty_function_and_keeps_unmapped_getters() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public class Object {}\n\
         public class String {}\n\
         public class Boolean {}\n",
    );
    db.add_java(
        "package java.util;\n\
         public interface Collection<E> {\n\
             int size();\n\
             boolean isEmpty();\n\
         }\n\
         public class ArrayList<E> implements Collection<E> {\n\
             public int size() { return 0; }\n\
             public boolean isEmpty() { return true; }\n\
         }\n",
    );
    db.add_java(
        "package p;\n\
         public class CustomList<E> extends java.util.ArrayList<E> {\n\
             public boolean isActive() { return true; }\n\
         }\n",
    );
    db.add_kotlin(
        "package kotlin\n\
         open class Any\n\
         class Unit\n\
         class Boolean : Any()\n\
         class Int : Any()\n\
         class String : Any()\n",
    );
    db.add_kotlin(
        "package kotlin.collections\n\
         interface Collection<out E> {\n\
             val size: Int\n\
             fun isEmpty(): Boolean\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(xs: CustomList<String>) { xs }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let custom_list = resolve_class(db.db(), "p", "CustomList");
    let kt_str = resolve_class(db.db(), "kotlin", "String");
    let recv = applied_ty(
        db.db(),
        custom_list,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            kt_str,
            &[],
            Nullability::NotNull,
        ))],
        Nullability::NotNull,
    );

    assert!(find(&ctx, expr, recv, "isEmpty", Getters::Any).is_none());
    let active = find(&ctx, expr, recv, "isActive", Getters::Any).expect("isActive");
    assert_eq!(
        active.getter_member(),
        (
            custom_list,
            member_index_named(db.db(), custom_list, "isActive")
        )
    );
}

#[test]
fn find_handles_direct_read_accessors_for_java_records_and_annotations() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public record Point(int x, String label) {\n\
             public void setX(int value) {}\n\
             public int computed() { return x; }\n\
         }\n\
         public @interface Tag {\n\
             String value();\n\
             int priority() default 1;\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun inspect(pt: Point, tag: Tag) { pt }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let point = resolve_class(db.db(), "p", "Point");
    let point_recv = applied_ty(db.db(), point, &[], Nullability::NotNull);

    let x_prop = find(&ctx, expr, point_recv, "x", Getters::Any).expect("record component x");
    assert!(x_prop.direct);
    assert_eq!(x_prop.name().as_str(), "x");
    assert_eq!(x_prop.setter(&ctx, expr), None);
    assert_eq!(x_prop.is_writable(&ctx, expr), Some(false));

    let label_prop = find(&ctx, expr, point_recv, "label", Getters::Any).expect("label");
    assert!(label_prop.direct);
    assert!(find(&ctx, expr, point_recv, "computed", Getters::Any).is_none());

    let tag = resolve_class(db.db(), "p", "Tag");
    let tag_recv = applied_ty(db.db(), tag, &[], Nullability::NotNull);
    let val_prop = find(&ctx, expr, tag_recv, "value", Getters::Any).expect("annotation value");
    assert!(val_prop.direct);
    assert_eq!(val_prop.setter(&ctx, expr), None);
    let prio_prop =
        find(&ctx, expr, tag_recv, "priority", Getters::Any).expect("annotation priority");
    assert!(prio_prop.direct);
}

#[test]
fn find_respects_getters_mode_for_visibility_across_and_within_packages() {
    let mut db = setup_db();
    db.add_java(
        "package other;\n\
         public class SecretBean {\n\
             public String getPub() { return null; }\n\
             private String getPriv() { return null; }\n\
             String getPkg() { return null; }\n\
             protected String getProt() { return null; }\n\
         }\n",
    );
    let (foreign_sf, _) = db.add_kotlin(
        "package app\n\
         import other.SecretBean\n\
         fun outsider(b: SecretBean) { b }\n\
         class KtChild : SecretBean() {\n\
             fun insideSub(b: SecretBean) { b }\n\
         }\n",
    );
    let (same_pkg_sf, _) = db.add_kotlin(
        "package other\n\
         fun peer(b: SecretBean) { b }\n",
    );
    db.seal_workspace();

    let bean = resolve_class(db.db(), "other", "SecretBean");
    let recv = applied_ty(db.db(), bean, &[], Nullability::NotNull);

    let (outsider_ctx, outsider_expr) = caller_ctx(db.db(), foreign_sf, 0, 0);
    let pub_prop = find(
        &outsider_ctx,
        outsider_expr,
        recv,
        "pub",
        Getters::Accessible,
    )
    .expect("pub");
    assert!(!pub_prop.is_hidden(&outsider_ctx));

    for hidden_name in ["priv", "pkg", "prot"] {
        assert!(
            find(
                &outsider_ctx,
                outsider_expr,
                recv,
                hidden_name,
                Getters::Accessible
            )
            .is_none(),
            "expected `{hidden_name}` to be filtered under Getters::Accessible"
        );
        let found = find(
            &outsider_ctx,
            outsider_expr,
            recv,
            hidden_name,
            Getters::Any,
        )
        .unwrap_or_else(|| panic!("expected `{hidden_name}` under Getters::Any"));
        assert!(found.is_hidden(&outsider_ctx));
    }

    let (peer_ctx, peer_expr) = caller_ctx(db.db(), same_pkg_sf, 0, 0);
    assert!(
        !find(&peer_ctx, peer_expr, recv, "pkg", Getters::Accessible)
            .expect("same-package pkg")
            .is_hidden(&peer_ctx)
    );
    assert!(
        !find(&peer_ctx, peer_expr, recv, "prot", Getters::Accessible)
            .expect("same-package prot")
            .is_hidden(&peer_ctx)
    );
    assert!(find(&peer_ctx, peer_expr, recv, "priv", Getters::Accessible).is_none());
    assert!(
        find(&peer_ctx, peer_expr, recv, "priv", Getters::Any)
            .expect("same-package priv under Any")
            .is_hidden(&peer_ctx)
    );

    let kt_child = resolve_class(db.db(), "app", "KtChild");
    let inside_sub_idx = member_index_named(db.db(), kt_child, "insideSub");
    let (sub_ctx, sub_expr) = caller_ctx(db.db(), foreign_sf, 1, inside_sub_idx);
    assert!(
        !find(&sub_ctx, sub_expr, recv, "prot", Getters::Accessible)
            .expect("subclass prot")
            .is_hidden(&sub_ctx)
    );
}

#[test]
fn find_prefers_accessible_getter_over_hidden_and_searches_composite_receivers() {
    let mut db = setup_db();
    db.add_java(
        "package other;\n\
         public class DualCase {\n\
             private String getURL() { return null; }\n\
             public String getUrl() { return null; }\n\
         }\n\
         public class HiddenOnly {\n\
             private String getName() { return null; }\n\
         }\n\
         public class VisibleOnly {\n\
             public String getName() { return null; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         import other.DualCase\n\
         import other.HiddenOnly\n\
         import other.VisibleOnly\n\
         fun <T : VisibleOnly> probe(x: T) { x }\n",
    );
    db.seal_workspace();

    let (ctx, expr) = caller_ctx(db.db(), kt_sf, 0, 0);
    let dual = resolve_class(db.db(), "other", "DualCase");
    let hidden = resolve_class(db.db(), "other", "HiddenOnly");
    let visible = resolve_class(db.db(), "other", "VisibleOnly");

    let dual_recv = applied_ty(db.db(), dual, &[], Nullability::NotNull);
    let url_prop = find(&ctx, expr, dual_recv, "url", Getters::Any).expect("accessible getUrl");
    assert_eq!(
        url_prop.getter_member(),
        (dual, member_index_named(db.db(), dual, "getUrl"))
    );
    assert!(!url_prop.is_hidden(&ctx));

    let hidden_recv = applied_ty(db.db(), hidden, &[], Nullability::NotNull);
    let visible_recv = applied_ty(db.db(), visible, &[], Nullability::NotNull);
    let intersection = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([hidden_recv, visible_recv])),
        Nullability::NotNull,
    );
    let from_inter =
        find(&ctx, expr, intersection, "name", Getters::Accessible).expect("visible bound");
    assert_eq!(from_inter.getter_member().0, visible);
    assert!(!from_inter.is_hidden(&ctx));

    let flexible = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: visible_recv,
            upper: applied_ty(db.db(), visible, &[], Nullability::Nullable),
        },
        Nullability::NotNull,
    );
    let from_flex = find(&ctx, expr, flexible, "name", Getters::Accessible).expect("flexible");
    assert_eq!(from_flex.getter_member().0, visible);

    let tp_owner = vlie_declaration_index::source_method_type_param_owner(
        db.db(),
        kt_sf.file_id(db.db()),
        &vlie_declaration_types::ItemLoc::top_level(0),
        0,
        "probe",
    );
    let tp_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: tp_owner,
            index: 0,
        },
        Nullability::NotNull,
    );
    let from_tp = find(&ctx, expr, tp_ty, "name", Getters::Accessible).expect("bounded type param");
    assert_eq!(from_tp.getter_member().0, visible);
}
