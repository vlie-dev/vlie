// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-variable bound member and member-type selection (JLS 4.4, 4.9, 6.5.5.2,
//! 15.11).

use smol_str::SmolStr;
use vlie_declaration_index::TypeParameterScope;
use vlie_item_tree::{Name, TypeParam, TypeRef};
use vlie_salsa::{Db, TypeId};

use crate::import_map::FileImportMap;

use super::class_scope::{
    ClassScopeDenotes, VisitingTypeVar, innermost_class_scope_name, resolve_in_class_scope,
};

/// Where a type variable's bounds are written: the class path they resolve
/// against and the type parameters of the method or constructor declaring
/// the variable, empty for a class's.
#[derive(Copy, Clone)]
pub(super) struct TypeVarScope<'a> {
    pub(super) class_path: &'a [SmolStr],
    pub(super) method_params: &'a [TypeParam],
}

/// The static member type `rest.name` selected from a type variable whose
/// bounds are `bounds`, written in the class `enclosing_class_path` names
/// (JLS 4.4, 6.5.5.2): of the first bound that has it. A method's or a
/// constructor's type variable, which no class path reaches, selects its
/// member types here, with `method_params` the type parameters of the
/// method or constructor declaring it, which a bound such as `U extends T`
/// can name; empty for a class's type variable.
pub fn type_var_member_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[SmolStr],
    method_params: &[TypeParam],
    bounds: &[TypeRef],
    rest: &[Name],
    name: &Name,
) -> Option<TypeId<'db>> {
    bound_static_member_type(
        db,
        file_import_map,
        TypeVarScope {
            class_path: enclosing_class_path,
            method_params,
        },
        bounds,
        rest,
        name,
        &[],
    )
}

/// The type variable the bound `bound`, written in `scope`, names by its
/// simple name, as the key the recursion guard tracks it by, the scope its
/// own bounds are written in, and those bounds: a type parameter of the
/// declaring method first, then one an enclosing class declares where no
/// member type of the name shadows it.
fn bound_type_var<'db, 'a>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    scope: TypeVarScope<'a>,
    bound: &TypeRef,
) -> Option<(VisitingTypeVar<'db>, TypeVarScope<'a>, Box<[TypeRef]>)> {
    let TypeRef::Named {
        qualifier, name, ..
    } = bound.unannotated()
    else {
        return None;
    };
    if !qualifier.is_empty() {
        return None;
    }
    if let Some(tp) = scope
        .method_params
        .iter()
        .find(|tp| tp.name.as_str() == name.as_str())
    {
        return Some(((None, tp.name.clone()), scope, tp.bounds.clone()));
    }
    let type_parameters = TypeParameterScope::for_file(db, file_import_map.file);
    let found = innermost_class_scope_name(
        db,
        file_import_map,
        scope.class_path,
        name.as_str(),
        None,
        type_parameters,
    )?;
    let ClassScopeDenotes::TypeVar(tp) = found.denotes else {
        return None;
    };
    let outer = TypeVarScope {
        class_path: &scope.class_path[..found.depth],
        method_params: &[],
    };
    Some(((Some(found.class), tp.name), outer, tp.bounds))
}

/// The class and interface types a type variable with `bounds`, written in
/// `scope`, has members of (JLS 4.4, 4.9), in the order javac reads them:
/// each bound of an intersection `A & B` in turn, and in place of a bound
/// that is itself a type variable, that variable's own bounds. A worklist
/// with a guard on the variables already read ends a cycle such as
/// `class C<T extends U, U extends T>`.
fn bound_class_ids<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    scope: TypeVarScope<'_>,
    bounds: &[TypeRef],
    reading: &[VisitingTypeVar<'db>],
) -> Vec<TypeId<'db>> {
    fn each_bound<'a, 'b>(
        scope: TypeVarScope<'a>,
        bounds: &'b [TypeRef],
    ) -> impl DoubleEndedIterator<Item = (TypeVarScope<'a>, &'b TypeRef)> {
        bounds
            .iter()
            .flat_map(|bound| match bound {
                TypeRef::Intersection(parts) => parts.iter().collect::<Vec<_>>(),
                bound => vec![bound],
            })
            .map(move |bound| (scope, bound))
    }
    let type_parameters = TypeParameterScope::for_file(db, file_import_map.file);
    let mut found = Vec::new();
    let mut visiting: Vec<VisitingTypeVar<'db>> = reading.to_vec();
    // Each entry owns the bounds it still has to read, last first.
    let mut work: Vec<(TypeVarScope<'_>, TypeRef)> = each_bound(scope, bounds)
        .map(|(scope, bound)| (scope, bound.clone()))
        .collect();
    work.reverse();
    while let Some((scope, bound)) = work.pop() {
        if let Some((var, var_scope, var_bounds)) =
            bound_type_var(db, file_import_map, scope, &bound)
        {
            if visiting.contains(&var) {
                continue;
            }
            visiting.push(var);
            let start = work.len();
            work.extend(
                each_bound(var_scope, &var_bounds).map(|(scope, bound)| (scope, bound.clone())),
            );
            work[start..].reverse();
            continue;
        }
        if let Some(tid) = resolve_in_class_scope(
            db,
            file_import_map,
            &bound,
            scope.class_path,
            None,
            type_parameters,
            &visiting,
            0,
        ) {
            found.push(tid);
        }
    }
    found
}

/// The static member type `rest.name` of the first of `bounds`, the bounds
/// of a type variable written in `scope`, that has it, each bound of an
/// intersection `A & B` in its order. A static member type includes member
/// interfaces, enums, records and annotation interfaces. A bound that is
/// itself a type variable, `U extends T`, offers the member types of its own
/// bounds (JLS 4.9).
pub(super) fn bound_static_member_type<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    scope: TypeVarScope<'_>,
    bounds: &[TypeRef],
    rest: &[Name],
    name: &Name,
    visiting: &[VisitingTypeVar<'db>],
) -> Option<TypeId<'db>> {
    let view = vlie_declaration_index::ClassViewKey::of_file(db, file_import_map.file);
    let nested = |owner, segment: &Name| match crate::resolve_nested_type_in(
        db,
        view,
        owner,
        segment.as_str(),
    ) {
        vlie_declaration_index::NestedLookup::Declared(id)
        | vlie_declaration_index::NestedLookup::Inherited { type_id: id, .. } => Some(id),
        vlie_declaration_index::NestedLookup::Absent => None,
    };
    for bound_tid in bound_class_ids(db, file_import_map, scope, bounds, visiting) {
        let mut segments = rest.iter().chain([name]);
        let Some(first_child) = segments.next().and_then(|first| nested(bound_tid, first)) else {
            continue;
        };
        let child_decl = vlie_declaration_index::type_decl_in(db, view, first_child);
        let is_static_member = matches!(
            child_decl.kind(db),
            vlie_declaration_types::DeclKind::Interface
                | vlie_declaration_types::DeclKind::FunInterface
                | vlie_declaration_types::DeclKind::Enum
                | vlie_declaration_types::DeclKind::Record
                | vlie_declaration_types::DeclKind::AnnotationDecl
        ) || child_decl
            .modifiers(db)
            .contains(vlie_item_tree::Modifiers::STATIC);
        if !is_static_member {
            continue;
        }
        if let Some(walked) = segments.try_fold(first_child, &nested) {
            return Some(walked);
        }
    }
    None
}

/// The namespace a selection `T.name` reads `name` in: `T.name(..)` names a
/// method (JLS 15.12), any other selection a field or a member type (JLS 6.5).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MemberUse {
    /// Method invocation (`T.name(...)`).
    Invocation,
    /// Field or member-type access (`T.name`).
    Access,
}

/// Whether a type variable with `bounds`, written in the class
/// `enclosing_class_path` names, has a member `name` for the selection
/// `member_use`, declared or inherited by one of its bounds (JLS 4.9, 15.11).
/// `method_params` is as for [`type_var_member_type`].
pub fn type_var_offers_member<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[SmolStr],
    method_params: &[TypeParam],
    bounds: &[TypeRef],
    name: &str,
    member_use: MemberUse,
) -> bool {
    let classes = bound_class_ids(
        db,
        file_import_map,
        TypeVarScope {
            class_path: enclosing_class_path,
            method_params,
        },
        bounds,
        &[],
    );
    let sole_bound = classes.len() == 1;
    classes.into_iter().any(|bound| {
        bound_offers_member(
            db,
            bound,
            name,
            member_use,
            file_import_map.file,
            sole_bound,
        )
    })
}

/// Whether `bound`, one of the class and interface bounds of a type variable,
/// has a member `name` the variable selects (JLS 4.9, 15.11): for an
/// invocation a method, otherwise a field or a member type, that `bound`
/// declares or inherits. A private member is no member of a type variable.
/// The static methods of an interface belong to it alone (JLS 8.4.8), so a
/// variable with more bounds than `bound` (`sole_bound` false) does not
/// select them.
pub fn bound_offers_member<'db>(
    db: &'db dyn Db,
    bound: TypeId<'db>,
    name: &str,
    member_use: MemberUse,
    from_file: vlie_salsa::FileId,
    sole_bound: bool,
) -> bool {
    let invoked = member_use == MemberUse::Invocation;
    let view = vlie_declaration_index::ClassViewKey::of_file(db, from_file);
    if !invoked
        && crate::resolve_nested_type_in(db, view, bound, name)
            .type_id()
            .is_some_and(|nested| {
                vlie_declaration_index::type_decl_in(db, view, nested).visibility(db)
                    != vlie_item_tree::Visibility::Private
            })
    {
        return true;
    }
    crate::members_over_type_closure(db, bound, name, from_file)
        .iter()
        .any(|found| {
            let crate::ResolvedName::Member {
                owner,
                member_index,
            } = found
            else {
                return false;
            };
            vlie_declaration_index::type_decl_from(db, from_file, *owner)
                .member(db, *member_index)
                .is_some_and(|member| {
                    member.visibility != vlie_item_tree::Visibility::Private
                        && matches!(
                            member.kind,
                            vlie_declaration_types::MemberDeclKind::Method { .. }
                        ) == invoked
                        && (sole_bound || crate::is_inherited(db, *owner, &member))
                })
        })
}
