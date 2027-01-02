// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie_type_overrides::delegates` and
//! `vlie_type_overrides::mapped_super`.

use rustc_hash::FxHashSet;
use vlie_declaration_index::{
    ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view, type_decl_in,
};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{
    anonymous_class_type_id, file_functions, function_body, local_class_type_id,
};
use vlie_item_tree::Name;
use vlie_name_resolution::file_import_map;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_FINAL, ACC_INTERFACE, ACC_PRIVATE, ACC_PROTECTED, ACC_PUBLIC, ACC_STATIC,
    ACC_SUPER, ClassFileBuilder, ClassSpec, FieldSpec, MethodSpec, install_memory_classpath,
};
use vlie_type_hierarchy::resolve_type_ref_with_owner;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_overrides::delegates::{
    Delegate, DelegatedMethod, delegated_methods, delegated_type_methods, delegates,
};
use vlie_type_overrides::mapped_super::mapped_java_super_member;

mod delegate_hidden;
mod delegated_methods;
mod mapped_super;

// ============================================================================
// Shared fixtures and helpers
// ============================================================================

const JAVA_CORE_STUBS: &str = "\
package java.lang;
public class Object {
    public boolean equals(Object obj) { return false; }
    public int hashCode() { return 0; }
    public String toString() { return null; }
    public final Class<?> getClass() { return null; }
    public final void notify() {}
    public final void wait() {}
    protected Object clone() { return null; }
    protected void finalize() {}
}
public class Class<T> {}
public class String implements CharSequence {
    public int length() { return 0; }
    public char charAt(int index) { return 0; }
}
public interface CharSequence {
    int length();
    char charAt(int index);
}
public class Number {}
public class Integer extends Number {}
public class Long extends Number {}
public interface Comparable<T> { int compareTo(T o); }
public interface Iterable<T> {}
public class Throwable {}
";

fn install_classes(tdb: &mut TestDb, classes: &[(&str, Vec<u8>)]) {
    install_memory_classpath(tdb.db_mut(), classes);
}

fn java_workspace(source: &str) -> (TestDb, FileId) {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    let (_, file) = tdb.add_java(source);
    tdb.seal_workspace();
    (tdb, file)
}

fn class_id<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected type {pkg}.{name}"))
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.to_vec().into_boxed_slice(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn bare<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied(db, base, &[])
}

fn member_index_with_desc(
    db: &dyn Db,
    view: ClassViewKey<'_>,
    owner: TypeId<'_>,
    name: &str,
    descriptor: &str,
) -> u32 {
    let decl = type_decl_in(db, view, owner);
    decl.members(db)
        .iter()
        .find(|m| {
            m.name.as_str() == name
                && decl.jvm_member_descriptor(m.member_index) == Some(descriptor)
        })
        .unwrap_or_else(|| {
            panic!(
                "expected `{name}{descriptor}` on {}",
                owner.fqn(db).display()
            )
        })
        .member_index
}

fn member_index_by_name(db: &dyn Db, view: ClassViewKey<'_>, owner: TypeId<'_>, name: &str) -> u32 {
    type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .unwrap_or_else(|| panic!("expected `{name}` on {}", owner.fqn(db).display()))
        .member_index
}

fn method_signatures<'db>(methods: &[DelegatedMethod<'db>]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = methods
        .iter()
        .map(|m| (m.name.as_str().to_owned(), m.erasures.to_vec()))
        .collect();
    out.sort();
    out
}
