// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Field/property lookup and generic/enclosing receiver projection tests for `value_member_lookup`.

use vlie_core::KotlinVersion;
use vlie_declaration_index::declared_nested_type_id;
use vlie_declaration_types::{FieldScope, SYNTHETIC_ENUM_ENTRIES_INDEX};
use vlie_hir_queries::{anonymous_class_type_id, local_class_type_id};
use vlie_inference_candidate_preparation::value_member_lookup::{
    lookup_field_in_type, member_type_from_index_via_receiver, member_type_on_extension_receiver,
};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{applied_ty, context_for, member_index_named, prim_ty, resolve_class};

use super::{applied_with_outer, base_of, set_kotlin_version, setup_db};

#[test]
fn lookup_field_in_type_respects_java_field_scopes_enums_and_owner_file_imports() {
    let mut db = setup_db();
    db.add_java(
        "package dep;\n\
         public class Token {}\n",
    );
    db.add_java(
        "package model;\n\
         import dep.Token;\n\
         public class Holder {\n\
             public Token instField;\n\
             public static int staticCount;\n\
             public String methodNotField() { return null; }\n\
         }\n\
         public enum Color {\n\
             RED, GREEN;\n\
             public int rgb;\n\
         }\n",
    );
    let (java_caller, _) = db.add_java(
        "package caller;\n\
         public class App {\n\
             void run() {}\n\
         }\n",
    );
    let (kt_caller, _) = db.add_kotlin(
        "package caller\n\
         fun run() {}\n",
    );
    db.seal_workspace();

    let j_ctx = context_for(db.db(), java_caller, 0, 0);
    let k_ctx = context_for(db.db(), kt_caller, 0, 0);
    let holder = resolve_class(db.db(), "model", "Holder");
    let token = resolve_class(db.db(), "dep", "Token");
    let color = resolve_class(db.db(), "model", "Color");

    // Instance field type resolves against `Holder`'s own file imports (`dep.Token`),
    // even though `caller.App` does not import `dep.Token`.
    let (inst_ty, inst_idx) =
        lookup_field_in_type(&j_ctx, holder, "instField", FieldScope::Any).expect("instField");
    assert_eq!(base_of(db.db(), inst_ty), Some(token));
    assert_eq!(inst_idx, member_index_named(db.db(), holder, "instField"));
    assert!(lookup_field_in_type(&j_ctx, holder, "instField", FieldScope::InstanceOnly).is_some());
    assert!(lookup_field_in_type(&j_ctx, holder, "instField", FieldScope::StaticOnly).is_none());

    // Static field appears in `Any` and `StaticOnly`, excluded in `InstanceOnly`.
    let (st_ty, st_idx) =
        lookup_field_in_type(&j_ctx, holder, "staticCount", FieldScope::StaticOnly)
            .expect("staticCount");
    assert_eq!(st_ty, prim_ty(db.db(), PrimitiveType::Int));
    assert_eq!(st_idx, member_index_named(db.db(), holder, "staticCount"));
    assert!(lookup_field_in_type(&j_ctx, holder, "staticCount", FieldScope::Any).is_some());
    assert!(
        lookup_field_in_type(&j_ctx, holder, "staticCount", FieldScope::InstanceOnly).is_none()
    );

    // Methods and absent names are never returned by `lookup_field_in_type`.
    assert!(lookup_field_in_type(&j_ctx, holder, "methodNotField", FieldScope::Any).is_none());
    assert!(lookup_field_in_type(&j_ctx, holder, "missing", FieldScope::Any).is_none());

    // Enum constants are static-scoped; synthetic `entries` exists only in Kotlin non-instance scope.
    let (red_ty, _) =
        lookup_field_in_type(&j_ctx, color, "RED", FieldScope::StaticOnly).expect("RED constant");
    assert_eq!(base_of(db.db(), red_ty), Some(color));
    assert!(lookup_field_in_type(&j_ctx, color, "RED", FieldScope::Any).is_some());
    assert!(lookup_field_in_type(&j_ctx, color, "RED", FieldScope::InstanceOnly).is_none());

    assert!(lookup_field_in_type(&j_ctx, color, "entries", FieldScope::StaticOnly).is_none());
    assert!(lookup_field_in_type(&k_ctx, color, "entries", FieldScope::InstanceOnly).is_none());
    let (entries_ty, entries_idx) =
        lookup_field_in_type(&k_ctx, color, "entries", FieldScope::StaticOnly)
            .expect("Kotlin synthetic enum entries");
    assert_eq!(entries_idx, SYNTHETIC_ENUM_ENTRIES_INDEX);
    assert_eq!(
        base_of(db.db(), entries_ty),
        Some(resolve_class(db.db(), "kotlin.enums", "EnumEntries"))
    );
}

#[test]
fn lookup_field_in_type_handles_kotlin_properties_extensions_objects_and_enum_api_versions() {
    let mut db = setup_db();
    set_kotlin_version(&mut db, KotlinVersion::V2_0);
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         class Props {\n\
             val explicit: String = \"ok\"\n\
             val inferred = 42\n\
             val String.extProp: Int get() = 1\n\
             companion object {\n\
                 val compVal: String = \"c\"\n\
             }\n\
         }\n\
         object Singleton {\n\
             val singletonVal: Int = 7\n\
         }\n\
         enum class Status {\n\
             OK,\n\
             @kotlin.SinceKotlin(\"2.1\")\n\
             FUTURE,\n\
             @kotlin.Deprecated(\"old\", level = DeprecationLevel.HIDDEN)\n\
             GONE;\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 3, 0);
    let props = resolve_class(db.db(), "p", "Props");
    let singleton = resolve_class(db.db(), "p", "Singleton");
    let status = resolve_class(db.db(), "p", "Status");
    let kt_str = resolve_class(db.db(), "kotlin", "String");
    let kt_int = resolve_class(db.db(), "kotlin", "Int");

    let (exp_ty, _) =
        lookup_field_in_type(&ctx, props, "explicit", FieldScope::InstanceOnly).expect("explicit");
    assert_eq!(base_of(db.db(), exp_ty), Some(kt_str));
    assert!(lookup_field_in_type(&ctx, props, "explicit", FieldScope::StaticOnly).is_none());

    // Omitted explicit type finds the member slot (falling back to Error when no body inference provider is wired).
    let (inf_ty, inf_idx) =
        lookup_field_in_type(&ctx, props, "inferred", FieldScope::InstanceOnly).expect("inferred");
    assert_eq!(inf_idx, member_index_named(db.db(), props, "inferred"));
    assert!(inf_ty.has_error(db.db()) || base_of(db.db(), inf_ty) == Some(kt_int));

    // Extension properties are excluded from `lookup_field_in_type`.
    assert!(lookup_field_in_type(&ctx, props, "extProp", FieldScope::Any).is_none());

    // Object and companion object properties are allowed under `InstanceOnly` and `Any`.
    let (s_ty, _) = lookup_field_in_type(&ctx, singleton, "singletonVal", FieldScope::InstanceOnly)
        .expect("singletonVal");
    assert_eq!(base_of(db.db(), s_ty), Some(kt_int));
    let comp = vlie_declaration_index::companion_type_id(db.db(), props).expect("companion");
    assert!(lookup_field_in_type(&ctx, comp, "compVal", FieldScope::InstanceOnly).is_some());

    // Kotlin enum constants honor `@SinceKotlin` and `@Deprecated(HIDDEN)`.
    assert!(lookup_field_in_type(&ctx, status, "OK", FieldScope::StaticOnly).is_some());
    assert!(lookup_field_in_type(&ctx, status, "FUTURE", FieldScope::StaticOnly).is_none());
    assert!(lookup_field_in_type(&ctx, status, "GONE", FieldScope::StaticOnly).is_none());

    // Kotlin enum also exposes `entries` (synthesized into source enum members or via
    // `SYNTHETIC_ENUM_ENTRIES_INDEX` for class-file enums).
    let (entries_ty, entries_idx) =
        lookup_field_in_type(&ctx, status, "entries", FieldScope::Any).expect("Status.entries");
    assert!(
        entries_idx == SYNTHETIC_ENUM_ENTRIES_INDEX
            || base_of(db.db(), entries_ty)
                == Some(resolve_class(db.db(), "kotlin.enums", "EnumEntries"))
    );
}

#[test]
fn lookup_field_in_type_resolves_local_and_anonymous_class_fields_and_properties() {
    let mut db = setup_db();
    let (java_sf, _) = db.add_java(
        "package p;\n\
         public class LocalHost {\n\
             <M> void run() {\n\
                 class LocalBox {\n\
                     class InnerTag {}\n\
                     InnerTag tag;\n\
                     M payload;\n\
                     static int counter;\n\
                     void ignoreMethod() {}\n\
                 }\n\
                 Object anon = new Object() {\n\
                     String label;\n\
                 };\n\
             }\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         fun ktHost() {\n\
             class KtLocal {\n\
                 val title: String = \"ok\"\n\
                 fun ignoreFun(): Int = 1\n\
             }\n\
             val obj = object {\n\
                 val count: Int = 9\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let j_ctx = context_for(db.db(), java_sf, 0, 0);
    let local_idx = j_ctx
        .bwsm
        .body
        .local_classes
        .iter()
        .position(|lc| lc.name.as_str() == "LocalBox")
        .expect("LocalBox entry") as u32;
    let local_tid = local_class_type_id(db.db(), &j_ctx.bwsm.body, j_ctx.func, local_idx)
        .expect("LocalBox TypeId");
    let (tag_ty, _) =
        lookup_field_in_type(&j_ctx, local_tid, "tag", FieldScope::InstanceOnly).expect("tag");
    assert!(!tag_ty.has_error(db.db()));
    let (payload_ty, _) =
        lookup_field_in_type(&j_ctx, local_tid, "payload", FieldScope::InstanceOnly)
            .expect("payload");
    assert!(matches!(
        payload_ty.kind(db.db()),
        TypeKind::TypeParam { .. }
    ));
    assert!(lookup_field_in_type(&j_ctx, local_tid, "counter", FieldScope::StaticOnly).is_some());
    assert!(lookup_field_in_type(&j_ctx, local_tid, "counter", FieldScope::InstanceOnly).is_none());
    assert!(lookup_field_in_type(&j_ctx, local_tid, "ignoreMethod", FieldScope::Any).is_none());

    let anon_tid = anonymous_class_type_id(db.db(), j_ctx.func, 0);
    let (label_ty, _) =
        lookup_field_in_type(&j_ctx, anon_tid, "label", FieldScope::InstanceOnly).expect("label");
    assert_eq!(
        base_of(db.db(), label_ty),
        Some(resolve_class(db.db(), "java.lang", "String"))
    );

    let k_ctx = context_for(db.db(), kt_sf, 0, 0);
    let kt_local =
        local_class_type_id(db.db(), &k_ctx.bwsm.body, k_ctx.func, 0).expect("KtLocal TypeId");
    let (title_ty, _) =
        lookup_field_in_type(&k_ctx, kt_local, "title", FieldScope::InstanceOnly).expect("title");
    assert_eq!(
        base_of(db.db(), title_ty),
        Some(resolve_class(db.db(), "kotlin", "String"))
    );
    assert!(lookup_field_in_type(&k_ctx, kt_local, "ignoreFun", FieldScope::Any).is_none());

    let kt_anon = anonymous_class_type_id(db.db(), k_ctx.func, 0);
    let (count_ty, _) =
        lookup_field_in_type(&k_ctx, kt_anon, "count", FieldScope::InstanceOnly).expect("count");
    assert_eq!(
        base_of(db.db(), count_ty),
        Some(resolve_class(db.db(), "kotlin", "Int"))
    );
}

#[test]
fn member_type_from_index_via_receiver_handles_direct_wildcard_inherited_and_enclosing_types() {
    let mut db = setup_db();
    db.add_java(
        "package p;\n\
         public class Holder<X> {\n\
             public X value;\n\
         }\n\
         public class Base<G> {\n\
             public G getGen() { return null; }\n\
         }\n\
         public class Mid<Y> extends Base<Holder<Y>> {}\n\
         public class Leaf extends Mid<String> {}\n\
         public class Bounded<B extends Number> extends Base<B> {\n\
             public B getSelf() { return null; }\n\
         }\n\
         public class Outer<T> {\n\
             public class Inner {\n\
                 public T getOuterVal() { return null; }\n\
             }\n\
         }\n\
         public class SubInner extends Outer<Long>.Inner {}\n",
    );
    let (java_sf, _) = db.add_java(
        "package p;\n\
         public class Caller {\n\
             void run() {}\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), java_sf, 0, 0);
    let holder = resolve_class(db.db(), "p", "Holder");
    let base = resolve_class(db.db(), "p", "Base");
    let leaf = resolve_class(db.db(), "p", "Leaf");
    let bounded = resolve_class(db.db(), "p", "Bounded");
    let outer = resolve_class(db.db(), "p", "Outer");
    let inner = declared_nested_type_id(db.db(), outer, "Inner").expect("Inner");
    let sub_inner = resolve_class(db.db(), "p", "SubInner");
    let j_str = applied_ty(
        db.db(),
        resolve_class(db.db(), "java.lang", "String"),
        &[],
        Nullability::NotNull,
    );
    let j_num = resolve_class(db.db(), "java.lang", "Number");
    let j_long = resolve_class(db.db(), "java.lang", "Long");

    let get_gen = member_index_named(db.db(), base, "getGen");
    let get_self = member_index_named(db.db(), bounded, "getSelf");
    let get_outer_val = member_index_named(db.db(), inner, "getOuterVal");

    // Direct invariant receiver keeps `Base`'s bare `TypeParam`.
    let direct_inv = applied_ty(
        db.db(),
        base,
        &[TypeArg::Invariant(j_str)],
        Nullability::NotNull,
    );
    let InferTy::Resolved(direct_ty) =
        member_type_from_index_via_receiver(&ctx, base, get_gen, direct_inv)
    else {
        panic!("expected resolved type");
    };
    assert!(matches!(
        direct_ty.kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == base
    ));

    // Direct star/wildcard receiver capture-converts to `Bounded`'s declared bound `Number`.
    let direct_star = applied_ty(db.db(), bounded, &[TypeArg::Star], Nullability::NotNull);
    let InferTy::Resolved(star_ty) =
        member_type_from_index_via_receiver(&ctx, bounded, get_self, direct_star)
    else {
        panic!("expected resolved star type");
    };
    assert_eq!(base_of(db.db(), star_ty), Some(j_num));

    // Multi-level inherited generic member: `Leaf -> Mid<String> -> Base<Holder<String>>`.
    let leaf_ty = applied_ty(db.db(), leaf, &[], Nullability::NotNull);
    let InferTy::Resolved(inh_ty) =
        member_type_from_index_via_receiver(&ctx, base, get_gen, leaf_ty)
    else {
        panic!("expected resolved inherited type");
    };
    match inh_ty.kind(db.db()) {
        TypeKind::Applied { base: b, args, .. } => {
            assert_eq!(*b, holder);
            assert_eq!(args.len(), 1);
            assert_eq!(
                args[0].inner().and_then(|t| base_of(db.db(), t)),
                Some(resolve_class(db.db(), "java.lang", "String"))
            );
        }
        other => panic!("expected Holder<String>, got {other:?}"),
    }

    // Wildcard capture before supertype walk: `Bounded<?>` captures `B <: Number` before walking to `Base<B>`.
    let InferTy::Resolved(cap_super_ty) =
        member_type_from_index_via_receiver(&ctx, base, get_gen, direct_star)
    else {
        panic!("expected resolved captured supertype member");
    };
    assert_eq!(base_of(db.db(), cap_super_ty), Some(j_num));

    // Direct inner class receiver `Outer<String>.Inner` substitutes enclosing `T -> String`.
    let outer_str = applied_ty(
        db.db(),
        outer,
        &[TypeArg::Invariant(j_str)],
        Nullability::NotNull,
    );
    let inner_recv = applied_with_outer(db.db(), inner, &[], Some(outer_str), Nullability::NotNull);
    let InferTy::Resolved(inner_ty) =
        member_type_from_index_via_receiver(&ctx, inner, get_outer_val, inner_recv)
    else {
        panic!("expected resolved inner type");
    };
    assert_eq!(
        base_of(db.db(), inner_ty),
        Some(resolve_class(db.db(), "java.lang", "String"))
    );

    // Inherited inner supertype `SubInner extends Outer<Long>.Inner` substitutes `super_outer`'s `T -> Long`.
    let sub_inner_ty = applied_ty(db.db(), sub_inner, &[], Nullability::NotNull);
    let InferTy::Resolved(sub_inner_res) =
        member_type_from_index_via_receiver(&ctx, inner, get_outer_val, sub_inner_ty)
    else {
        panic!("expected resolved SubInner type");
    };
    assert_eq!(base_of(db.db(), sub_inner_res), Some(j_long));

    // Non-applied receiver (e.g. primitive) leaves the raw declared type intact.
    let prim_recv = prim_ty(db.db(), PrimitiveType::Int);
    let InferTy::Resolved(non_applied) =
        member_type_from_index_via_receiver(&ctx, base, get_gen, prim_recv)
    else {
        panic!("expected resolved raw type");
    };
    assert!(matches!(
        non_applied.kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == base
    ));
}

#[test]
fn member_type_on_extension_receiver_substitutes_direct_and_inherited_receiver_args() {
    let mut db = setup_db();
    let (kt_sf, _) = db.add_kotlin(
        "package p\n\
         open class Box<T>(val item: T)\n\
         class IntBox(item: Int) : Box<Int>(item)\n\
         class Plain(val label: String)\n\
         fun caller() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), kt_sf, 3, 0);
    let box_tid = resolve_class(db.db(), "p", "Box");
    let int_box = resolve_class(db.db(), "p", "IntBox");
    let plain = resolve_class(db.db(), "p", "Plain");
    let kt_str = resolve_class(db.db(), "kotlin", "String");
    let kt_int = resolve_class(db.db(), "kotlin", "Int");
    let str_ty = applied_ty(db.db(), kt_str, &[], Nullability::NotNull);

    let item_idx = member_index_named(db.db(), box_tid, "item");
    let label_idx = member_index_named(db.db(), plain, "label");

    // Direct generic receiver `Box<String>` substitutes `T -> String` (unlike `member_type_from_index_via_receiver`).
    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(str_ty)],
        Nullability::NotNull,
    );
    let InferTy::Resolved(direct_sub) =
        member_type_on_extension_receiver(&ctx, box_tid, item_idx, box_str)
    else {
        panic!("expected resolved direct substitution");
    };
    assert_eq!(base_of(db.db(), direct_sub), Some(kt_str));

    // Inherited receiver `IntBox : Box<Int>` substitutes `T -> Int`.
    let int_box_ty = applied_ty(db.db(), int_box, &[], Nullability::NotNull);
    let InferTy::Resolved(inherited_sub) =
        member_type_on_extension_receiver(&ctx, box_tid, item_idx, int_box_ty)
    else {
        panic!("expected resolved inherited substitution");
    };
    assert_eq!(base_of(db.db(), inherited_sub), Some(kt_int));

    // Non-generic direct receiver (`args.is_empty()`) returns declared type directly.
    let plain_ty = applied_ty(db.db(), plain, &[], Nullability::NotNull);
    let InferTy::Resolved(plain_res) =
        member_type_on_extension_receiver(&ctx, plain, label_idx, plain_ty)
    else {
        panic!("expected resolved plain type");
    };
    assert_eq!(base_of(db.db(), plain_res), Some(kt_str));

    // Non-applied receiver returns declared type untouched.
    let err_ty = Type::new_error(db.db());
    let InferTy::Resolved(err_res) =
        member_type_on_extension_receiver(&ctx, box_tid, item_idx, err_ty)
    else {
        panic!("expected resolved fallback type");
    };
    assert!(matches!(
        err_res.kind(db.db()),
        TypeKind::TypeParam { owner, index: 0 } if *owner == box_tid
    ));
}
