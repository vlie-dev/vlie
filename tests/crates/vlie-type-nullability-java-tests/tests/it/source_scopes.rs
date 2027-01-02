// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for `java_null_marked` and Java source scope-level
//! nullability defaults (`module-info.java`, `package-info.java`, enclosing
//! classes, members, parameters, custom JSR-305 qualifiers, bytecode class
//! files, and `TYPE_USE` annotation classification).

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::{FileId, Language};
use vlie_declaration_index::{
    ClassViewKey, class_item_for_fqn, classpath_type_id_from, declarations_in,
    declared_nested_type_id_in, resolve_type_id_in_view,
};
use vlie_item_tree::{ClassItem, MemberItem, TypeRef};
use vlie_name_resolution::file_import_map;
use vlie_salsa::{
    BodyOwner, Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FqName,
    KotlincOptions, SourceFile, TestDb, TypeId,
};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_ANNOTATION, ACC_INTERFACE, ACC_PUBLIC, ACC_STATIC, ACC_SUPER, AnnSpec,
    AnnValue, ClassFileBuilder, ClassSpec, InnerClassSpec, MethodSpec, install_memory_classpath,
};
use vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind, WarningEnhancementOrigin};
use vlie_type_nullability_java::{
    NullabilityScope, enhance_java_field_type, enhance_java_member_signature, java_null_marked,
};
use vlie_type_views::kotlin_view::array_element;
use vlie_type_views::platform_reading::canonicalize_type_in_view;

// ── Shared Java stubs & helpers ──────────────────────────────────────────────

fn add_java_files(fixture: &mut TestDb, files: &[(&str, &str)]) {
    for &(path, src) in files {
        fixture.add_file_at(path, src, Language::Java);
    }
}

fn add_core_java_stubs(fixture: &mut TestDb) {
    add_java_files(
        fixture,
        &[
            (
                "stubs/java/lang/Object.java",
                "package java.lang; public class Object {}",
            ),
            (
                "stubs/java/lang/String.java",
                "package java.lang; public final class String {}",
            ),
            (
                "stubs/java/lang/Integer.java",
                "package java.lang; public final class Integer {}",
            ),
            (
                "stubs/java/util/List.java",
                "package java.util; public interface List<E> {}",
            ),
            (
                "stubs/java/lang/annotation/ElementType.java",
                "package java.lang.annotation; public enum ElementType { \
                 TYPE, FIELD, METHOD, PARAMETER, CONSTRUCTOR, LOCAL_VARIABLE, \
                 ANNOTATION_TYPE, PACKAGE, TYPE_PARAMETER, TYPE_USE, MODULE, RECORD_COMPONENT }",
            ),
            (
                "stubs/java/lang/annotation/Target.java",
                "package java.lang.annotation; public @interface Target { ElementType[] value(); }",
            ),
        ],
    );
}

fn add_jspecify_stubs(fixture: &mut TestDb) {
    add_java_files(
        fixture,
        &[
            (
                "stubs/org/jspecify/annotations/NullMarked.java",
                "package org.jspecify.annotations; public @interface NullMarked {}",
            ),
            (
                "stubs/org/jspecify/annotations/NullUnmarked.java",
                "package org.jspecify.annotations; public @interface NullUnmarked {}",
            ),
            (
                "stubs/org/jspecify/annotations/Nullable.java",
                "package org.jspecify.annotations; \
                 import java.lang.annotation.*; \
                 @Target(ElementType.TYPE_USE) public @interface Nullable {}",
            ),
            (
                "stubs/org/jspecify/annotations/NonNull.java",
                "package org.jspecify.annotations; \
                 import java.lang.annotation.*; \
                 @Target(ElementType.TYPE_USE) public @interface NonNull {}",
            ),
            (
                "stubs/org/jspecify/nullness/NullMarked.java",
                "package org.jspecify.nullness; public @interface NullMarked {}",
            ),
            (
                "stubs/org/jspecify/nullness/NullUnmarked.java",
                "package org.jspecify.nullness; public @interface NullUnmarked {}",
            ),
        ],
    );
}

fn add_jsr305_and_migration_stubs(fixture: &mut TestDb) {
    add_java_files(
        fixture,
        &[
            (
                "stubs/javax/annotation/meta/When.java",
                "package javax.annotation.meta; public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER, BOGUS }",
            ),
            (
                "stubs/javax/annotation/meta/TypeQualifierNickname.java",
                "package javax.annotation.meta; public @interface TypeQualifierNickname {}",
            ),
            (
                "stubs/javax/annotation/meta/TypeQualifierDefault.java",
                "package javax.annotation.meta; \
                 import java.lang.annotation.ElementType; \
                 public @interface TypeQualifierDefault { ElementType[] value() default {}; }",
            ),
            (
                "stubs/javax/annotation/Nonnull.java",
                "package javax.annotation; import javax.annotation.meta.When; \
                 public @interface Nonnull { When when() default When.ALWAYS; }",
            ),
            (
                "stubs/javax/annotation/Nullable.java",
                "package javax.annotation; public @interface Nullable {}",
            ),
            (
                "stubs/javax/annotation/ParametersAreNonnullByDefault.java",
                "package javax.annotation; public @interface ParametersAreNonnullByDefault {}",
            ),
            (
                "stubs/javax/annotation/ParametersAreNullableByDefault.java",
                "package javax.annotation; public @interface ParametersAreNullableByDefault {}",
            ),
            (
                "stubs/kotlin/annotations/jvm/MigrationStatus.java",
                "package kotlin.annotations.jvm; public enum MigrationStatus { IGNORE, WARN, STRICT, BOGUS }",
            ),
            (
                "stubs/kotlin/annotations/jvm/UnderMigration.java",
                "package kotlin.annotations.jvm; public @interface UnderMigration { MigrationStatus status(); }",
            ),
        ],
    );
}

fn attach_kotlinc_options(fixture: &mut TestDb, args: &[&str]) {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let kotlinc = Arc::new(KotlincOptions::parse(&owned));
    let comp_id = CompilationId {
        module: SmolStr::new("app"),
        name: SmolStr::new("main"),
    };
    let files: Vec<FileId> = fixture
        .db()
        .workspace()
        .expect("workspace sealed before attaching kotlinc options")
        .files(fixture.db())
        .iter()
        .copied()
        .collect();
    let by_file: BTreeMap<FileId, CompilationId> =
        files.into_iter().map(|f| (f, comp_id.clone())).collect();
    let compilations = BTreeMap::from([(
        comp_id,
        Compilation {
            kotlinc: Some(kotlinc),
            ..Compilation::default()
        },
    )]);
    let fc = FileCompilations::new(fixture.db(), by_file, compilations);
    fixture.db_mut().set_file_compilations(fc);
}

fn source_owner<'db>(db: &'db dyn Db, file: FileId, pkg: &str, segments: &[&str]) -> TypeId<'db> {
    TypeId::new(
        db,
        DeclOrigin::Source(file),
        FqName::from_segments(pkg, segments),
    )
}

fn class_item_for<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> &'db ClassItem {
    let DeclOrigin::Source(file_id) = owner.origin(db) else {
        panic!("expected source origin for {owner:?}");
    };
    let sf = db.lookup_file(file_id).expect("source file registered");
    let tree = declarations_in(db, view, sf);
    class_item_for_fqn(tree, &owner.fqn(db)).expect("class item found")
}

fn enhance_method<'db>(
    db: &'db dyn Db,
    kt_sf: SourceFile,
    owner: TypeId<'db>,
    method_name: &str,
) -> (Vec<Type<'db>>, Option<Type<'db>>) {
    let kt_file = kt_sf.file_id(db);
    let view = ClassViewKey::of_file(db, kt_file);
    let kt_fim = file_import_map(db, kt_sf);
    let ctx = NullabilityScope {
        db,
        view,
        file: kt_file,
        fim: &kt_fim,
    };
    let DeclOrigin::Source(java_file_id) = owner.origin(db) else {
        panic!("expected source owner");
    };
    let java_sf = db.lookup_file(java_file_id).expect("java file");
    let java_fim = file_import_map(db, java_sf);
    let cls = class_item_for(db, view, owner);
    let (member_idx, func) = cls
        .members
        .iter()
        .enumerate()
        .find_map(|(i, m)| match m {
            MemberItem::Method(f) if f.name.as_str() == method_name => Some((i as u32, f)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("method `{method_name}` not found on {:?}", owner.fqn(db)));

    let param_refs: Vec<TypeRef> = func.params.iter().map(|p| p.type_ref.clone()).collect();
    let ret_ref = func.return_type.as_ref();
    let mut params: Vec<Type<'db>> = param_refs
        .iter()
        .map(|tr| {
            canonicalize_type_in_view(
                db,
                view,
                resolve_type_ref_with_owner(db, &java_fim, tr, Some(owner)),
            )
        })
        .collect();
    let mut ret = ret_ref.map(|tr| {
        canonicalize_type_in_view(
            db,
            view,
            resolve_type_ref_with_owner(db, &java_fim, tr, Some(owner)),
        )
    });
    enhance_java_member_signature(
        ctx,
        owner,
        member_idx,
        &param_refs,
        ret_ref,
        &mut params,
        &mut ret,
    );
    (params, ret)
}

fn enhance_field<'db>(
    db: &'db dyn Db,
    kt_sf: SourceFile,
    owner: TypeId<'db>,
    field_name: &str,
) -> Type<'db> {
    let kt_file = kt_sf.file_id(db);
    let view = ClassViewKey::of_file(db, kt_file);
    let kt_fim = file_import_map(db, kt_sf);
    let ctx = NullabilityScope {
        db,
        view,
        file: kt_file,
        fim: &kt_fim,
    };
    let DeclOrigin::Source(java_file_id) = owner.origin(db) else {
        panic!("expected source owner");
    };
    let java_sf = db.lookup_file(java_file_id).expect("java file");
    let java_fim = file_import_map(db, java_sf);
    let cls = class_item_for(db, view, owner);
    let (member_idx, field) = cls
        .members
        .iter()
        .enumerate()
        .find_map(|(i, m)| match m {
            MemberItem::Field(f) if f.name.as_str() == field_name => Some((i as u32, f)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("field `{field_name}` not found on {:?}", owner.fqn(db)));

    let raw = resolve_type_ref_with_owner(db, &java_fim, &field.type_ref, Some(owner));
    enhance_java_field_type(
        ctx,
        owner,
        member_idx,
        canonicalize_type_in_view(db, view, raw),
    )
}

fn first_type_arg<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { args, .. } = ty.kind(db) else {
        panic!("expected Applied type, got {:?}", ty.kind(db));
    };
    let Some(TypeArg::Invariant(inner) | TypeArg::Covariant(inner) | TypeArg::Contravariant(inner)) =
        args.first()
    else {
        panic!("expected concrete type arg, got {:?}", args.first());
    };
    *inner
}

fn install_bytecode(fixture: &mut TestDb, classes: &[(&str, Vec<u8>)]) {
    install_memory_classpath(fixture.db_mut(), classes);
}

mod defaults_and_type_use;
mod null_marked_hierarchy;
