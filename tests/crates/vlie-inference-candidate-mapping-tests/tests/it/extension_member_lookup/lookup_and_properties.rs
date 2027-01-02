// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `extension_functions_of` and `member_property`.

use vlie_core::KotlinVersion;
use vlie_declaration_types::FieldScope;
use vlie_inference_candidate_mapping::extension_member_lookup::{
    extension_functions_of, member_property,
};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, array_ty, context_for, fn_ty,
    member_index_named, member_indices_named, prim_ty, resolve_class,
};

use super::set_kotlin_version;

#[test]
fn extension_functions_of_returns_direct_member_extension_on_non_generic_owner() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Host {\n\
             fun String.trimTag(): String = this\n\
             fun trimTag(): String = \"\"\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "Host");
    let indices = member_indices_named(d, host, "trimTag");
    assert_eq!(indices.len(), 2);
    let ctx = context_for(d, sf, 1, 0);
    let host_ty = applied_ty(d, host, &[], Nullability::NotNull);

    let found = extension_functions_of(&ctx, host_ty, "trimTag", &|_| true);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].name,
        ResolvedName::Member {
            owner: host,
            member_index: indices[0],
        }
    );
    assert!(!found[0].is_dispatched());
}

#[test]
fn extension_functions_of_sets_dispatch_receiver_for_generic_owner() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class GenericHost<T> {\n\
             fun T.wrap(): T = this\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let host = resolve_class(d, "p", "GenericHost");
    let string_tid = resolve_class(d, "kotlin", "String");
    let wrap_idx = member_index_named(d, host, "wrap");
    let ctx = context_for(d, sf, 1, 0);
    let string_ty = applied_ty(d, string_tid, &[], Nullability::NotNull);
    let host_ty = applied_ty(
        d,
        host,
        &[TypeArg::Invariant(string_ty)],
        Nullability::NotNull,
    );

    let found = extension_functions_of(&ctx, host_ty, "wrap", &|_| true);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0].name,
        ResolvedName::Member {
            owner: host,
            member_index: wrap_idx,
        }
    );
    assert!(found[0].is_dispatched());
    assert_eq!(found[0].dispatch_type(), Some(host_ty));
}

#[test]
fn extension_functions_of_stops_at_first_class_with_accepted_extension() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Base {\n\
             fun Int.convert(): String = \"\"\n\
         }\n\
         class Sub : Base() {\n\
             fun String.convert(): String = this\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let base = resolve_class(d, "p", "Base");
    let sub = resolve_class(d, "p", "Sub");
    let base_idx = member_index_named(d, base, "convert");
    let sub_idx = member_index_named(d, sub, "convert");
    let ctx = context_for(d, sf, 2, 0);
    let sub_ty = applied_ty(d, sub, &[], Nullability::NotNull);

    let all_first = extension_functions_of(&ctx, sub_ty, "convert", &|_| true);
    assert_eq!(all_first.len(), 1);
    assert_eq!(
        all_first[0].name,
        ResolvedName::Member {
            owner: sub,
            member_index: sub_idx,
        }
    );

    let fallback = extension_functions_of(
        &ctx,
        sub_ty,
        "convert",
        &|reached| matches!(reached.name, ResolvedName::Member { owner, .. } if owner == base),
    );
    assert_eq!(fallback.len(), 1);
    assert_eq!(
        fallback[0].name,
        ResolvedName::Member {
            owner: base,
            member_index: base_idx,
        }
    );
}

#[test]
fn extension_functions_of_returns_all_accepted_overloads_on_same_class() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Multi {\n\
             fun Int.emit(): Int = 1\n\
             fun String.emit(): Int = 2\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let multi = resolve_class(d, "p", "Multi");
    let emit_indices = member_indices_named(d, multi, "emit");
    assert_eq!(emit_indices.len(), 2);
    let ctx = context_for(d, sf, 1, 0);
    let multi_ty = applied_ty(d, multi, &[], Nullability::NotNull);

    let found = extension_functions_of(&ctx, multi_ty, "emit", &|_| true);
    assert_eq!(found.len(), 2);
    assert_eq!(
        found[0].name,
        ResolvedName::Member {
            owner: multi,
            member_index: emit_indices[0],
        }
    );
    assert_eq!(
        found[1].name,
        ResolvedName::Member {
            owner: multi,
            member_index: emit_indices[1],
        }
    );
}

#[test]
fn extension_functions_of_filters_private_and_unavailable_members() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    set_kotlin_version(&mut db, KotlinVersion::V2_0);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Guarded {\n\
             private fun String.privExt(): Int = 1\n\
             @SinceKotlin(\"2.5\")\n\
             fun String.futureExt(): Int = 2\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let guarded = resolve_class(d, "p", "Guarded");
    let ctx = context_for(d, sf, 1, 0);
    let guarded_ty = applied_ty(d, guarded, &[], Nullability::NotNull);

    assert!(extension_functions_of(&ctx, guarded_ty, "privExt", &|_| true).is_empty());
    assert!(extension_functions_of(&ctx, guarded_ty, "futureExt", &|_| true).is_empty());
    assert!(extension_functions_of(&ctx, guarded_ty, "missing", &|_| true).is_empty());
}

#[test]
fn extension_functions_of_handles_non_class_receivers_safely() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ctx = context_for(d, sf, 0, 0);
    let int_prim = prim_ty(d, PrimitiveType::Int);
    let err_ty = Type::new_error(d);
    let arr = array_ty(d, int_prim);
    let func = fn_ty(d, None, &[int_prim], int_prim, false);

    assert!(extension_functions_of(&ctx, int_prim, "ext", &|_| true).is_empty());
    assert!(extension_functions_of(&ctx, err_ty, "ext", &|_| true).is_empty());
    assert!(extension_functions_of(&ctx, arr, "ext", &|_| true).is_empty());
    assert!(extension_functions_of(&ctx, func, "ext", &|_| true).is_empty());
}

#[test]
fn extension_functions_of_searches_intersection_components_in_order() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         interface First {\n\
             fun Int.go(): Int = 1\n\
         }\n\
         interface Second {\n\
             fun String.go(): Int = 2\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let first = resolve_class(d, "p", "First");
    let second = resolve_class(d, "p", "Second");
    let first_go = member_index_named(d, first, "go");
    let second_go = member_index_named(d, second, "go");
    let ctx = context_for(d, sf, 2, 0);
    let inter = Type::new(
        d,
        TypeKind::Intersection(Box::new([
            applied_ty(d, first, &[], Nullability::NotNull),
            applied_ty(d, second, &[], Nullability::NotNull),
        ])),
        Nullability::NotNull,
    );

    let first_pick = extension_functions_of(&ctx, inter, "go", &|_| true);
    assert_eq!(first_pick.len(), 1);
    assert_eq!(
        first_pick[0].name,
        ResolvedName::Member {
            owner: first,
            member_index: first_go,
        }
    );

    let second_pick = extension_functions_of(
        &ctx,
        inter,
        "go",
        &|r| matches!(r.name, ResolvedName::Member { owner, .. } if owner == second),
    );
    assert_eq!(second_pick.len(), 1);
    assert_eq!(
        second_pick[0].name,
        ResolvedName::Member {
            owner: second,
            member_index: second_go,
        }
    );
}

#[test]
fn member_property_finds_declared_and_inherited_generic_kotlin_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         open class Box<T> {\n\
             val payload: T = null!!\n\
         }\n\
         class StringBox : Box<String>() {\n\
             var count: Int = 0\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let box_tid = resolve_class(d, "p", "Box");
    let str_box = resolve_class(d, "p", "StringBox");
    let string_tid = resolve_class(d, "kotlin", "String");
    let int_tid = resolve_class(d, "kotlin", "Int");
    let payload_idx = member_index_named(d, box_tid, "payload");
    let count_idx = member_index_named(d, str_box, "count");
    let ctx = context_for(d, sf, 2, 0);
    let str_box_ty = applied_ty(d, str_box, &[], Nullability::NotNull);

    let (count_name, count_ty) =
        member_property(&ctx, str_box_ty, "count", FieldScope::InstanceOnly)
            .expect("expected own property `count`");
    assert_eq!(
        count_name,
        ResolvedName::Extension {
            receiver: str_box,
            member_index: count_idx,
        }
    );
    assert_eq!(count_ty, applied_ty(d, int_tid, &[], Nullability::NotNull));

    let (payload_name, payload_ty) =
        member_property(&ctx, str_box_ty, "payload", FieldScope::InstanceOnly)
            .expect("expected inherited property `payload`");
    assert_eq!(
        payload_name,
        ResolvedName::Extension {
            receiver: box_tid,
            member_index: payload_idx,
        }
    );
    assert_eq!(
        payload_ty,
        applied_ty(d, string_tid, &[], Nullability::NotNull)
    );

    assert!(member_property(&ctx, str_box_ty, "missing", FieldScope::InstanceOnly).is_none());
}

#[test]
fn member_property_respects_field_scope_for_java_static_and_instance_fields() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class JFields {\n\
             public static int SHARED = 1;\n\
             public String label = \"a\";\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let jfields = resolve_class(d, "p", "JFields");
    let shared_idx = member_index_named(d, jfields, "SHARED");
    let label_idx = member_index_named(d, jfields, "label");
    let ctx = context_for(d, sf, 0, 0);
    let recv = applied_ty(d, jfields, &[], Nullability::NotNull);

    assert!(member_property(&ctx, recv, "SHARED", FieldScope::InstanceOnly).is_none());
    let (static_name, _) = member_property(&ctx, recv, "SHARED", FieldScope::StaticOnly)
        .expect("static field in StaticOnly");
    assert_eq!(
        static_name,
        ResolvedName::Extension {
            receiver: jfields,
            member_index: shared_idx,
        }
    );
    assert!(member_property(&ctx, recv, "SHARED", FieldScope::Any).is_some());

    assert!(member_property(&ctx, recv, "label", FieldScope::StaticOnly).is_none());
    let (inst_name, _) = member_property(&ctx, recv, "label", FieldScope::InstanceOnly)
        .expect("instance field in InstanceOnly");
    assert_eq!(
        inst_name,
        ResolvedName::Extension {
            receiver: jfields,
            member_index: label_idx,
        }
    );
}

#[test]
fn member_property_respects_since_kotlin_read_availability_and_non_class_receivers() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    set_kotlin_version(&mut db, KotlinVersion::V2_0);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Api {\n\
             @SinceKotlin(\"2.5\")\n\
             val futureProp: Int = 1\n\
             val nowProp: Int = 2\n\
         }\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    let d = db.db();
    let api = resolve_class(d, "p", "Api");
    let ctx = context_for(d, sf, 1, 0);
    let api_ty = applied_ty(d, api, &[], Nullability::NotNull);

    assert!(member_property(&ctx, api_ty, "futureProp", FieldScope::InstanceOnly).is_none());
    assert!(member_property(&ctx, api_ty, "nowProp", FieldScope::InstanceOnly).is_some());
    assert!(
        member_property(
            &ctx,
            prim_ty(d, PrimitiveType::Int),
            "nowProp",
            FieldScope::InstanceOnly
        )
        .is_none()
    );
    assert!(
        member_property(
            &ctx,
            Type::new_error(d),
            "nowProp",
            FieldScope::InstanceOnly
        )
        .is_none()
    );
    drop(ctx);

    set_kotlin_version(&mut db, KotlinVersion::V2_5);
    let d = db.db();
    let api = resolve_class(d, "p", "Api");
    let ctx = context_for(d, sf, 1, 0);
    let api_ty = applied_ty(d, api, &[], Nullability::NotNull);
    assert!(member_property(&ctx, api_ty, "futureProp", FieldScope::InstanceOnly).is_some());
}
