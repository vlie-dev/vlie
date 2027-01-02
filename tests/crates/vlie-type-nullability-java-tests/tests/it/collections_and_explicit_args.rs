// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `fqn_dotted`, `read_only_collection_type`,
//! `adapt_explicit_java_type_args`, and cross-cutting `vlie-type-nullability-java`
//! entry points.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_core::{KotlinCompilerVersion, KotlinFeatures, KotlinVersion, TargetVersions};
use vlie_declaration_index::{
    ClassViewKey, classpath_type_id, declared_nested_type_id_in, kotlin_builtin_type_id_in_view,
    resolve_type_id_in_view, type_decl_in,
};
use vlie_name_resolution::{FileImportMap, file_import_map};
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FileId, FqName, KotlincOptions,
    LanguageVersions, TestDb, TypeId,
};
use vlie_test_mocks::classpath::{
    ACC_PUBLIC, ACC_STATIC, AnnSpec, ClassFileBuilder, ClassSpec, InnerClassSpec, MethodSpec,
    install_memory_classpath,
};
use vlie_type_model::{
    InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
    WarningEnhancement, WarningEnhancementOrigin,
};
use vlie_type_nullability_java::{
    NullabilityScope, adapt_explicit_java_type_args, enhance_java_member_signature, fqn_dotted,
    java_null_marked, read_only_collection_type,
};
use vlie_type_views::kotlin_view::{builtin, java_type_for_kotlin};

// ============================================================================
// Shared test fixtures & helpers
// ============================================================================

const JAVA_COLLECTIONS_STUBS: &str = "\
package java.lang;
public class Object {}
public class String {}
public interface Iterable<T> {}
";

const JAVA_UTIL_COLLECTIONS_STUBS: &str = "\
package java.util;
public interface Collection<E> extends Iterable<E> {}
public interface List<E> extends Collection<E> {}
public interface Set<E> extends Collection<E> {}
public interface Map<K, V> { interface Entry<K, V> {} }
public interface Iterator<E> {}
public interface ListIterator<E> extends Iterator<E> {}
public class ArrayList<E> implements List<E> {}
public class HashSet<E> implements Set<E> {}
public class HashMap<K, V> implements Map<K, V> {}
";

const JSPECIFY_STUBS: &str = "\
package org.jspecify.annotations;
public @interface NullMarked {}
public @interface Nullable {}
public @interface NonNull {}
";

fn fim_of<'db>(db: &'db dyn Db, file: FileId) -> Arc<FileImportMap<'db>> {
    file_import_map(db, db.lookup_file(file).expect("source file"))
}

fn scope<'a, 'db>(
    db: &'db dyn Db,
    file: FileId,
    fim: &'a FileImportMap<'db>,
) -> NullabilityScope<'a, 'db> {
    NullabilityScope {
        db,
        view: ClassViewKey::of_file(db, file),
        file,
        fim,
    }
}

fn class_id<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected class {pkg}.{name}"))
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer,
        },
        nullability,
    )
}

fn kt_builtin<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, name: &str) -> TypeId<'db> {
    kotlin_builtin_type_id_in_view(db, view, name)
        .unwrap_or_else(|| panic!("expected kotlin builtin {name}"))
}

fn set_target_versions(tdb: &mut TestDb, file: FileId, versions: TargetVersions) {
    let lv = LanguageVersions::new(
        tdb.db(),
        BTreeMap::from([(file, versions)]),
        TargetVersions::default(),
    );
    tdb.db_mut().set_language_versions(lv);
}

fn set_kotlinc(tdb: &mut TestDb, args: &[&str], compiler_version: Option<KotlinCompilerVersion>) {
    let owned: Vec<String> = args.iter().map(|&s| s.to_owned()).collect();
    let mut options = KotlincOptions::parse(&owned);
    options.compiler_version = compiler_version;
    let comp = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let by_file: BTreeMap<FileId, CompilationId> = tdb
        .db()
        .workspace()
        .expect("workspace sealed")
        .files(tdb.db())
        .iter()
        .copied()
        .map(|f| (f, comp.clone()))
        .collect();
    let compilations = BTreeMap::from([(
        comp,
        Compilation {
            kotlinc: Some(Arc::new(options)),
            ..Compilation::default()
        },
    )]);
    let fc = FileCompilations::new(tdb.db(), by_file, compilations);
    tdb.db_mut().set_file_compilations(fc);
}

fn mount_classes(tdb: &mut TestDb, classes: &[(&str, Vec<u8>)]) {
    install_memory_classpath(tdb.db_mut(), classes);
}

mod explicit_type_args;
mod fqn_and_collections;
