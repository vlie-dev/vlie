// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie_type_overrides::override_table` (`mod.rs`,
//! `compare.rs`, `delegated.rs`, `read.rs`).

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::MemoBudget;
use vlie_declaration_index::{
    ClassViewKey, declared_nested_type_id_in, kotlin_builtin_type_id_in_view,
    resolve_type_id_in_view,
};
use vlie_salsa::{FileId, TestDb, TypeId, WellKnownType};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_ANNOTATION, ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC,
    ACC_STATIC, ACC_SUPER, ACC_SYNTHETIC, ACC_VARARGS, AnnSpec, AnnValue, ClassFileBuilder,
    ClassSpec, MethodSpec, install_memory_classpath,
};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_overrides::override_table::{
    Comparer, DelegatedMember, MemberOverrides, MemberSlot, OverrideTable,
    ResolvedSupertypeMembers, TableMember, TableParameter, overridden_signatures, override_table,
    replaced_by_delegation, resolved_supertype_members, set_memo_capacity,
};

// ── Shared test helpers ──────────────────────────────────────────────────────

fn setup_kt(src: &str) -> (TestDb, FileId) {
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let file_id = sf.file_id(db.db());
    (db, file_id)
}

fn add_java_lang_stubs(db: &mut TestDb) {
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package java.lang; public abstract class Number {}");
    db.add_java("package java.lang; public final class Integer extends Number {}");
    db.add_java("package java.lang; public final class Long extends Number {}");
    db.add_java("package java.lang; public final class Boolean {}");
    db.add_java("package java.lang; public final class Double extends Number {}");
    db.add_java("package java.lang; public interface Comparable<T> { int compareTo(T o); }");
    db.add_java("package java.lang; public interface CharSequence { int length(); }");
}

fn add_java_collection_stubs(db: &mut TestDb) {
    add_java_lang_stubs(db);
    db.add_java(
        "package java.lang;\n\
         public interface Iterable<T> {\n\
             java.util.Iterator<T> iterator();\n\
         }",
    );
    db.add_java(
        "package java.util;\n\
         public interface Iterator<E> {\n\
             boolean hasNext();\n\
             E next();\n\
         }",
    );
    db.add_java(
        "package java.util;\n\
         public interface Collection<E> extends java.lang.Iterable<E> {\n\
             int size();\n\
             boolean contains(Object o);\n\
             boolean add(E e);\n\
         }",
    );
    db.add_java(
        "package java.util;\n\
         public interface List<E> extends Collection<E> {\n\
             E get(int index);\n\
             E set(int index, E element);\n\
             void addFirst(E e);\n\
         }",
    );
    db.add_java(
        "package java.util;\n\
         public interface Set<E> extends Collection<E> {}",
    );
    db.add_java(
        "package java.util;\n\
         public interface Map<K, V> {\n\
             V get(Object key);\n\
             V put(K key, V value);\n\
         }",
    );
}

fn setup_java_and_kt(java_sources: &[&str], kt_src: &str) -> (TestDb, FileId) {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    for java in java_sources {
        db.add_java(java);
    }
    let (_, kt_file) = db.add_kotlin(kt_src);
    db.seal_workspace();
    (db, kt_file)
}

fn resolve<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: ClassViewKey<'db>,
    pkg: &str,
    name: &str,
) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected type {pkg}.{name} to resolve"))
}

fn table_of<'db>(
    db: &'db dyn vlie_salsa::Db,
    file: FileId,
    pkg: &str,
    name: &str,
) -> (ClassViewKey<'db>, TypeId<'db>, Arc<OverrideTable<'db>>) {
    let view = ClassViewKey::of_file(db, file);
    let class = resolve(db, view, pkg, name);
    let table = override_table(db, view, class);
    (view, class, table)
}

fn declared_pos(table: &OverrideTable<'_>, name: &str) -> usize {
    table
        .declared
        .iter()
        .position(|m| m.name.as_str() == name)
        .unwrap_or_else(|| panic!("expected declared member `{name}` in {table:?}"))
}

fn declared_member<'a, 'db>(table: &'a OverrideTable<'db>, name: &str) -> &'a TableMember<'db> {
    &table.declared[declared_pos(table, name)]
}

fn overrides_for<'a>(table: &'a OverrideTable<'_>, name: &str) -> &'a MemberOverrides {
    &table.overrides[declared_pos(table, name)]
}

fn slots_for<'a>(table: &'a OverrideTable<'_>, name: &str) -> Vec<&'a MemberSlot> {
    table
        .slots
        .iter()
        .filter(|s| {
            s.members
                .iter()
                .any(|&pos| table.inherited[pos].name.as_str() == name)
        })
        .collect()
}

fn single_slot<'a>(table: &'a OverrideTable<'_>, name: &str) -> &'a MemberSlot {
    let found = slots_for(table, name);
    assert_eq!(
        found.len(),
        1,
        "expected exactly one slot for `{name}`, found {}: {found:?}",
        found.len()
    );
    found[0]
}

fn delegated_by<'a, 'db>(table: &'a OverrideTable<'db>, name: &str) -> &'a DelegatedMember<'db> {
    table
        .delegated
        .iter()
        .find(|d| d.member.name.as_str() == name)
        .unwrap_or_else(|| panic!("expected delegated member `{name}` in {table:?}"))
}

fn bare_applied<'db>(db: &'db dyn vlie_salsa::Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

// ── Shared bytecode helpers ──────────────────────────────────────────────────

const ACC_BRIDGE: u16 = 0x0040;

fn install_bytecode(db: &mut TestDb, classes: &[(&str, Vec<u8>)]) {
    install_memory_classpath(db.db_mut(), classes);
}

/// Builds a malformed class file whose `Object`-typed static final field carries an
/// integer `ConstantValue` attribute so the class-file reader rejects it.
fn build_bad_const_value_class() -> Vec<u8> {
    fn push(pool: &mut Vec<Vec<u8>>, entry: Vec<u8>) -> u16 {
        pool.push(entry);
        pool.len() as u16
    }
    fn utf8(pool: &mut Vec<Vec<u8>>, text: &str) -> u16 {
        let mut entry = Vec::with_capacity(3 + text.len());
        entry.push(1);
        entry.extend((text.len() as u16).to_be_bytes());
        entry.extend_from_slice(text.as_bytes());
        push(pool, entry)
    }
    let mut pool: Vec<Vec<u8>> = Vec::new();
    let this_name = utf8(&mut pool, "bc/BadConstBase");
    let this_idx = push(&mut pool, vec![7, (this_name >> 8) as u8, this_name as u8]);
    let super_name = utf8(&mut pool, "java/lang/Object");
    let super_idx = push(
        &mut pool,
        vec![7, (super_name >> 8) as u8, super_name as u8],
    );
    let field_name = utf8(&mut pool, "BAD");
    let field_desc = utf8(&mut pool, "Ljava/lang/Object;");
    let attr_name = utf8(&mut pool, "ConstantValue");
    let mut int_entry = vec![3];
    int_entry.extend(42i32.to_be_bytes());
    let val_idx = push(&mut pool, int_entry);
    let method_name = utf8(&mut pool, "ok");
    let method_desc = utf8(&mut pool, "()V");

    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend(((pool.len() + 1) as u16).to_be_bytes());
    for entry in &pool {
        out.extend_from_slice(entry);
    }
    out.extend((ACC_PUBLIC | ACC_SUPER).to_be_bytes());
    out.extend(this_idx.to_be_bytes());
    out.extend(super_idx.to_be_bytes());
    out.extend(0u16.to_be_bytes()); // interfaces
    out.extend(1u16.to_be_bytes()); // 1 field
    out.extend((ACC_PUBLIC | ACC_FINAL | ACC_STATIC).to_be_bytes());
    out.extend(field_name.to_be_bytes());
    out.extend(field_desc.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out.extend(attr_name.to_be_bytes());
    out.extend(2u32.to_be_bytes());
    out.extend(val_idx.to_be_bytes());
    out.extend(1u16.to_be_bytes()); // 1 method
    out.extend(ACC_PUBLIC.to_be_bytes());
    out.extend(method_name.to_be_bytes());
    out.extend(method_desc.to_be_bytes());
    out.extend(0u16.to_be_bytes());
    out.extend(0u16.to_be_bytes()); // class attrs
    out
}

mod comparer_and_signatures;
mod declared_and_migrated;
mod definite_nullness;
mod delegation;
mod extended_invariants;
mod hierarchy_and_any;
mod java_and_bytecode;
