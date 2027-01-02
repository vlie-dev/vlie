// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie_type_overrides::super_members`:
//! `SuperAccess`, `kotlin_super_candidates`, `super_member_implementation`,
//! and `delegated_interfaces`.

use vlie_declaration_index::{
    ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view, type_decl_in,
};
use vlie_hir_queries::{
    MemberId, anonymous_class_type_id, file_functions, function_body, local_class_type_id,
    local_or_anon_members,
};
use vlie_item_tree::{MemberItem, Name};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_test_mocks::classpath::{
    ACC_ABSTRACT, ACC_INTERFACE, ACC_PUBLIC, ACC_SUPER, ClassFileBuilder, ClassSpec, MethodSpec,
    install_memory_classpath,
};
use vlie_type_overrides::super_members::{
    SuperAccess, delegated_interfaces, kotlin_super_candidates, super_member_implementation,
};

mod candidates;
mod implementation;

// ============================================================================
// Shared fixtures and helpers
// ============================================================================

const JAVA_STD_STUBS: &str = "\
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
public class String {}
public class Integer {}
";

fn install_classes(tdb: &mut TestDb, classes: &[(&str, Vec<u8>)]) {
    install_memory_classpath(tdb.db_mut(), classes);
}

fn kotlin_workspace(source: &str) -> (TestDb, FileId) {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_kotlin("package kotlin\nopen class Any\n");
    let (_, file) = tdb.add_kotlin(source);
    tdb.seal_workspace();
    (tdb, file)
}

fn class_id<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected type {pkg}.{name}"))
}

fn member_id<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> MemberId<'db> {
    let index = type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .unwrap_or_else(|| panic!("expected member `{name}` on {}", owner.fqn(db).display()))
        .member_index;
    MemberId::new(owner, index)
}

fn member_ids_named<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Vec<MemberId<'db>> {
    type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .filter(|m| m.name.as_str() == name)
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

fn local_member_id<'db>(db: &'db dyn Db, owner: TypeId<'db>, name: &str) -> MemberId<'db> {
    let members = local_or_anon_members(db, owner).expect("local/anon members");
    let pos = members
        .iter()
        .position(|m| match m {
            MemberItem::Method(f) => f.name.as_str() == name,
            MemberItem::Property(p) => p.name.as_str() == name,
            MemberItem::Field(f) => f.name.as_str() == name,
            _ => false,
        })
        .unwrap_or_else(|| panic!("expected local/anon member `{name}`"));
    MemberId::new(owner, u32::try_from(pos).expect("member index fits u32"))
}
