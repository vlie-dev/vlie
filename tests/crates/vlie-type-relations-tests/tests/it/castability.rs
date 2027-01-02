// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::{ClassViewKey, declared_nested_type_id_in, workspace_type_index};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_test_mocks::capture_fixtures::{MutualCaptures, mutual_db};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type,
    TypeArg, TypeKind,
};
use vlie_type_relations::castability::{
    Castability, as_sub, castability, is_array_supertype, same,
};
use vlie_type_relations::{
    boxed_primitive_of, is_unconditional_pattern_match, is_unconditionally_exact_primitive,
    pattern_subtype_applicable,
};

const JDK_STUBS_JAVA_LANG: &str = r#"
package java.lang;
public class Object {}
public interface Cloneable {}
public interface Comparable<T> {}
public interface CharSequence {}
public interface Iterable<T> {}
public final class String implements java.io.Serializable, Comparable<String>, CharSequence {}
public abstract class Number implements java.io.Serializable {}
public final class Boolean implements java.io.Serializable, Comparable<Boolean> {}
public final class Byte extends Number implements Comparable<Byte> {}
public final class Short extends Number implements Comparable<Short> {}
public final class Character implements java.io.Serializable, Comparable<Character> {}
public final class Integer extends Number implements Comparable<Integer> {}
public final class Long extends Number implements Comparable<Long> {}
public final class Float extends Number implements Comparable<Float> {}
public final class Double extends Number implements Comparable<Double> {}
public final class Void {}
"#;

const JDK_STUBS_JAVA_IO: &str = r#"
package java.io;
public interface Serializable {}
"#;

const JDK_STUBS_JAVA_UTIL: &str = r#"
package java.util;
public interface Collection<E> extends java.lang.Iterable<E> {}
public interface List<E> extends Collection<E> {}
public interface Set<E> extends Collection<E> {}
public interface Map<K, V> {}
public class AbstractList<E> implements List<E> {}
public class ArrayList<E> extends AbstractList<E> implements List<E>, java.lang.Cloneable, java.io.Serializable {}
public class LinkedList<E> extends AbstractList<E> implements List<E> {}
public class HashSet<E> implements Set<E> {}
public class HashMap<K, V> implements Map<K, V> {}
"#;

fn jdk_db(extra_java: &[&str]) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    let (_, primary) = db.add_java(JDK_STUBS_JAVA_LANG);
    db.add_java(JDK_STUBS_JAVA_IO);
    db.add_java(JDK_STUBS_JAVA_UTIL);
    for src in extra_java {
        db.add_java(src);
    }
    db.seal_workspace();
    (db, primary)
}

fn lookup<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    workspace_type_index(db)
        .lookup(pkg, name)
        .first()
        .copied()
        .unwrap_or_else(|| panic!("expected declared type {pkg}.{name}"))
}

fn nested<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    parent: TypeId<'db>,
    name: &str,
) -> TypeId<'db> {
    declared_nested_type_id_in(db, view, parent, name)
        .unwrap_or_else(|| panic!("expected nested type {name}"))
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn applied_null<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        nullability,
    )
}

fn applied_outer<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Type<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: Some(outer),
        },
        Nullability::NotNull,
    )
}

fn array<'db>(db: &'db dyn Db, elem: Type<'db>) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), Nullability::NotNull)
}

fn tparam<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16) -> Type<'db> {
    Type::new(
        db,
        TypeKind::TypeParam { owner, index },
        Nullability::NotNull,
    )
}

fn captured<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    site: u32,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site: CaptureSite::Expression(site),
            siblings: Box::new([]),
        },
        Nullability::NotNull,
    )
}

fn error_class<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> Type<'db> {
    applied(
        db,
        TypeId::new(db, DeclOrigin::Error, FqName::from_segments(pkg, &[name])),
        &[],
    )
}

mod generics;
mod patterns;
mod primitives;
mod references;
