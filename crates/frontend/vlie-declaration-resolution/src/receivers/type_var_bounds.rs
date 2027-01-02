// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type-variable bound member and member-type selection (JLS 4.4, 4.9, 6.5.5.2,
//! 15.11).

use std::rc::Rc;

use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::DeclKind;
use vlie_item_tree::{Modifiers, Name, TypeParam, TypeRef};
use vlie_salsa::{Db, TypeId};

use crate::hierarchy::java_scope_name;
use crate::import_map::FileImportMap;
use crate::type_imports::TypeImports;

use super::class_scope::{JavaName, JavaScope, VisitingTypeVar, classes_on_path, java_class_named};

/// Where the bounds of a type variable are written: in the header of the
/// class `enclosing_class_path` names, or in that class when the variable is
/// one of `method_params`.
fn declaring_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    enclosing_class_path: &[SmolStr],
    method_params: &[TypeParam],
) -> JavaScope<'db> {
    let view = ClassViewKey::of_file(db, file_import_map.file);
    let enclosing = classes_on_path(db, file_import_map, enclosing_class_path);
    match enclosing.split_first() {
        Some((class, around)) if method_params.is_empty() => {
            JavaScope::header_of(db, view, *class, around)
        }
        _ => JavaScope {
            header: None,
            params: method_params
                .iter()
                .map(|tp| (tp.name.clone(), tp.bounds.clone()))
                .collect(),
            enclosing,
        },
    }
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
    let scope = declaring_scope(db, file_import_map, enclosing_class_path, method_params);
    let imports = TypeImports::Map(file_import_map);
    bound_static_member_type(db, imports, &scope, bounds, rest, name, &[])
}

/// The class and interface types a type variable with `bounds`, written in
/// `scope`, has members of (JLS 4.4, 4.9), in the order javac reads them:
/// each bound of an intersection `A & B` in turn, and in place of a bound
/// that is itself a type variable, that variable's own bounds. A worklist
/// with a guard on the variables already read ends a cycle such as
/// `class C<T extends U, U extends T>`.
fn bound_class_ids<'db>(
    db: &'db dyn Db,
    imports: TypeImports<'_, 'db>,
    scope: &JavaScope<'db>,
    bounds: &[TypeRef],
    reading: &[VisitingTypeVar<'db>],
) -> Vec<TypeId<'db>> {
    let view = imports.view(db);
    let mut found = Vec::new();
    let mut visiting = reading.to_vec();
    // The bounds still to read, last first, each with its scope.
    let mut work: Vec<(Rc<JavaScope<'db>>, TypeRef)> = Vec::new();
    let push = |work: &mut Vec<_>, scope: JavaScope<'db>, bounds: &[TypeRef]| {
        let scope = Rc::new(scope);
        let each = bounds.iter().flat_map(|bound| match bound {
            TypeRef::Intersection(parts) => &parts[..],
            bound => std::slice::from_ref(bound),
        });
        let start = work.len();
        work.extend(each.map(|bound| (Rc::clone(&scope), bound.clone())));
        work[start..].reverse();
    };
    push(&mut work, scope.clone(), bounds);
    while let Some((scope, bound)) = work.pop() {
        let mut denotes_variable = None;
        let class = java_class_named(db, imports, &bound, &visiting, |head| {
            let denoted = java_scope_name(db, view, &scope, head);
            if let Some(JavaName::TypeVar(variable)) = &denoted {
                denotes_variable = Some(variable.clone());
            }
            denoted
        });
        found.extend(class);
        // A variable before a dot selects a member type, which is a class.
        let is_simple = matches!(
            bound.unannotated(),
            TypeRef::Named { qualifier, .. } if qualifier.is_empty()
        );
        if let Some(variable) = denotes_variable.filter(|_| is_simple) {
            let key = variable.key();
            if !visiting.contains(&key) {
                visiting.push(key);
                let bounds = variable.bounds().to_vec();
                push(&mut work, variable.declared_in, &bounds);
            }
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
    imports: TypeImports<'_, 'db>,
    scope: &JavaScope<'db>,
    bounds: &[TypeRef],
    rest: &[Name],
    name: &Name,
    visiting: &[VisitingTypeVar<'db>],
) -> Option<TypeId<'db>> {
    let view = imports.view(db);
    let nested = |owner, segment: &Name| {
        crate::resolve_nested_type_in(db, view, owner, segment.as_str()).type_id()
    };
    bound_class_ids(db, imports, scope, bounds, visiting)
        .into_iter()
        .find_map(|bound| {
            let mut segments = rest.iter().chain([name]);
            let first = nested(bound, segments.next()?)?;
            let decl = vlie_declaration_index::type_decl_in(db, view, first);
            let is_static = matches!(
                decl.kind(db),
                DeclKind::Interface
                    | DeclKind::FunInterface
                    | DeclKind::Enum
                    | DeclKind::Record
                    | DeclKind::AnnotationDecl
            ) || decl.modifiers(db).contains(Modifiers::STATIC);
            if !is_static {
                return None;
            }
            segments.try_fold(first, nested)
        })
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
    let scope = declaring_scope(db, file_import_map, enclosing_class_path, method_params);
    let imports = TypeImports::Map(file_import_map);
    let classes = bound_class_ids(db, imports, &scope, bounds, &[]);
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
    let view = ClassViewKey::of_file(db, from_file);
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
