// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`vlie_inference_overload_applicability::member_type_lookup`].

use vlie_declaration_index::{source_facade, source_method_type_param_owner};
use vlie_declaration_types::{ItemLoc, SYNTHETIC_ENUM_ENTRIES_INDEX};
use vlie_hir_queries::{anonymous_class_type_id, local_class_type_id, local_or_anon_members};
use vlie_inference_overload_applicability::member_type_lookup::member_type_from_index;
use vlie_item_tree::MemberItem;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, TypeArg, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, member_index_named, resolve_class,
};

fn assert_resolved_applied<'db>(db: &'db TestDb, ty: InferTy<'db>, expected_base: TypeId<'db>) {
    match ty {
        InferTy::Resolved(resolved) => match resolved.kind(db.db()) {
            TypeKind::Applied { base, .. } => assert_eq!(*base, expected_base),
            other => panic!("expected Applied({expected_base:?}), got {other:?}"),
        },
        other => panic!("expected InferTy::Resolved, got {other:?}"),
    }
}

fn assert_resolved_error<'db>(db: &'db TestDb, ty: InferTy<'db>) {
    match ty {
        InferTy::Resolved(resolved) => {
            assert!(
                matches!(resolved.kind(db.db()), TypeKind::Error),
                "expected TypeKind::Error, got {:?}",
                resolved.kind(db.db())
            );
        }
        other => panic!("expected InferTy::Resolved(Error), got {other:?}"),
    }
}

#[test]
fn java_method_return_and_method_type_param_shadowing_class_param() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package demo;\n\
         public class Box<T> {\n\
             public int count() { return 0; }\n\
             public void reset() {}\n\
             public String label() { return null; }\n\
             public T fromClass() { return null; }\n\
             public <T> T shadowed() { return null; }\n\
         }\n",
    );
    db.seal_workspace();

    let box_id = resolve_class(db.db(), "demo", "Box");
    let string_id = resolve_class(db.db(), "java.lang", "String");
    let count_idx = member_index_named(db.db(), box_id, "count");
    let reset_idx = member_index_named(db.db(), box_id, "reset");
    let label_idx = member_index_named(db.db(), box_id, "label");
    let from_class_idx = member_index_named(db.db(), box_id, "fromClass");
    let shadowed_idx = member_index_named(db.db(), box_id, "shadowed");

    let ctx = context_for(db.db(), sf, 0, count_idx);

    match member_type_from_index(&ctx, box_id, count_idx) {
        InferTy::Resolved(ty) => {
            assert_eq!(ty.kind(db.db()), &TypeKind::Primitive(PrimitiveType::Int));
        }
        other => panic!("expected primitive int, got {other:?}"),
    }

    match member_type_from_index(&ctx, box_id, reset_idx) {
        InferTy::Resolved(ty) => assert_eq!(ty.kind(db.db()), &TypeKind::Unit),
        other => panic!("expected void/Unit, got {other:?}"),
    }

    assert_resolved_applied(
        &db,
        member_type_from_index(&ctx, box_id, label_idx),
        string_id,
    );

    match member_type_from_index(&ctx, box_id, from_class_idx) {
        InferTy::Resolved(ty) => assert_eq!(
            ty.kind(db.db()),
            &TypeKind::TypeParam {
                owner: box_id,
                index: 0,
            }
        ),
        other => panic!("expected class TypeParam, got {other:?}"),
    }

    let shadowed_owner = source_method_type_param_owner(
        db.db(),
        sf.file_id(db.db()),
        &ItemLoc::top_level(0),
        shadowed_idx,
        "shadowed",
    );
    assert_ne!(shadowed_owner, box_id);
    match member_type_from_index(&ctx, box_id, shadowed_idx) {
        InferTy::Resolved(ty) => assert_eq!(
            ty.kind(db.db()),
            &TypeKind::TypeParam {
                owner: shadowed_owner,
                index: 0,
            }
        ),
        other => panic!("expected method TypeParam shadowing class param, got {other:?}"),
    }
}

#[test]
fn kotlin_method_return_shadows_class_type_param() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Holder<T> {\n\
             fun ownParam(): T = null!!\n\
             fun <T> methodParam(): T = null!!\n\
             fun nothingBack() {}\n\
         }\n",
    );
    db.seal_workspace();

    let holder_id = resolve_class(db.db(), "demo", "Holder");
    let own_idx = member_index_named(db.db(), holder_id, "ownParam");
    let method_idx = member_index_named(db.db(), holder_id, "methodParam");
    let unit_idx = member_index_named(db.db(), holder_id, "nothingBack");

    let ctx = context_for(db.db(), sf, 0, own_idx);

    match member_type_from_index(&ctx, holder_id, own_idx) {
        InferTy::Resolved(ty) => assert_eq!(
            ty.kind(db.db()),
            &TypeKind::TypeParam {
                owner: holder_id,
                index: 0,
            }
        ),
        other => panic!("expected class TypeParam, got {other:?}"),
    }

    let method_owner = source_method_type_param_owner(
        db.db(),
        sf.file_id(db.db()),
        &ItemLoc::top_level(0),
        method_idx,
        "methodParam",
    );
    match member_type_from_index(&ctx, holder_id, method_idx) {
        InferTy::Resolved(ty) => assert_eq!(
            ty.kind(db.db()),
            &TypeKind::TypeParam {
                owner: method_owner,
                index: 0,
            }
        ),
        other => panic!("expected shadowed method TypeParam, got {other:?}"),
    }

    let kt_unit = resolve_class(db.db(), "kotlin", "Unit");
    match member_type_from_index(&ctx, holder_id, unit_idx) {
        InferTy::Resolved(ty) => assert!(
            matches!(ty.kind(db.db()), TypeKind::Unit)
                || matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == kt_unit),
            "expected Unit return, got {:?}",
            ty.kind(db.db())
        ),
        other => panic!("expected resolved Unit, got {other:?}"),
    }
}

#[test]
fn java_source_fields_resolve_primitives_classes_and_type_params() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package demo;\n\
         import java.util.List;\n\
         public class Record<E> {\n\
             public int count;\n\
             public String name;\n\
             public List<String> tags;\n\
             public E element;\n\
             public void host() {}\n\
         }\n",
    );
    db.seal_workspace();

    let rec_id = resolve_class(db.db(), "demo", "Record");
    let string_id = resolve_class(db.db(), "java.lang", "String");
    let list_id = resolve_class(db.db(), "java.util", "List");

    let count_idx = member_index_named(db.db(), rec_id, "count");
    let name_idx = member_index_named(db.db(), rec_id, "name");
    let tags_idx = member_index_named(db.db(), rec_id, "tags");
    let elem_idx = member_index_named(db.db(), rec_id, "element");
    let host_idx = member_index_named(db.db(), rec_id, "host");

    let ctx = context_for(db.db(), sf, 0, host_idx);

    match member_type_from_index(&ctx, rec_id, count_idx) {
        InferTy::Resolved(ty) => {
            assert_eq!(ty.kind(db.db()), &TypeKind::Primitive(PrimitiveType::Int));
        }
        other => panic!("expected int field, got {other:?}"),
    }

    assert_resolved_applied(
        &db,
        member_type_from_index(&ctx, rec_id, name_idx),
        string_id,
    );

    match member_type_from_index(&ctx, rec_id, tags_idx) {
        InferTy::Resolved(ty) => match ty.kind(db.db()) {
            TypeKind::Applied { base, args, .. } => {
                assert_eq!(*base, list_id);
                assert_eq!(args.len(), 1);
                match &args[0] {
                    TypeArg::Invariant(arg) => match arg.kind(db.db()) {
                        TypeKind::Applied { base, .. } => assert_eq!(*base, string_id),
                        other => panic!("expected String arg, got {other:?}"),
                    },
                    other => panic!("expected invariant arg, got {other:?}"),
                }
            }
            other => panic!("expected List<String>, got {other:?}"),
        },
        other => panic!("expected resolved field, got {other:?}"),
    }

    match member_type_from_index(&ctx, rec_id, elem_idx) {
        InferTy::Resolved(ty) => assert_eq!(
            ty.kind(db.db()),
            &TypeKind::TypeParam {
                owner: rec_id,
                index: 0,
            }
        ),
        other => panic!("expected class TypeParam field, got {other:?}"),
    }
}

#[test]
fn kotlin_class_properties_cover_explicit_nullable_type_param_and_inferred() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Model<T> {\n\
             val title: String = \"ok\"\n\
             var maybeCount: Int? = null\n\
             val payload: T = null!!\n\
             val inferred = 42\n\
             fun host() {}\n\
         }\n",
    );
    db.seal_workspace();

    let model_id = resolve_class(db.db(), "demo", "Model");
    let string_id = resolve_class(db.db(), "kotlin", "String");
    let int_id = resolve_class(db.db(), "kotlin", "Int");

    let title_idx = member_index_named(db.db(), model_id, "title");
    let count_idx = member_index_named(db.db(), model_id, "maybeCount");
    let payload_idx = member_index_named(db.db(), model_id, "payload");
    let inferred_idx = member_index_named(db.db(), model_id, "inferred");
    let host_idx = member_index_named(db.db(), model_id, "host");

    let ctx = context_for(db.db(), sf, 0, host_idx);

    match member_type_from_index(&ctx, model_id, title_idx) {
        InferTy::Resolved(ty) => {
            assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
            assert_resolved_applied(&db, InferTy::Resolved(ty), string_id);
        }
        other => panic!("expected String property, got {other:?}"),
    }

    match member_type_from_index(&ctx, model_id, count_idx) {
        InferTy::Resolved(ty) => {
            assert_eq!(ty.nullability(db.db()), Nullability::Nullable);
            assert_resolved_applied(&db, InferTy::Resolved(ty), int_id);
        }
        other => panic!("expected Int? property, got {other:?}"),
    }

    match member_type_from_index(&ctx, model_id, payload_idx) {
        InferTy::Resolved(ty) => assert_eq!(
            ty.kind(db.db()),
            &TypeKind::TypeParam {
                owner: model_id,
                index: 0,
            }
        ),
        other => panic!("expected T property, got {other:?}"),
    }

    // Without BodyInferenceProvider linked in this unit crate, omitted property
    // inference safely falls back to Error without panicking.
    assert_resolved_error(&db, member_type_from_index(&ctx, model_id, inferred_idx));
}

#[test]
fn kotlin_file_facade_top_level_properties_functions_and_invalid_items() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         class Marker\n\
         val greeting: String = \"hi\"\n\
         val omitted = 123\n\
         fun compute(): Int = 1\n\
         fun sideEffect() {}\n",
    );
    db.seal_workspace();

    let facade_id = source_facade(db.db(), sf).expect("expected Kotlin file facade");
    let string_id = resolve_class(db.db(), "kotlin", "String");
    let int_id = resolve_class(db.db(), "kotlin", "Int");
    let kt_unit = resolve_class(db.db(), "kotlin", "Unit");

    let ctx = context_for(db.db(), sf, 4, 0);

    // Item 0 is `class Marker` (not a property or function) -> Error.
    assert_resolved_error(&db, member_type_from_index(&ctx, facade_id, 0));
    // Item 1 is `val greeting: String`.
    assert_resolved_applied(&db, member_type_from_index(&ctx, facade_id, 1), string_id);
    // Item 2 is `val omitted = 123` (inferred without BodyInferenceProvider -> Error).
    assert_resolved_error(&db, member_type_from_index(&ctx, facade_id, 2));
    // Item 3 is `fun compute(): Int`.
    assert_resolved_applied(&db, member_type_from_index(&ctx, facade_id, 3), int_id);
    // Item 4 is `fun sideEffect() {}` -> Unit.
    match member_type_from_index(&ctx, facade_id, 4) {
        InferTy::Resolved(ty) => assert!(
            matches!(ty.kind(db.db()), TypeKind::Unit)
                || matches!(ty.kind(db.db()), TypeKind::Applied { base, .. } if *base == kt_unit),
            "expected Unit for top-level function, got {:?}",
            ty.kind(db.db())
        ),
        other => panic!("expected resolved Unit, got {other:?}"),
    }
    // Out-of-bounds item index on facade -> Error.
    assert_resolved_error(&db, member_type_from_index(&ctx, facade_id, 99));
}

#[test]
fn enum_constant_and_synthetic_enum_entries_index_resolution() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_kotlin(
        "package kotlin.enums\n\
         interface EnumEntries<E> : kotlin.Any\n",
    );
    let (java_sf, _) = db.add_java(
        "package demo;\n\
         public enum Color {\n\
             RED,\n\
             GREEN;\n\
             public void use() {}\n\
         }\n\
         public class Plain {\n\
             public void use() {}\n\
         }\n",
    );
    let (kt_sf, _) = db.add_kotlin(
        "package demo\n\
         enum class Direction { NORTH, SOUTH }\n\
         fun host() {}\n",
    );
    db.seal_workspace();

    let color_id = resolve_class(db.db(), "demo", "Color");
    let plain_id = resolve_class(db.db(), "demo", "Plain");
    let dir_id = resolve_class(db.db(), "demo", "Direction");
    let entries_id = resolve_class(db.db(), "kotlin.enums", "EnumEntries");

    let red_idx = member_index_named(db.db(), color_id, "RED");
    let use_idx = member_index_named(db.db(), color_id, "use");
    let java_ctx = context_for(db.db(), java_sf, 0, use_idx);

    match member_type_from_index(&java_ctx, color_id, red_idx) {
        InferTy::Resolved(ty) => {
            assert_eq!(ty.nullability(db.db()), Nullability::NotNull);
            assert_resolved_applied(&db, InferTy::Resolved(ty), color_id);
        }
        other => panic!("expected enum constant Color, got {other:?}"),
    }

    let kt_ctx = context_for(db.db(), kt_sf, 1, 0);
    let north_idx = member_index_named(db.db(), dir_id, "NORTH");
    assert_resolved_applied(
        &db,
        member_type_from_index(&kt_ctx, dir_id, north_idx),
        dir_id,
    );

    // Synthetic enum entries index resolves EnumEntries<Direction> on enum class.
    match member_type_from_index(&kt_ctx, dir_id, SYNTHETIC_ENUM_ENTRIES_INDEX) {
        InferTy::Resolved(ty) => match ty.kind(db.db()) {
            TypeKind::Applied { base, args, .. } => {
                assert_eq!(*base, entries_id);
                assert_eq!(args.len(), 1);
                match &args[0] {
                    TypeArg::Invariant(arg) => match arg.kind(db.db()) {
                        TypeKind::Applied { base, .. } => assert_eq!(*base, dir_id),
                        other => panic!("expected Direction arg, got {other:?}"),
                    },
                    other => panic!("expected invariant arg, got {other:?}"),
                }
            }
            other => panic!("expected EnumEntries<Direction>, got {other:?}"),
        },
        other => panic!("expected resolved synthetic enum entries, got {other:?}"),
    }

    // Synthetic enum entries index on a non-enum class returns Error.
    assert_resolved_error(
        &db,
        member_type_from_index(&kt_ctx, plain_id, SYNTHETIC_ENUM_ENTRIES_INDEX),
    );
}

#[test]
fn local_and_anonymous_class_members_resolve_fields_methods_and_oob() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package demo;\n\
         public class Host {\n\
             public void run() {\n\
                 class Local {\n\
                     String label;\n\
                     int count() { return 1; }\n\
                 }\n\
                 Object anon = new Object() {\n\
                     int code = 7;\n\
                     String tag() { return \"a\"; }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let host_id = resolve_class(db.db(), "demo", "Host");
    let string_id = resolve_class(db.db(), "java.lang", "String");
    let run_idx = member_index_named(db.db(), host_id, "run");
    let ctx = context_for(db.db(), sf, 0, run_idx);

    let local_id =
        local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0).expect("expected local class");
    let local_members = local_or_anon_members(db.db(), local_id).expect("local members");
    let label_idx = local_members
        .iter()
        .position(|m| matches!(m, MemberItem::Field(f) if f.name.as_str() == "label"))
        .expect("label field") as u32;
    let count_idx = local_members
        .iter()
        .position(|m| matches!(m, MemberItem::Method(m) if m.name.as_str() == "count"))
        .expect("count method") as u32;

    assert_resolved_applied(
        &db,
        member_type_from_index(&ctx, local_id, label_idx),
        string_id,
    );
    match member_type_from_index(&ctx, local_id, count_idx) {
        InferTy::Resolved(ty) => {
            assert_eq!(ty.kind(db.db()), &TypeKind::Primitive(PrimitiveType::Int));
        }
        other => panic!("expected int method return, got {other:?}"),
    }
    assert_resolved_error(&db, member_type_from_index(&ctx, local_id, 99));

    let anon_id = anonymous_class_type_id(db.db(), ctx.func, 0);
    let anon_members = local_or_anon_members(db.db(), anon_id).expect("anon members");
    let code_idx = anon_members
        .iter()
        .position(|m| matches!(m, MemberItem::Field(f) if f.name.as_str() == "code"))
        .expect("code field") as u32;
    let tag_idx = anon_members
        .iter()
        .position(|m| matches!(m, MemberItem::Method(m) if m.name.as_str() == "tag"))
        .expect("tag method") as u32;

    match member_type_from_index(&ctx, anon_id, code_idx) {
        InferTy::Resolved(ty) => {
            assert_eq!(ty.kind(db.db()), &TypeKind::Primitive(PrimitiveType::Int));
        }
        other => panic!("expected int anon field, got {other:?}"),
    }
    assert_resolved_applied(
        &db,
        member_type_from_index(&ctx, anon_id, tag_idx),
        string_id,
    );
}

#[test]
fn out_of_bounds_constructor_and_error_owner_return_error_type() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    let (sf, _) = db.add_java(
        "package demo;\n\
         public class Sample {\n\
             public Sample() {}\n\
             public void run() {}\n\
         }\n",
    );
    db.seal_workspace();

    let sample_id = resolve_class(db.db(), "demo", "Sample");
    let ctor_idx = member_index_named(db.db(), sample_id, "<init>");
    let run_idx = member_index_named(db.db(), sample_id, "run");
    let ctx = context_for(db.db(), sf, 0, run_idx);

    assert_resolved_error(&db, member_type_from_index(&ctx, sample_id, 500));
    assert_resolved_error(&db, member_type_from_index(&ctx, sample_id, ctor_idx));

    let ghost_id = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("missing", &["Ghost"]),
    );
    assert_resolved_error(&db, member_type_from_index(&ctx, ghost_id, 0));
}

#[test]
fn cross_file_member_types_resolve_against_declaring_file_imports() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);

    db.add_java(
        "package alpha;\n\
         public class Secret {}\n",
    );
    db.add_java(
        "package beta;\n\
         import alpha.Secret;\n\
         public class JavaHolder {\n\
             public Secret field;\n\
             public Secret read() { return field; }\n\
         }\n",
    );
    let (kt_holder_sf, _) = db.add_kotlin(
        "package beta\n\
         import alpha.Secret\n\
         class KtHolder {\n\
             val prop: Secret = null!!\n\
         }\n\
         val topSecret: Secret = null!!\n",
    );
    let (java_caller_sf, _) = db.add_java(
        "package gamma;\n\
         public class JavaCaller {\n\
             public void call() {}\n\
         }\n",
    );
    let (kt_caller_sf, _) = db.add_kotlin(
        "package gamma\n\
         fun ktCall() {}\n",
    );
    db.seal_workspace();

    let secret_id = resolve_class(db.db(), "alpha", "Secret");
    let java_holder_id = resolve_class(db.db(), "beta", "JavaHolder");
    let kt_holder_id = resolve_class(db.db(), "beta", "KtHolder");
    let kt_facade_id = source_facade(db.db(), kt_holder_sf).expect("Kotlin facade");
    let java_caller_id = resolve_class(db.db(), "gamma", "JavaCaller");

    let field_idx = member_index_named(db.db(), java_holder_id, "field");
    let read_idx = member_index_named(db.db(), java_holder_id, "read");
    let prop_idx = member_index_named(db.db(), kt_holder_id, "prop");
    let call_idx = member_index_named(db.db(), java_caller_id, "call");

    // Java caller in package gamma has no import of alpha.Secret.
    let java_ctx = context_for(db.db(), java_caller_sf, 0, call_idx);
    assert_resolved_applied(
        &db,
        member_type_from_index(&java_ctx, java_holder_id, field_idx),
        secret_id,
    );
    assert_resolved_applied(
        &db,
        member_type_from_index(&java_ctx, java_holder_id, read_idx),
        secret_id,
    );

    // Kotlin caller in package gamma has no import of alpha.Secret.
    let kt_ctx = context_for(db.db(), kt_caller_sf, 0, 0);
    assert_resolved_applied(
        &db,
        member_type_from_index(&kt_ctx, kt_holder_id, prop_idx),
        secret_id,
    );
    // Item 1 in kt_holder_sf is `val topSecret: Secret`.
    assert_resolved_applied(
        &db,
        member_type_from_index(&kt_ctx, kt_facade_id, 1),
        secret_id,
    );
}
