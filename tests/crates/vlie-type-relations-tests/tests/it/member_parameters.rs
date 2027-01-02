// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie_type_relations::member_parameters` and its
//! submodules (`java_enhancements`, `overrides`, `signatures`).

use std::sync::Arc;

use vlie_declaration_index::{
    ClassViewKey, classpath_type_id, declarations_in, declared_nested_type_id_in,
    kotlin_builtin_type_id_in_view, resolve_type_id_in_view, source_facade, type_decl_in,
};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{
    anonymous_class_type_id, file_functions, function_body, local_class_type_id,
    local_or_anon_members, method_type_param_owner,
};
use vlie_item_tree::{
    Annotation, Item, MemberItem, Name, PrimitiveType as ItemPrimitiveType, TypeRef, WildcardBound,
};
use vlie_name_resolution::{FileImportMap, file_import_map};
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TestDb, TypeId};
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability,
    PrimitiveType, Type, TypeArg, TypeKind,
};
use vlie_type_relations::ReturnSubstitution;
use vlie_type_relations::member_parameters::java_enhancements;
use vlie_type_relations::member_parameters::{
    MemberRef, adapt_member_type, clash_parameters, declared_return, declared_signature,
    erased_parameter_names, erased_parameter_names_given, implementation_return_substitutable,
    inherited_returns_compatible, kotlin_member_type, member_field_type, member_parameters,
    member_parameters_in_view, member_throws, method_type_param_names, parameter_erasure,
    parameter_erasure_name, potentially_ambiguous, resolve_kotlin_member_type_ref,
    resolve_member_type_ref, returns_compatible, same_parameter_erasures, source_signature,
    type_variable_parameters,
};
use vlie_type_views::kotlin_view::{builtin, kotlin_class, unit_type};

// ============================================================================
// Shared test fixtures & helpers
// ============================================================================

const JAVA_STD_STUBS: &str = "\
package java.lang;
public class Object {}
public class String implements CharSequence {}
public interface CharSequence {}
public class Number {}
public class Integer extends Number {}
public class Long extends Number {}
public interface Comparable<T> { int compareTo(T o); }
public interface Iterable<T> {}
public interface Runnable { void run(); }
public class Throwable {}
public class Exception extends Throwable {}
public class RuntimeException extends Exception {}
";

const JAVA_UTIL_STUBS: &str = "\
package java.util;
public interface Collection<E> extends Iterable<E> {}
public interface List<E> extends Collection<E> {}
public interface Set<E> extends Collection<E> {}
public interface Map<K, V> {}
public class ArrayList<E> implements List<E> {}
";

fn java_workspace(source: &str) -> (TestDb, FileId) {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    let (_, file_id) = tdb.add_java(source);
    tdb.seal_workspace();
    (tdb, file_id)
}

fn kotlin_workspace(source: &str) -> (TestDb, FileId) {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    let (_, file_id) = tdb.add_kotlin(source);
    tdb.seal_workspace();
    (tdb, file_id)
}

fn fim_of<'db>(db: &'db dyn Db, file: FileId) -> Arc<FileImportMap<'db>> {
    file_import_map(db, db.lookup_file(file).expect("source file"))
}

fn view_of<'db>(db: &'db dyn Db, file: FileId) -> ClassViewKey<'db> {
    ClassViewKey::of_file(db, file)
}

fn class_id<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, pkg: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_in_view(db, view, pkg, name)
        .unwrap_or_else(|| panic!("expected class {pkg}.{name}"))
}

fn nested_id<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    outer: TypeId<'db>,
    name: &str,
) -> TypeId<'db> {
    declared_nested_type_id_in(db, view, outer, name)
        .unwrap_or_else(|| panic!("expected nested class {name}"))
}

fn member_index(db: &dyn Db, view: ClassViewKey<'_>, owner: TypeId<'_>, name: &str) -> u32 {
    type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .unwrap_or_else(|| panic!("member `{name}` not found on {}", owner.fqn(db).display()))
        .member_index
}

fn member_indices(db: &dyn Db, view: ClassViewKey<'_>, owner: TypeId<'_>, name: &str) -> Vec<u32> {
    type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .filter(|m| m.name.as_str() == name)
        .map(|m| m.member_index)
        .collect()
}

fn ctor_indices(db: &dyn Db, view: ClassViewKey<'_>, owner: TypeId<'_>) -> Vec<u32> {
    type_decl_in(db, view, owner)
        .members(db)
        .iter()
        .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
        .map(|m| m.member_index)
        .collect()
}

fn local_member_index(db: &dyn Db, owner: TypeId<'_>, name: &str) -> u32 {
    let members = local_or_anon_members(db, owner).expect("local/anon members");
    let pos = members
        .iter()
        .position(|m| match m {
            MemberItem::Method(f) => f.name.as_str() == name,
            MemberItem::Field(f) => f.name.as_str() == name,
            MemberItem::Property(p) => p.name.as_str() == name,
            MemberItem::Constructor(_) => name == "<init>",
            _ => false,
        })
        .unwrap_or_else(|| panic!("local/anon member `{name}` not found"));
    u32::try_from(pos).expect("member index fits u32")
}

fn body_with_local_class<'db>(
    db: &'db dyn Db,
    sf: vlie_salsa::SourceFile,
) -> (
    vlie_hir_queries::FunctionLoc<'db>,
    Arc<vlie_hir_queries::BodyWithSourceMap<'db>>,
) {
    file_functions(db, sf)
        .iter()
        .copied()
        .find_map(|f| {
            let bwsm = function_body(db, f);
            (!bwsm.body.local_classes.is_empty()).then_some((f, bwsm))
        })
        .expect("expected a function body declaring a local class")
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
            args: args.to_vec().into_boxed_slice(),
            outer,
        },
        nullability,
    )
}

fn bare<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied(db, base, &[], None, Nullability::NotNull)
}

fn unknown_bare<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    applied(db, base, &[], None, Nullability::Unknown)
}

fn arr<'db>(db: &'db dyn Db, elem: Type<'db>, nullability: Nullability) -> Type<'db> {
    Type::new(db, TypeKind::Array(elem), nullability)
}

fn tp<'db>(db: &'db dyn Db, owner: TypeId<'db>, index: u16, nullability: Nullability) -> Type<'db> {
    Type::new(db, TypeKind::TypeParam { owner, index }, nullability)
}

fn ref_named(qual: &[&str], name: &str, args: Vec<TypeRef>, nullable: Nullability) -> TypeRef {
    TypeRef::Named {
        qualifier: qual.iter().copied().map(Name::new).collect(),
        name: Name::new(name),
        type_args: args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable,
    }
}

fn ref_tv(name: &str, nullable: Nullability) -> TypeRef {
    TypeRef::TypeVariable {
        name: Name::new(name),
        nullable,
    }
}

fn ref_wild_extends(inner: TypeRef) -> TypeRef {
    TypeRef::Wildcard {
        bound: Some((WildcardBound::Extends, Box::new(inner))),
    }
}

fn ref_wild_super(inner: TypeRef) -> TypeRef {
    TypeRef::Wildcard {
        bound: Some((WildcardBound::Super, Box::new(inner))),
    }
}

fn ref_wild_star() -> TypeRef {
    TypeRef::Wildcard { bound: None }
}

fn ref_array(element: TypeRef, nullable: Nullability) -> TypeRef {
    TypeRef::Array {
        element: Box::new(element),
        nullable,
    }
}

fn ref_annotated(ann_name: &str, inner: TypeRef) -> TypeRef {
    TypeRef::Annotated {
        annotations: Box::new([Annotation {
            name: Name::new(ann_name),
            qualifier: None,
            arguments: Box::new([]),
            use_site: None,
        }]),
        outward: 0,
        inner: Box::new(inner),
    }
}

mod adapt;
mod enhancements;
mod erasure;
mod fields_throws;
mod overrides;
mod params;
mod signatures;
