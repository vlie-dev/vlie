// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API unit tests for Java source member and field nullability /
//! mutability enhancement (`enhance_java_member_signature`,
//! `enhance_java_field_type`, `source.rs`, and `lib.rs` source paths).

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::{
    FileId, JavaVersion, KotlinCompilerVersion, KotlinVersion, Language, TargetVersions,
};
use vlie_declaration_index::{ClassViewKey, class_item_for_fqn, declarations_in};
use vlie_item_tree::{ClassItem, MemberItem, TypeRef};
use vlie_name_resolution::file_import_map;
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FqName, KotlincOptions,
    LanguageVersions, SourceFile, TestDb, TypeId,
};
use vlie_type_hierarchy::kotlin_nullability::definitely_non_null;
use vlie_type_hierarchy::type_resolve::resolve_type_ref_with_owner;
use vlie_type_model::{
    Nullability, PrimitiveType, Type, TypeArg, TypeKind, WarningEnhancementOrigin,
};
use vlie_type_nullability_java::{
    NullabilityScope, enhance_java_field_type, enhance_java_member_signature, fqn_dotted,
};
use vlie_type_views::kotlin_view::{array_element, primitive_of};
use vlie_type_views::platform_reading::canonicalize_type_in_view;

// ── Shared Java stubs & test helpers ─────────────────────────────────────────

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
                "stubs/java/lang/Iterable.java",
                "package java.lang; public interface Iterable<T> {}",
            ),
            (
                "stubs/java/util/Collection.java",
                "package java.util; public interface Collection<E> extends Iterable<E> {}",
            ),
            (
                "stubs/java/util/List.java",
                "package java.util; public interface List<E> extends Collection<E> {}",
            ),
            (
                "stubs/java/util/Set.java",
                "package java.util; public interface Set<E> extends Collection<E> {}",
            ),
            (
                "stubs/java/util/Map.java",
                "package java.util; public interface Map<K, V> {}",
            ),
            (
                "stubs/java/util/Iterator.java",
                "package java.util; public interface Iterator<E> {}",
            ),
            (
                "stubs/java/util/ListIterator.java",
                "package java.util; public interface ListIterator<E> extends Iterator<E> {}",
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

fn add_jspecify_type_use_stubs(fixture: &mut TestDb) {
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
                "package org.jspecify.annotations; import java.lang.annotation.*;\n\
                 @Target(ElementType.TYPE_USE) public @interface Nullable {}",
            ),
            (
                "stubs/org/jspecify/annotations/NonNull.java",
                "package org.jspecify.annotations; import java.lang.annotation.*;\n\
                 @Target(ElementType.TYPE_USE) public @interface NonNull {}",
            ),
            (
                "stubs/org/jspecify/annotations/NullnessUnspecified.java",
                "package org.jspecify.annotations; import java.lang.annotation.*;\n\
                 @Target(ElementType.TYPE_USE) public @interface NullnessUnspecified {}",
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
                "package javax.annotation.meta; public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER, OTHER }",
            ),
            (
                "stubs/javax/annotation/meta/TypeQualifierNickname.java",
                "package javax.annotation.meta; public @interface TypeQualifierNickname {}",
            ),
            (
                "stubs/javax/annotation/Nonnull.java",
                "package javax.annotation; import javax.annotation.meta.When;\n\
                 public @interface Nonnull { When when() default When.ALWAYS; }",
            ),
            (
                "stubs/javax/annotation/Nullable.java",
                "package javax.annotation; public @interface Nullable {}",
            ),
            (
                "stubs/javax/annotation/CheckForNull.java",
                "package javax.annotation; public @interface CheckForNull {}",
            ),
            (
                "stubs/javax/annotation/ParametersAreNonnullByDefault.java",
                "package javax.annotation; public @interface ParametersAreNonnullByDefault {}",
            ),
            (
                "stubs/kotlin/annotations/jvm/MigrationStatus.java",
                "package kotlin.annotations.jvm; public enum MigrationStatus { IGNORE, WARN, STRICT }",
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
        .expect("workspace sealed")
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

fn set_kotlin_version(
    fixture: &mut TestDb,
    kotlin: KotlinVersion,
    compiler: Option<KotlinCompilerVersion>,
) {
    let versions = TargetVersions {
        java: JavaVersion::LATEST,
        kotlin,
        kotlin_compiler: compiler,
        ..TargetVersions::default()
    };
    let lv = LanguageVersions::new(fixture.db(), BTreeMap::new(), versions);
    fixture.db_mut().set_language_versions(lv);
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
        panic!("expected source owner");
    };
    let sf = db.lookup_file(file_id).expect("source file");
    let tree = declarations_in(db, view, sf);
    class_item_for_fqn(tree, &owner.fqn(db)).expect("class item")
}

fn enhance_method_from<'db>(
    db: &'db dyn Db,
    caller_sf: SourceFile,
    owner: TypeId<'db>,
    method_name: &str,
) -> (Vec<Type<'db>>, Option<Type<'db>>) {
    let caller_file = caller_sf.file_id(db);
    let view = ClassViewKey::of_file(db, caller_file);
    let caller_fim = file_import_map(db, caller_sf);
    let ctx = NullabilityScope {
        db,
        view,
        file: caller_file,
        fim: &caller_fim,
    };
    let DeclOrigin::Source(owner_file) = owner.origin(db) else {
        panic!("expected source owner");
    };
    let owner_sf = db.lookup_file(owner_file).expect("owner file");
    let owner_fim = file_import_map(db, owner_sf);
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
                resolve_type_ref_with_owner(db, &owner_fim, tr, Some(owner)),
            )
        })
        .collect();
    let mut ret = Some(match ret_ref {
        Some(tr) => canonicalize_type_in_view(
            db,
            view,
            resolve_type_ref_with_owner(db, &owner_fim, tr, Some(owner)),
        ),
        None => vlie_type_views::kotlin_view::unit_type(db, view),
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

fn enhance_constructor<'db>(
    db: &'db dyn Db,
    kt_sf: SourceFile,
    owner: TypeId<'db>,
) -> Vec<Type<'db>> {
    let kt_file = kt_sf.file_id(db);
    let view = ClassViewKey::of_file(db, kt_file);
    let kt_fim = file_import_map(db, kt_sf);
    let ctx = NullabilityScope {
        db,
        view,
        file: kt_file,
        fim: &kt_fim,
    };
    let DeclOrigin::Source(owner_file) = owner.origin(db) else {
        panic!("expected source owner");
    };
    let owner_sf = db.lookup_file(owner_file).expect("owner file");
    let owner_fim = file_import_map(db, owner_sf);
    let cls = class_item_for(db, view, owner);
    let (member_idx, ctor) = cls
        .members
        .iter()
        .enumerate()
        .find_map(|(i, m)| match m {
            MemberItem::Constructor(c) => Some((i as u32, c)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("constructor not found on {:?}", owner.fqn(db)));

    let param_refs: Vec<TypeRef> = ctor.params.iter().map(|p| p.type_ref.clone()).collect();
    let mut params: Vec<Type<'db>> = param_refs
        .iter()
        .map(|tr| {
            canonicalize_type_in_view(
                db,
                view,
                resolve_type_ref_with_owner(db, &owner_fim, tr, Some(owner)),
            )
        })
        .collect();
    let mut ret = None;
    enhance_java_member_signature(
        ctx,
        owner,
        member_idx,
        &param_refs,
        None,
        &mut params,
        &mut ret,
    );
    assert_eq!(ret, None);
    params
}

fn enhance_field_from<'db>(
    db: &'db dyn Db,
    caller_sf: SourceFile,
    owner: TypeId<'db>,
    field_name: &str,
) -> Type<'db> {
    let caller_file = caller_sf.file_id(db);
    let view = ClassViewKey::of_file(db, caller_file);
    let caller_fim = file_import_map(db, caller_sf);
    let ctx = NullabilityScope {
        db,
        view,
        file: caller_file,
        fim: &caller_fim,
    };
    let DeclOrigin::Source(owner_file) = owner.origin(db) else {
        panic!("expected source owner");
    };
    let owner_sf = db.lookup_file(owner_file).expect("owner file");
    let owner_fim = file_import_map(db, owner_sf);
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

    let raw = resolve_type_ref_with_owner(db, &owner_fim, &field.type_ref, Some(owner));
    enhance_java_field_type(
        ctx,
        owner,
        member_idx,
        canonicalize_type_in_view(db, view, raw),
    )
}

fn applied_base_fqn(db: &dyn Db, ty: Type<'_>) -> SmolStr {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        panic!("expected Applied type, got {:?}", ty.kind(db));
    };
    fqn_dotted(db, *base)
}

fn applied_args<'db>(db: &'db dyn Db, ty: Type<'db>) -> &'db [TypeArg<'db>] {
    let TypeKind::Applied { args, .. } = ty.kind(db) else {
        panic!("expected Applied type, got {:?}", ty.kind(db));
    };
    args
}

mod annotations_and_nesting;
mod mutability_modes_and_records;
