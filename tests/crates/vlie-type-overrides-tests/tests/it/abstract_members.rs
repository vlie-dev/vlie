// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie_type_overrides::abstract_members` and
//! `vlie_type_overrides::abstract_members::hierarchy`.

use rustc_hash::FxHashMap;
use vlie_core::MemoBudget;
use vlie_declaration_index::{ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view};
use vlie_hir_queries::{
    anonymous_class_type_id, file_functions, function_body, local_class_type_id,
};
use vlie_item_tree::{Modifiers, Name, Visibility};
use vlie_salsa::{Db, SourceFile, TestDb, TypeId};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC, ACC_SUPER,
    ACC_VARARGS, ClassFileBuilder, ClassSpec, MethodSpec, install_memory_classpath,
};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};
use vlie_type_overrides::abstract_members::{
    InheritedConflict, InheritedConflictReason, InheritedImplementation, InheritedMethod,
    InheritedMethodClosure, ParameterizedCollision, ParameterizedCollisionKind,
    UnimplementedAbstract, deprecation_checked_overrides, enum_marked_abstract,
    first_unimplemented_abstract, hierarchy, inherited_interface_conflicts,
    inherited_interface_implementations, inherited_method_closure, intersection_conflict,
    overridden_methods, parameterized_collisions,
};

// ---------------------------------------------------------------------------
// Shared fixture and resolution helpers
// ---------------------------------------------------------------------------

/// Adds minimal `java.lang` and `java.util` stubs to `db` so closure walks,
/// return compatibility, records, enums, and generic erasure work hermetically.
fn add_core_java_stubs(db: &mut TestDb) {
    db.add_java(
        "package java.lang;\n\
         public class Object {\n\
             public boolean equals(Object obj) { return false; }\n\
             public int hashCode() { return 0; }\n\
             public String toString() { return \"\"; }\n\
             public final Class<?> getClass() { return null; }\n\
             public final void notify() {}\n\
             public final void notifyAll() {}\n\
             public final void wait() {}\n\
             protected Object clone() { return null; }\n\
             protected void finalize() {}\n\
             private static void registerNatives() {}\n\
         }\n",
    );
    db.add_java("package java.lang; public final class Class<T> {}\n");
    db.add_java("package java.lang; public interface Comparable<T> { int compareTo(T o); }\n");
    db.add_java(
        "package java.lang;\n\
         public final class String implements Comparable<String> {\n\
             public int compareTo(String o) { return 0; }\n\
         }\n",
    );
    db.add_java("package java.lang; public abstract class Number {}\n");
    db.add_java(
        "package java.lang;\n\
         public final class Integer extends Number implements Comparable<Integer> {\n\
             public int compareTo(Integer o) { return 0; }\n\
         }\n",
    );
    db.add_java(
        "package java.lang;\n\
         public abstract class Record {\n\
             public abstract boolean equals(Object obj);\n\
             public abstract int hashCode();\n\
             public abstract String toString();\n\
         }\n",
    );
    db.add_java(
        "package java.lang;\n\
         public abstract class Enum<E extends Enum<E>> implements Comparable<E> {\n\
             public final int compareTo(E o) { return 0; }\n\
             public final String name() { return \"\"; }\n\
             public final int ordinal() { return 0; }\n\
         }\n",
    );
    db.add_java("package java.util; public interface List<E> {}\n");
}

fn resolve_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    pkg: &str,
    name: &str,
) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("type `{pkg}.{name}` not found"))
}

fn nested_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    outer: TypeId<'db>,
    name: &str,
) -> TypeId<'db> {
    declared_nested_type_id_in(db, view, outer, name)
        .unwrap_or_else(|| panic!("nested type `{name}` not found on {:?}", outer.fqn_ref(db)))
}

fn plain_type<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied_type(db, base, &[], Nullability::NotNull)
}

fn applied_type<'db>(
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

/// Finds the unique method index declared directly by `owner` matching `name`
/// and parameter count `arity` in `owner`'s closure.
fn method_index<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    arity: usize,
) -> u32 {
    let closure = inherited_method_closure(db, view, owner);
    let hits: Vec<u32> = closure
        .methods
        .iter()
        .filter(|m| {
            m.owner == owner
                && m.name.as_str() == name
                && m.erasures.as_deref().is_some_and(|e| e.len() == arity)
        })
        .map(|m| m.index)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "expected unique method `{name}/{arity}` on {:?}, found {hits:?}",
        owner.fqn_ref(db),
    );
    hits[0]
}

/// Finds the unique method index declared directly by `owner` matching `name`
/// and exact erased parameter names.
fn method_index_by_erasures<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
    erasures: &[&str],
) -> u32 {
    let closure = inherited_method_closure(db, view, owner);
    let hits: Vec<u32> = closure
        .methods
        .iter()
        .filter(|m| {
            m.owner == owner
                && m.name.as_str() == name
                && m.erasures.as_deref().is_some_and(|actual| {
                    actual.len() == erasures.len()
                        && actual.iter().zip(erasures).all(|(a, b)| a == b)
                })
        })
        .map(|m| m.index)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "expected unique method `{name}({erasures:?})` on {:?}, found {hits:?}",
        owner.fqn_ref(db),
    );
    hits[0]
}

/// Finds the unique method index declared directly by `owner` matching `name`,
/// even when its parameter erasures are unresolved (`None`).
fn method_index_by_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> u32 {
    let closure = inherited_method_closure(db, view, owner);
    let hits: Vec<u32> = closure
        .methods
        .iter()
        .filter(|m| m.owner == owner && m.name.as_str() == name)
        .map(|m| m.index)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "expected unique method `{name}` on {:?}, found {hits:?}",
        owner.fqn_ref(db),
    );
    hits[0]
}

/// Finds the `InheritedMethod` entry declared by `owner` with `name` in `closure`.
fn closure_method<'a, 'db>(
    closure: &'a InheritedMethodClosure<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Option<&'a InheritedMethod<'db>> {
    closure
        .methods
        .iter()
        .find(|m| m.owner == owner && m.name.as_str() == name)
}

/// Finds a local class named `name` declared inside any body of `sf`.
fn find_local_class<'db>(db: &'db dyn Db, sf: SourceFile, name: &str) -> TypeId<'db> {
    for func in file_functions(db, sf) {
        let bwsm = function_body(db, func);
        for (idx, info) in bwsm.body.local_classes.iter().enumerate() {
            if info.name.as_str() == name {
                let local_index = u32::try_from(idx).expect("local class index fits in u32");
                return local_class_type_id(db, &bwsm.body, func, local_index)
                    .expect("local class TypeId");
            }
        }
    }
    panic!("local class `{name}` not found in file");
}

/// Collects anonymous classes declared inside top-level bodies of `sf` in
/// document order.
fn find_anonymous_classes<'db>(db: &'db dyn Db, sf: SourceFile) -> Vec<TypeId<'db>> {
    let mut out = Vec::new();
    for func in file_functions(db, sf) {
        if func.inner_step(db).is_some() {
            continue;
        }
        let bwsm = function_body(db, func);
        for idx in 0..bwsm.body.anonymous_classes.len() {
            let anon_index = u32::try_from(idx).expect("anonymous class index fits in u32");
            out.push(anonymous_class_type_id(db, func, anon_index));
        }
    }
    out
}

fn install_bytecode(db: &mut TestDb, classes: &[ClassSpec<'_>]) {
    let built: Vec<(&str, Vec<u8>)> = classes
        .iter()
        .map(|spec| (spec.this_internal, ClassFileBuilder::build(spec)))
        .collect();
    install_memory_classpath(db.db_mut(), &built);
}

mod closure_core;
mod closure_origins;
mod collisions_and_integration;
mod interface_conflicts;
mod overrides_and_impls;
mod unimplemented_core;
mod unimplemented_extended;
