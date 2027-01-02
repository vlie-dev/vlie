// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for bytecode nullability/mutability enhancement and
//! inherited nullability (`inherited.rs`) in `vlie-type-nullability-java`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use vlie_core::KotlinCompilerVersion;
use vlie_declaration_index::{
    ClassViewKey, class_item_for_fqn, classpath_type_id, declarations_in,
    declared_nested_type_id_in, kotlin_builtin_type_id_in_view, method_type_param_owner_in_view,
    resolve_type_id_in_view, type_decl_in,
};
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::{MemberItem, TypeRef};
use vlie_name_resolution::{FileImportMap, file_import_map};
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FileId, KotlincOptions, TestDb,
    TypeId, WellKnownType,
};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_ENUM, ACC_INTERFACE, ACC_PRIVATE, ACC_PUBLIC, ACC_STATIC, ACC_SUPER, AnnSpec,
    AnnValue, ClassFileBuilder, ClassSpec, FieldSpec, InnerClassSpec, MemoryClasspathReader,
    MethodSpec, PATH_DEEPER_ARRAY, PATH_DEEPER_NESTED, PATH_TYPE_ARG, TypeAnnSpec,
    install_memory_classpath,
};
use vlie_type_model::{
    Nullability, PrimitiveType, Type, TypeArg, TypeKind, WarningEnhancement,
    WarningEnhancementOrigin,
};
use vlie_type_nullability_java::{
    NullabilityScope, enhance_java_field_type, enhance_java_member_signature, fqn_dotted,
    java_null_marked,
};
use vlie_type_views::kotlin_view::{array_element, builtin, java_type_for_kotlin};

mod bytecode_annotations;
mod bytecode_generics_and_fields;
mod inherited_predefined_and_bytecode;
mod inherited_supertypes;

// ============================================================================
// Annotation descriptor constants & synthetic class helper
// ============================================================================

const DESC_NULLABLE: &str = "Lorg/jetbrains/annotations/Nullable;";
const DESC_NOT_NULL: &str = "Lorg/jetbrains/annotations/NotNull;";
const DESC_UNMODIFIABLE: &str = "Lorg/jetbrains/annotations/Unmodifiable;";
const DESC_UNMODIFIABLE_VIEW: &str = "Lorg/jetbrains/annotations/UnmodifiableView;";
const DESC_JSR305_NONNULL: &str = "Ljavax/annotation/Nonnull;";
const DESC_JSR305_WHEN: &str = "Ljavax/annotation/meta/When;";
const DESC_CHECK_FOR_NULL: &str = "Ljavax/annotation/CheckForNull;";
const DESC_PARAMS_NONNULL: &str = "Ljavax/annotation/ParametersAreNonnullByDefault;";
const DESC_PARAMS_NULLABLE: &str = "Ljavax/annotation/ParametersAreNullableByDefault;";
const DESC_NULL_MARKED: &str = "Lorg/jspecify/annotations/NullMarked;";
const DESC_NULL_UNMARKED: &str = "Lorg/jspecify/annotations/NullUnmarked;";
const DESC_NULLNESS_UNSPECIFIED: &str = "Lorg/jspecify/annotations/NullnessUnspecified;";
const DESC_JSPECIFY_NONNULL: &str = "Lorg/jspecify/annotations/NonNull;";
const DESC_JSPECIFY_NULLABLE: &str = "Lorg/jspecify/annotations/Nullable;";
const DESC_RECENTLY_NONNULL: &str = "Landroidx/annotation/RecentlyNonNull;";
const DESC_RECENTLY_NULLABLE: &str = "Landroidx/annotation/RecentlyNullable;";
const DESC_SPRING_NONNULL_API: &str = "Lorg/springframework/lang/NonNullApi;";
const DESC_SPRING_NONNULL_FIELDS: &str = "Lorg/springframework/lang/NonNullFields;";

fn build_class(spec: &ClassSpec<'_>) -> Vec<u8> {
    ClassFileBuilder::build(spec)
}

// ============================================================================
// Shared workspace & type helpers
// ============================================================================

const JAVA_CORE_STUBS: &str = "\
package java.lang;
public class Object {
    public String toString() { return \"\"; }
    public boolean equals(Object obj) { return false; }
    public int hashCode() { return 0; }
}
public class String implements CharSequence {}
public interface CharSequence {}
public class Number {}
public class Integer extends Number {}
public class Boolean {}
public interface Iterable<T> { java.util.Spliterator<T> spliterator(); }
";

const JAVA_UTIL_STUBS: &str = "\
package java.util;
public interface Spliterator<T> {}
public interface Iterator<E> { void forEachRemaining(java.util.function.Consumer<? super E> action); }
public interface Collection<E> extends Iterable<E> {
    java.util.stream.Stream<E> stream();
    java.util.stream.Stream<E> parallelStream();
    Spliterator<E> spliterator();
    boolean removeIf(java.util.function.Predicate<? super E> filter);
}
public interface List<E> extends Collection<E> {
    boolean add(E e);
    E get(int index);
    void addFirst(E e);
    void addLast(E e);
    E removeFirst();
    E removeLast();
}
public interface Set<E> extends Collection<E> {}
public interface Map<K, V> {
    V putIfAbsent(K key, V value);
    V computeIfAbsent(K key, java.util.function.Function<? super K, ? extends V> mappingFunction);
    V merge(K key, V value, java.util.function.BiFunction<? super V, ? super V, ? extends V> remappingFunction);
    V replace(K key, V value);
    boolean replace(K key, V oldValue, V newValue);
}
public final class Optional<T> {
    public static <T> Optional<T> of(T value) { return null; }
    public static <T> Optional<T> ofNullable(T value) { return null; }
    public static <T> Optional<T> empty() { return null; }
    public T get() { return null; }
}
";

const JAVA_FUNC_STREAM_STUBS: &str = "\
package java.util.function;
public interface Function<T, R> { R apply(T t); }
public interface BiFunction<T, U, R> { R apply(T t, U u); }
public interface Consumer<T> { void accept(T t); }
public interface Predicate<T> { boolean test(T t); }
public interface Supplier<T> { T get(); }
";

const JAVA_STREAM_STUB: &str = "\
package java.util.stream;
public interface Stream<T> {}
";

const JSPECIFY_STUBS: &str = "\
package org.jspecify.annotations;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
@Target({ElementType.MODULE, ElementType.PACKAGE, ElementType.TYPE, ElementType.METHOD, ElementType.CONSTRUCTOR})
public @interface NullMarked {}
@Target({ElementType.MODULE, ElementType.PACKAGE, ElementType.TYPE, ElementType.METHOD, ElementType.CONSTRUCTOR})
public @interface NullUnmarked {}
@Target(ElementType.TYPE_USE)
public @interface Nullable {}
@Target(ElementType.TYPE_USE)
public @interface NonNull {}
@Target(ElementType.TYPE_USE)
public @interface NullnessUnspecified {}
";

const ANDROIDX_STUBS: &str = "\
package androidx.annotation;
public @interface RecentlyNonNull {}
public @interface RecentlyNullable {}
";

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

fn cp_class_id<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    classpath_type_id(db, pkg, name)
        .unwrap_or_else(|| panic!("expected classpath class {pkg}.{name}"))
}

fn member_index(db: &dyn Db, view: ClassViewKey<'_>, owner: TypeId<'_>, name: &str) -> u32 {
    type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .unwrap_or_else(|| panic!("member `{name}` not found on {}", owner.fqn(db).display()))
        .member_index
}

fn ctor_index(db: &dyn Db, view: ClassViewKey<'_>, owner: TypeId<'_>) -> u32 {
    type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .find(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
        .unwrap_or_else(|| panic!("constructor not found on {}", owner.fqn(db).display()))
        .member_index
}

fn source_member_refs(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    owner: TypeId<'_>,
    member_index: u32,
) -> (Vec<TypeRef>, Option<TypeRef>) {
    let DeclOrigin::Source(file_id) = owner.origin(db) else {
        return (Vec::new(), None);
    };
    let sf = db.lookup_file(file_id).expect("owner source file");
    let tree = declarations_in(db, view, sf);
    let cls = class_item_for_fqn(tree, &owner.fqn(db)).expect("owner class item");
    match cls.members.get(member_index as usize) {
        Some(MemberItem::Method(m)) => (
            m.params.iter().map(|p| p.type_ref.clone()).collect(),
            m.return_type.clone(),
        ),
        Some(MemberItem::Constructor(c)) => {
            (c.params.iter().map(|p| p.type_ref.clone()).collect(), None)
        }
        _ => (Vec::new(), None),
    }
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

fn flex_ref<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied(db, base, &[], None, Nullability::Unknown)
}

fn kt_string<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, nullability: Nullability) -> Type<'db> {
    builtin(db, view, "String").with_top_nullability(db, nullability)
}

fn kt_int<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, nullability: Nullability) -> Type<'db> {
    builtin(db, view, "Int").with_top_nullability(db, nullability)
}

fn flex_java_array<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, elem: Type<'db>) -> Type<'db> {
    let raw = Type::new(db, TypeKind::Array(elem), Nullability::Unknown);
    java_type_for_kotlin(db, view, raw, |e| e).expect("kotlin flexible reference array")
}

fn is_dnn_of<'db>(db: &'db dyn Db, ty: Type<'db>, owner: TypeId<'db>, index: u16) -> bool {
    if ty.nullability(db) != Nullability::NotNull {
        return false;
    }
    let TypeKind::Intersection(parts) = ty.kind(db) else {
        return false;
    };
    let [first, second] = parts.as_ref() else {
        return false;
    };
    matches!(first.kind(db), TypeKind::TypeParam { owner: o, index: i } if *o == owner && *i == index)
        && first.nullability(db) == Nullability::NotNull
        && second.is_bare(db, WellKnownType::KotlinAny)
}

fn setup_bytecode_db(classes: &[(&str, Vec<u8>)]) -> (TestDb, FileId, FileId) {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    tdb.add_java(JAVA_FUNC_STREAM_STUBS);
    tdb.add_java(JAVA_STREAM_STUB);
    let (_, kt_file) = tdb.add_kotlin("fun caller() {}\n");
    let (_, java_file) = tdb.add_java("package reader; public class JavaReader {}\n");
    tdb.seal_workspace();
    install_memory_classpath(tdb.db_mut(), classes);
    (tdb, kt_file, java_file)
}
