// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inheritance, override deduplication, multi-root bounds, delegation, and API availability tests
//! for `kotlin_receiver_members`.

use vlie_core::KotlinVersion;
use vlie_declaration_index::{declared_nested_type_id, source_facade};
use vlie_inference_candidate_preparation::kotlin_receiver_members::{
    inherited_members, receiver_members,
};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{applied_ty, context_for, member_index_named, resolve_class};

use super::{owner_of, root, set_kotlin_version, setup_db};

#[test]
fn receiver_members_collects_overloads_overrides_and_excludes_extensions() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             open fun work(x: Int): String = \"base\"\n\
             fun work(x: String): String = \"base-str\"\n\
             fun inherited(): Int = 1\n\
         }\n\
         class Sub : Base() {\n\
             override fun work(x: Int): String = \"sub\"\n\
             fun work(x: Int, y: Int): String = \"sub-two\"\n\
             fun String.work(x: Int): String = \"ext\"\n\
         }\n\
         fun caller(s: Sub) {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 2, 0);
    let base = resolve_class(db.db(), "p", "Base");
    let sub = resolve_class(db.db(), "p", "Sub");
    let base_ty = applied_ty(db.db(), base, &[], Nullability::NotNull);

    let works = receiver_members(&ctx, sub, &[], None, &[base_ty], "work");
    assert_eq!(
        works.len(),
        3,
        "expected Sub(Int), Sub(Int,Int), Base(String)"
    );

    let owners_and_arities: Vec<_> = works
        .iter()
        .map(|m| (owner_of(&m.candidate), m.candidate.params.len()))
        .collect();
    assert!(owners_and_arities.contains(&(Some(sub), 1)));
    assert!(owners_and_arities.contains(&(Some(sub), 2)));
    assert!(owners_and_arities.contains(&(Some(base), 1)));
    assert!(!works.iter().any(|m| m.candidate.extended.is_some()));

    let inh = receiver_members(&ctx, sub, &[], None, &[base_ty], "inherited");
    assert_eq!(inh.len(), 1);
    assert_eq!(owner_of(&inh[0].candidate), Some(base));

    assert!(receiver_members(&ctx, sub, &[], None, &[base_ty], "missing").is_empty());
}

#[test]
fn receiver_members_substitutes_generic_args_and_erases_for_raw_java_written_receiver() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class GenericJava<T> {\n\
             public T echo(T value) { return value; }\n\
             public <U> U wrap(U input) { return input; }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 0, 0);
    let gj = resolve_class(db.db(), "p", "GenericJava");
    let kt_str = resolve_class(db.db(), "kotlin", "String");
    let str_ty = applied_ty(db.db(), kt_str, &[], Nullability::NotNull);

    let typed = receiver_members(&ctx, gj, &[TypeArg::Invariant(str_ty)], None, &[], "echo");
    assert_eq!(typed.len(), 1);
    assert_eq!(typed[0].candidate.params.len(), 1);
    assert_eq!(
        typed[0].candidate.params[0].with_nullability_stripped(db.db()),
        str_ty.with_nullability_stripped(db.db())
    );
    assert_eq!(
        typed[0]
            .candidate
            .result
            .probe()
            .with_nullability_stripped(db.db()),
        str_ty.with_nullability_stripped(db.db())
    );

    // Raw Java receiver in Kotlin preserves method's own `<U>` type params while leaving
    // class type parameter `T` unparameterized.
    let raw_ty = applied_ty(db.db(), gj, &[], Nullability::NotNull);
    let raw_wrap = receiver_members(&ctx, gj, &[], Some(raw_ty), &[], "wrap");
    assert_eq!(raw_wrap.len(), 1);
    assert!(raw_wrap[0].candidate.type_params.is_some());
    let raw_echo = receiver_members(&ctx, gj, &[], Some(raw_ty), &[], "echo");
    assert_eq!(raw_echo.len(), 1);
    assert_eq!(raw_echo[0].candidate.params.len(), 1);
}

#[test]
fn receiver_members_orders_kotlin_any_before_java_object_and_filters_jvm_only_members() {
    let mut db = setup_db();
    db.add_java(
        "package java.lang;\n\
         public class ExtraObjectHolder {}\n",
    );
    db.add_java(
        "package p;\n\
         public class PlainJava {}\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 0, 0);
    let plain_java = resolve_class(db.db(), "p", "PlainJava");
    let java_object = resolve_class(db.db(), "java.lang", "Object");
    let kt_any = resolve_class(db.db(), "kotlin", "Any");
    let kt_str = resolve_class(db.db(), "kotlin", "String");
    let obj_ty = applied_ty(db.db(), java_object, &[], Nullability::NotNull);

    // On a Java subclass, `kotlin.Any` precedes `java.lang.Object` so `toString()` is `kotlin.String` (NotNull).
    let sub_to_string = receiver_members(&ctx, plain_java, &[], None, &[obj_ty], "toString");
    assert_eq!(sub_to_string.len(), 1);
    assert_eq!(owner_of(&sub_to_string[0].candidate), Some(kt_any));
    assert_eq!(
        sub_to_string[0].candidate.result.probe(),
        applied_ty(db.db(), kt_str, &[], Nullability::NotNull)
    );

    // When the root itself IS `java.lang.Object`, `java.lang.Object.toString()` stays first.
    let direct_to_string = receiver_members(&ctx, java_object, &[], None, &[], "toString");
    assert_eq!(direct_to_string.len(), 1);
    assert_eq!(owner_of(&direct_to_string[0].candidate), Some(java_object));
}

#[test]
fn receiver_members_filters_jvm_only_object_wait_on_subclass_but_keeps_on_object() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public class Object {\n\
             public String toString() { return null; }\n\
             public final void wait() {}\n\
             public final void notify() {}\n\
         }\n\
         public class String {}\n",
    );
    db.add_kotlin(
        "package kotlin\n\
         open class Any { open fun toString(): String = \"\" }\n\
         class Unit\n\
         class String : Any()\n",
    );
    db.add_java(
        "package p;\n\
         public class Widget {}\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 0, 0);
    let widget = resolve_class(db.db(), "p", "Widget");
    let java_object = resolve_class(db.db(), "java.lang", "Object");
    let obj_ty = applied_ty(db.db(), java_object, &[], Nullability::NotNull);

    assert!(receiver_members(&ctx, widget, &[], None, &[obj_ty], "wait").is_empty());
    assert!(receiver_members(&ctx, widget, &[], None, &[obj_ty], "notify").is_empty());

    let direct_wait = receiver_members(&ctx, java_object, &[], None, &[], "wait");
    assert_eq!(direct_wait.len(), 1);
    assert_eq!(owner_of(&direct_wait[0].candidate), Some(java_object));
}

#[test]
fn inherited_members_handles_empty_roots_and_replaces_supertype_listed_before_subtype() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         interface TopA {\n\
             fun action(x: Int): String\n\
         }\n\
         interface TopB {\n\
             fun action(x: Int): String\n\
         }\n\
         interface Both : TopA, TopB {\n\
             override fun action(x: Int): String\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 3, 0);
    assert!(inherited_members(&ctx, &[], "action", false).is_empty());

    let top_a = resolve_class(db.db(), "p", "TopA");
    let top_b = resolve_class(db.db(), "p", "TopB");
    let both = resolve_class(db.db(), "p", "Both");
    let a_ty = applied_ty(db.db(), top_a, &[], Nullability::NotNull);
    let b_ty = applied_ty(db.db(), top_b, &[], Nullability::NotNull);

    // Listing both supertypes BEFORE the subtype exercises `overrides_indices` replacing index 0
    // and removing extra overridden entries (`overrides_indices[1..]`).
    let roots = [
        root(top_a, &[], None, &[]),
        root(top_b, &[], None, &[]),
        root(both, &[], None, &[a_ty, b_ty]),
    ];
    let members = inherited_members(&ctx, &roots, "action", false);
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].0, 2);
    assert_eq!(owner_of(&members[0].1.candidate), Some(both));
}

#[test]
fn inherited_members_resolves_generic_supertype_bound_beside_specialized_subtype_bound() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         interface Slot<T> {\n\
             fun put(value: T)\n\
         }\n\
         interface IntSlot : Slot<Int> {\n\
             override fun put(value: Int)\n\
         }\n\
         class Box<T> {\n\
             fun caller() {}\n\
         }\n",
    );
    db.seal_workspace();

    let box_tid = resolve_class(db.db(), "p", "Box");
    let ctx = context_for(
        db.db(),
        kt_sf,
        2,
        member_index_named(db.db(), box_tid, "caller"),
    );
    let slot = resolve_class(db.db(), "p", "Slot");
    let int_slot = resolve_class(db.db(), "p", "IntSlot");
    let kt_int = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let box_tp = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_tid,
            index: 0,
        },
        Nullability::NotNull,
    );
    let slot_int = applied_ty(
        db.db(),
        slot,
        &[TypeArg::Invariant(kt_int)],
        Nullability::NotNull,
    );

    // Intersection `Slot<T> & IntSlot` where `IntSlot : Slot<Int>`:
    // `IntSlot.put(Int)` overrides `Slot<T>.put(T)` via `sup_via == Slot<Int>`.
    let box_tp_args = [TypeArg::Invariant(box_tp)];
    let roots = [
        root(slot, &box_tp_args, None, &[]),
        root(int_slot, &[], None, &[slot_int]),
    ];
    let members = inherited_members(&ctx, &roots, "put", false);
    assert_eq!(members.len(), 1);
    assert_eq!(owner_of(&members[0].1.candidate), Some(int_slot));
}

#[test]
fn inherited_members_keeps_distinct_generic_overloads_and_replaces_inaccessible_same_sig_across_unrelated_bounds()
 {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         interface IntListUser {\n\
             fun accept(xs: List<Int>)\n\
         }\n\
         interface StrListUser {\n\
             fun accept(xs: List<String>)\n\
         }\n\
         open class HiddenFirst {\n\
             private fun ping(v: Int): String = \"hidden\"\n\
         }\n\
         interface VisibleSecond {\n\
             fun ping(v: Int): String\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 4, 0);
    let int_user = resolve_class(db.db(), "p", "IntListUser");
    let str_user = resolve_class(db.db(), "p", "StrListUser");
    let hidden = resolve_class(db.db(), "p", "HiddenFirst");
    let visible = resolve_class(db.db(), "p", "VisibleSecond");

    // Equal erasure (`List`) across unrelated bounds with different type arguments: both stay.
    let overloads = inherited_members(
        &ctx,
        &[
            root(int_user, &[], None, &[]),
            root(str_user, &[], None, &[]),
        ],
        "accept",
        false,
    );
    assert_eq!(overloads.len(), 2);
    assert_eq!(overloads[0].0, 0);
    assert_eq!(overloads[1].0, 1);

    // Identical signature across unrelated bounds: inaccessible first is replaced by reachable second.
    let replaced = inherited_members(
        &ctx,
        &[root(hidden, &[], None, &[]), root(visible, &[], None, &[])],
        "ping",
        false,
    );
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].0, 1);
    assert_eq!(owner_of(&replaced[0].1.candidate), Some(visible));

    // When visible is listed first, it stays and hidden second is ignored.
    let kept = inherited_members(
        &ctx,
        &[root(visible, &[], None, &[]), root(hidden, &[], None, &[])],
        "ping",
        false,
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].0, 0);
    assert_eq!(owner_of(&kept[0].1.candidate), Some(visible));
}

#[test]
fn inherited_members_respects_super_access_on_mapped_java_methods() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java(
        "package java.lang;\n\
         public class Object { public String toString() { return null; } }\n\
         public class String {}\n",
    );
    db.add_java(
        "package java.util;\n\
         public interface Map<K, V> {\n\
             V get(Object k);\n\
             V getOrDefault(Object k, V d);\n\
             int size();\n\
         }\n",
    );
    db.add_kotlin(
        "package kotlin\n\
         open class Any { open fun toString(): String = \"\" }\n\
         class Unit\n\
         class Int : Any()\n\
         class String : Any()\n",
    );
    db.add_kotlin(
        "package kotlin.collections\n\
         interface Map<K, out V> {\n\
             val size: Int\n\
             operator fun get(key: K): V?\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package app\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 0, 0);
    let kt_map = resolve_class(db.db(), "kotlin.collections", "Map");
    let java_map = resolve_class(db.db(), "java.util", "Map");
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let args = [TypeArg::Invariant(kt_str), TypeArg::Invariant(kt_str)];

    // Without `super_access`, `kotlin.collections.Map` does not expose `java.util.Map.getOrDefault`.
    assert!(
        inherited_members(
            &ctx,
            &[root(kt_map, &args, None, &[])],
            "getOrDefault",
            false
        )
        .is_empty()
    );
    // With `super_access == true`, `mapped_java_super_member` requires bytecode JVM descriptors
    // and filters dropped `size()` as well as source-only stubs without bytecode descriptors.
    assert!(
        inherited_members(
            &ctx,
            &[root(kt_map, &args, None, &[])],
            "getOrDefault",
            true
        )
        .is_empty()
    );
    assert!(inherited_members(&ctx, &[root(kt_map, &args, None, &[])], "size", true).is_empty());
    let _ = java_map;
}

#[test]
fn receiver_members_respects_delegation_api_availability_inner_outer_and_multifile_facade() {
    let mut db = setup_db();
    set_kotlin_version(&mut db, KotlinVersion::V2_0);
    let (facade_part1, _) = db.add_kotlin(
        "@file:JvmName(\"Tools\")\n\
         @file:JvmMultifileClass\n\
         package facades\n\
         fun join(a: Int): String = \"\"\n",
    );
    db.add_kotlin(
        "@file:JvmName(\"Tools\")\n\
         @file:JvmMultifileClass\n\
         package facades\n\
         fun join(a: String): String = \"\"\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         interface Service {\n\
             fun serve(): Int\n\
         }\n\
         open class BaseService {\n\
             open fun serve(): Int = 1\n\
         }\n\
         class Delegating(val s: Service) : BaseService(), Service by s\n\
         class Versioned {\n\
             @kotlin.SinceKotlin(\"2.1\")\n\
             fun futureOnly(): Int = 1\n\
             @kotlin.Deprecated(\"gone\", level = DeprecationLevel.HIDDEN)\n\
             fun hiddenApi(): Int = 2\n\
             fun currentApi(): Int = 3\n\
         }\n\
         class Outer<T> {\n\
             open inner class Inner {\n\
                 fun fetch(): T = null!!\n\
             }\n\
         }\n\
         class SubInner : Outer<String>.Inner()\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 6, 0);

    let versioned = resolve_class(db.db(), "p", "Versioned");
    assert!(receiver_members(&ctx, versioned, &[], None, &[], "futureOnly").is_empty());
    assert!(receiver_members(&ctx, versioned, &[], None, &[], "hiddenApi").is_empty());
    assert_eq!(
        receiver_members(&ctx, versioned, &[], None, &[], "currentApi").len(),
        1
    );

    let service = resolve_class(db.db(), "p", "Service");
    let base_service = resolve_class(db.db(), "p", "BaseService");
    let delegating = resolve_class(db.db(), "p", "Delegating");
    let base_ty = applied_ty(db.db(), base_service, &[], Nullability::NotNull);
    let svc_ty = applied_ty(db.db(), service, &[], Nullability::NotNull);
    // `BaseService.serve()` is replaced by delegation to `Service by s`, so `Service.serve()` wins.
    let del_members = receiver_members(&ctx, delegating, &[], None, &[base_ty, svc_ty], "serve");
    assert_eq!(del_members.len(), 1);
    assert_eq!(owner_of(&del_members[0].candidate), Some(service));

    let outer = resolve_class(db.db(), "p", "Outer");
    let inner = declared_nested_type_id(db.db(), outer, "Inner").expect("Inner");
    let sub_inner = resolve_class(db.db(), "p", "SubInner");
    let kt_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );
    let outer_str = applied_ty(
        db.db(),
        outer,
        &[TypeArg::Invariant(kt_str)],
        Nullability::NotNull,
    );
    let super_inner = Type::new(
        db.db(),
        TypeKind::Applied {
            base: inner,
            args: Box::new([]),
            outer: Some(outer_str),
        },
        Nullability::NotNull,
    );
    let fetch = receiver_members(&ctx, sub_inner, &[], None, &[super_inner], "fetch");
    assert_eq!(fetch.len(), 1);
    assert_eq!(fetch[0].outer, Some(outer_str));

    // Multi-file facade collects overloads from both facade parts.
    let facade = source_facade(db.db(), facade_part1).expect("Tools facade");
    let joined = receiver_members(&ctx, facade, &[], None, &[], "join");
    assert_eq!(joined.len(), 2);
}
