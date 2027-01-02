// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_preparation::member_property_receiver`.

use std::collections::BTreeMap;

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_declaration_index::KotlinApiUseSite;
use vlie_declaration_types::FieldScope;
use vlie_hir_queries::local_class_type_id;
use vlie_inference_candidate_preparation::member_property_receiver::member_property_for_use;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{LanguageVersions, TestDb};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, fn_ty,
    member_index_named, prim_ty, resolve_class,
};

fn configure_api_version(db: &mut TestDb, _file_id: vlie_core::FileId, api_version: &str) {
    let kotlin = KotlinVersion::of_release(api_version).expect("valid Kotlin API version");
    let versions = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            kotlin,
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
}

// ── Kotlin properties, scopes, generics, and overrides ─────────────────────

#[test]
fn member_property_for_use_resolves_kotlin_instance_companion_and_object_properties() {
    let (mut db, sf) = TestDb::single_kotlin(
        "class Item {\n\
             val title: String = \"\"\n\
             var count: Int = 0\n\
             companion object {\n\
                 val tag: String = \"c\"\n\
             }\n\
         }\n\
         object Global {\n\
             val version: Int = 1\n\
         }\n\
         fun caller() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let item_id = resolve_class(ctx.db, "", "Item");
    let global_id = resolve_class(ctx.db, "", "Global");
    let comp_id = vlie_declaration_index::companion_type_id_in(ctx.db, ctx.view, item_id)
        .expect("Item.Companion");
    let str_ty = applied_ty(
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

    let item_ty = applied_ty(ctx.db, item_id, &[], Nullability::NotNull);
    let title_idx = member_index_named(ctx.db, item_id, "title");
    let count_idx = member_index_named(ctx.db, item_id, "count");

    let (title_res, title_ty) = member_property_for_use(
        &ctx,
        item_ty,
        "title",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Item.title");
    assert_eq!(
        title_res,
        ResolvedName::Extension {
            receiver: item_id,
            member_index: title_idx,
        }
    );
    assert_eq!(title_ty, str_ty);

    let (count_res, count_ty) = member_property_for_use(
        &ctx,
        item_ty,
        "count",
        FieldScope::Any,
        KotlinApiUseSite::Write,
    )
    .expect("Item.count");
    assert_eq!(
        count_res,
        ResolvedName::Extension {
            receiver: item_id,
            member_index: count_idx,
        }
    );
    assert_eq!(count_ty, int_ty);

    // Instance properties are rejected by FieldScope::StaticOnly.
    assert!(
        member_property_for_use(
            &ctx,
            item_ty,
            "title",
            FieldScope::StaticOnly,
            KotlinApiUseSite::Read
        )
        .is_none()
    );
    // Missing property returns None.
    assert!(
        member_property_for_use(
            &ctx,
            item_ty,
            "absent",
            FieldScope::Any,
            KotlinApiUseSite::Read
        )
        .is_none()
    );

    // Companion object narrows StaticOnly to InstanceOnly, exposing its property.
    let comp_ty = applied_ty(ctx.db, comp_id, &[], Nullability::NotNull);
    let tag_idx = member_index_named(ctx.db, comp_id, "tag");
    let (tag_res, tag_ty) = member_property_for_use(
        &ctx,
        comp_ty,
        "tag",
        FieldScope::StaticOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Companion.tag");
    assert_eq!(
        tag_res,
        ResolvedName::Extension {
            receiver: comp_id,
            member_index: tag_idx,
        }
    );
    assert_eq!(tag_ty, str_ty);

    // Object property is reachable under InstanceOnly and Any.
    let global_ty = applied_ty(ctx.db, global_id, &[], Nullability::NotNull);
    let (_, ver_ty) = member_property_for_use(
        &ctx,
        global_ty,
        "version",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Global.version");
    assert_eq!(ver_ty, int_ty);
}

#[test]
fn member_property_for_use_substitutes_generic_and_inherited_properties_and_overrides() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Box<T>(val item: T)\n\
         class StringBox : Box<String>(\"\")\n\
         open class Base { open val label: Any = \"\" }\n\
         class Derived : Base() { override val label: String = \"\" }\n\
         fun caller() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 4, 0);

    let box_id = resolve_class(ctx.db, "", "Box");
    let str_box_id = resolve_class(ctx.db, "", "StringBox");
    let derived_id = resolve_class(ctx.db, "", "Derived");
    let str_ty = applied_ty(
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

    // Direct generic receiver `Box<Int>.item` -> `Int`.
    let box_int = applied_ty(
        ctx.db,
        box_id,
        &[TypeArg::Invariant(int_ty)],
        Nullability::NotNull,
    );
    let (res_box, ty_box) = member_property_for_use(
        &ctx,
        box_int,
        "item",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Box<Int>.item");
    assert!(matches!(res_box, ResolvedName::Extension { receiver, .. } if receiver == box_id));
    assert_eq!(ty_box, int_ty);

    // Subclass `StringBox` inherits `Box<String>.item` -> `String`.
    let str_box = applied_ty(ctx.db, str_box_id, &[], Nullability::NotNull);
    let (res_sub, ty_sub) = member_property_for_use(
        &ctx,
        str_box,
        "item",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("StringBox.item");
    assert!(matches!(res_sub, ResolvedName::Extension { receiver, .. } if receiver == box_id));
    assert_eq!(ty_sub, str_ty);

    // Overridden property picks Derived's narrower type `String`.
    let derived_ty = applied_ty(ctx.db, derived_id, &[], Nullability::NotNull);
    let (res_ov, ty_ov) = member_property_for_use(
        &ctx,
        derived_ty,
        "label",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Derived.label");
    assert!(matches!(res_ov, ResolvedName::Extension { receiver, .. } if receiver == derived_id));
    assert_eq!(ty_ov, str_ty);
}

#[test]
fn member_property_for_use_prefers_mutable_var_and_covariant_val_in_intersection() {
    let (mut db, sf) = TestDb::single_kotlin(
        "interface ReadWide { val data: Any; val rw: Any }\n\
         interface ReadNarrow { val data: String; val rw: String }\n\
         interface MutableWide { var rw: Any }\n\
         fun caller() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let wide_id = resolve_class(ctx.db, "", "ReadWide");
    let narrow_id = resolve_class(ctx.db, "", "ReadNarrow");
    let mut_id = resolve_class(ctx.db, "", "MutableWide");
    let any_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Any"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    let wide_ty = applied_ty(ctx.db, wide_id, &[], Nullability::NotNull);
    let narrow_ty = applied_ty(ctx.db, narrow_id, &[], Nullability::NotNull);
    let mut_ty = applied_ty(ctx.db, mut_id, &[], Nullability::NotNull);

    // Between two `val`s, prefers the covariant read type `String`.
    let ro_inter = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([wide_ty, narrow_ty])),
        Nullability::NotNull,
    );
    let (data_res, data_ty) = member_property_for_use(
        &ctx,
        ro_inter,
        "data",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("intersection data");
    assert!(matches!(data_res, ResolvedName::Extension { receiver, .. } if receiver == narrow_id));
    assert_eq!(data_ty, str_ty);

    // Between a narrower `val` and a wider `var`, prefers the mutable `var`.
    let rw_inter = Type::new(
        ctx.db,
        TypeKind::Intersection(Box::new([narrow_ty, mut_ty])),
        Nullability::NotNull,
    );
    let (rw_res, rw_ty) = member_property_for_use(
        &ctx,
        rw_inter,
        "rw",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("intersection rw");
    assert!(matches!(rw_res, ResolvedName::Extension { receiver, .. } if receiver == mut_id));
    assert_eq!(rw_ty, any_ty);
}

#[test]
fn member_property_for_use_observes_since_kotlin_api_bounds_for_read_write_and_reference() {
    let mut db = TestDb::new();
    let (sf, fid) = db.add_kotlin(
        "class Api {\n\
             @SinceKotlin(\"2.1\")\n\
             val future: Int = 1\n\
             @set:SinceKotlin(\"2.1\")\n\
             var split: Int = 1\n\
         }\n\
         open class BaseApi {\n\
             open val evolved: Int = 1\n\
         }\n\
         class SubApi : BaseApi() {\n\
             @SinceKotlin(\"2.1\")\n\
             override val evolved: Int = 2\n\
         }\n\
         fun caller() {}\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    configure_api_version(&mut db, fid, "2.0");
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 3, 0);
    let api_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "Api"),
        &[],
        Nullability::NotNull,
    );
    let sub_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "", "SubApi"),
        &[],
        Nullability::NotNull,
    );

    // Whole property gated at 2.1 is unavailable at 2.0 for Read, Write, and Reference.
    for site in [
        KotlinApiUseSite::Read,
        KotlinApiUseSite::Write,
        KotlinApiUseSite::Reference,
    ] {
        assert!(
            member_property_for_use(&ctx, api_ty, "future", FieldScope::InstanceOnly, site)
                .is_none()
        );
    }

    // Setter-only @SinceKotlin("2.0"): Read and Reference succeed at 1.9, Write is rejected.
    assert!(
        member_property_for_use(
            &ctx,
            api_ty,
            "split",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_some()
    );
    assert!(
        member_property_for_use(
            &ctx,
            api_ty,
            "split",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Reference,
        )
        .is_some()
    );
    assert!(
        member_property_for_use(
            &ctx,
            api_ty,
            "split",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Write,
        )
        .is_none()
    );

    // API-gated overriding property shadows base rather than falling back to BaseApi.evolved.
    assert!(
        member_property_for_use(
            &ctx,
            sub_ty,
            "evolved",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );
}

#[test]
fn member_property_for_use_resolves_kotlin_enum_constants_local_class_and_hidden_fallback() {
    let (mut db, sf) = TestDb::single_kotlin(
        "enum class Color { RED, GREEN }\n\
         class Secret {\n\
             private val secretVal: Int = 7\n\
         }\n\
         fun caller() {\n\
             class LocalBox { val code: String = \"ok\" }\n\
         }\n",
    );
    add_kotlin_stdlib_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 2, 0);

    let color_id = resolve_class(ctx.db, "", "Color");
    let color_ty = applied_ty(ctx.db, color_id, &[], Nullability::NotNull);
    let secret_id = resolve_class(ctx.db, "", "Secret");
    let secret_ty = applied_ty(ctx.db, secret_id, &[], Nullability::NotNull);
    let int_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "Int"),
        &[],
        Nullability::NotNull,
    );
    let str_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "kotlin", "String"),
        &[],
        Nullability::NotNull,
    );

    // Enum constant is visible under StaticOnly and Any, hidden under InstanceOnly.
    let (_, red_ty) = member_property_for_use(
        &ctx,
        color_ty,
        "RED",
        FieldScope::StaticOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Color.RED");
    assert_eq!(red_ty, color_ty);
    assert!(
        member_property_for_use(
            &ctx,
            color_ty,
            "RED",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );

    // Private property still returns as hidden fallback when no accessible member exists.
    let (sec_res, sec_ty) = member_property_for_use(
        &ctx,
        secret_ty,
        "secretVal",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("hidden fallback");
    assert!(matches!(sec_res, ResolvedName::Extension { receiver, .. } if receiver == secret_id));
    assert_eq!(sec_ty, int_ty);

    // Local class property resolution.
    let local_id = local_class_type_id(ctx.db, &ctx.bwsm.body, ctx.func, 0).expect("LocalBox");
    let local_ty = applied_ty(ctx.db, local_id, &[], Nullability::NotNull);
    let (local_res, local_prop_ty) = member_property_for_use(
        &ctx,
        local_ty,
        "code",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("LocalBox.code");
    assert!(matches!(local_res, ResolvedName::Extension { receiver, .. } if receiver == local_id));
    assert_eq!(local_prop_ty, str_ty);

    // Non-applied receivers yield None.
    assert!(
        member_property_for_use(
            &ctx,
            Type::new_error(ctx.db),
            "x",
            FieldScope::Any,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );
    assert!(
        member_property_for_use(
            &ctx,
            prim_ty(ctx.db, PrimitiveType::Int),
            "x",
            FieldScope::Any,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );
    assert!(
        member_property_for_use(
            &ctx,
            fn_ty(ctx.db, None, &[], int_ty, false),
            "x",
            FieldScope::Any,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );
}

// ── Java fields, static vs instance, wildcards, and hiding ─────────────────

#[test]
fn member_property_for_use_resolves_java_instance_static_generic_wildcard_and_hidden_fields() {
    let (mut db, sf) = TestDb::single_java(
        "class Parent {\n\
             public String name;\n\
         }\n\
         class Child extends Parent {\n\
             private int name;\n\
         }\n\
         class Holder<T extends Number> {\n\
             public T value;\n\
             public static final int LIMIT = 10;\n\
         }\n\
         class Use { void m() {} }\n",
    );
    add_java_lang_stubs(&mut db);
    db.seal_workspace();
    let ctx = context_for(db.db(), sf, 3, 0);

    let child_id = resolve_class(ctx.db, "", "Child");
    let holder_id = resolve_class(ctx.db, "", "Holder");
    let integer_ty = applied_ty(
        ctx.db,
        resolve_class(ctx.db, "java.lang", "Integer"),
        &[],
        Nullability::Unknown,
    );
    let number_id = resolve_class(ctx.db, "java.lang", "Number");
    let int_prim = prim_ty(ctx.db, PrimitiveType::Int);

    // Java JLS 8.3: Child's private `int name` hides Parent's public `String name`.
    let child_ty = applied_ty(ctx.db, child_id, &[], Nullability::NotNull);
    let (child_res, child_field_ty) = member_property_for_use(
        &ctx,
        child_ty,
        "name",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Child.name");
    assert!(matches!(child_res, ResolvedName::Extension { receiver, .. } if receiver == child_id));
    assert_eq!(child_field_ty, int_prim);

    // Generic instance field `Holder<Integer>.value` -> `Integer`.
    let holder_int = applied_ty(
        ctx.db,
        holder_id,
        &[TypeArg::Invariant(integer_ty)],
        Nullability::NotNull,
    );
    let (_, val_ty) = member_property_for_use(
        &ctx,
        holder_int,
        "value",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Holder<Integer>.value");
    assert_eq!(val_ty, integer_ty);
    assert!(
        member_property_for_use(
            &ctx,
            holder_int,
            "value",
            FieldScope::StaticOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );

    // Static field `Holder.LIMIT`: visible under StaticOnly and Any, hidden under InstanceOnly.
    let (_, limit_ty) = member_property_for_use(
        &ctx,
        holder_int,
        "LIMIT",
        FieldScope::StaticOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Holder.LIMIT");
    assert_eq!(limit_ty, int_prim);
    assert!(
        member_property_for_use(
            &ctx,
            holder_int,
            "LIMIT",
            FieldScope::InstanceOnly,
            KotlinApiUseSite::Read,
        )
        .is_none()
    );

    // Wildcard receiver `Holder<?>.value` projects to upper bound `Number`.
    let holder_star = applied_ty(ctx.db, holder_id, &[TypeArg::Star], Nullability::NotNull);
    let (_, star_ty) = member_property_for_use(
        &ctx,
        holder_star,
        "value",
        FieldScope::InstanceOnly,
        KotlinApiUseSite::Read,
    )
    .expect("Holder<?>.value");
    assert!(
        matches!(star_ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == number_id),
        "expected Number from wildcard capture, got {star_ty:?}",
    );
}
