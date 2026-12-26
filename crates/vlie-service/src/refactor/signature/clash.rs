// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Overload, erasure, functional-interface, access, and delegating-overload
//! clash detection for Java change signature.

use smol_str::SmolStr;
use vlie_common::{FileId, JavaVersion};
use vlie_def::{ClassViewKey, DeclKind, MemberDeclKind, Modifiers, TypeRef};
use vlie_hir::MemberId;
use vlie_infer::SubtypeChecker;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{Nullability, Type, TypeKind};

use super::default_expr::ResolvedDefault;
use super::family::{FamilyMember, member_function_item};
use super::options::{AccessModifier, SideEffectPolicy};
use crate::navigation::type_decl;
use crate::refactor::change_signature::Refusal;

/// A resolved return type for the target signature.
#[derive(Clone, Debug)]
pub enum ResolvedReturn<'db> {
    /// `void` return type.
    Void,
    /// Non-void type resolved in the primary declaration's scope.
    Type {
        /// Semantic type resolved with class and method type parameters in scope.
        semantic: Type<'db>,
        /// Parsed Java type reference.
        type_ref: TypeRef,
    },
}

/// One resolved parameter in the new signature.
#[derive(Clone, Debug)]
pub struct ResolvedParam<'db> {
    /// Source of this parameter.
    pub source: ParamSource<'db>,
    /// New parameter name.
    pub name: SmolStr,
    /// Semantic element type resolved in the primary declaration's scope
    /// (for vararg parameters, the element type `T`, not `T[]`).
    pub semantic_type: Option<Type<'db>>,
    /// Parsed [`TypeRef`] of the parameter element type.
    pub type_ref: TypeRef,
    /// Whether this parameter is variable-arity (`T... name`).
    pub is_vararg: bool,
    /// Whether this parameter's type changed from its original declaration.
    pub type_changed: bool,
    /// Whether this parameter's vararg state changed from its original declaration.
    pub vararg_changed: bool,
    /// Whether this parameter's name changed from its original declaration.
    pub name_changed: bool,
}

/// Where a [`ResolvedParam`] originates.
#[derive(Clone, Debug)]
pub enum ParamSource<'db> {
    /// Kept (possibly reordered, renamed, retyped, or vararg-toggled) from old index.
    Existing(usize),
    /// Newly added parameter with its resolved default argument expression
    /// (`None` only for an empty vararg default that passes zero arguments).
    Added {
        /// Resolved default expression, or `None` for empty varargs default.
        default: Option<ResolvedDefault<'db>>,
    },
}

/// Validated, resolved signature change plan ready for clash checks and edits.
#[derive(Clone, Debug)]
pub struct ResolvedSignature<'db> {
    /// Primary member's declaring file (for adapting generic types across overriders).
    pub primary_file: FileId,
    /// Primary member's declaring type.
    pub primary_owner: TypeId<'db>,
    /// Primary member's index inside `primary_owner`.
    pub primary_index: u32,
    /// Target's original name.
    pub old_name: SmolStr,
    /// New method name (equals `old_name` for constructors or unrenamed methods).
    pub new_name: SmolStr,
    /// Whether the method name changed.
    pub name_changed: bool,
    /// Whether the target is a constructor.
    pub is_constructor: bool,
    /// Target's original access modifier.
    pub old_access: AccessModifier,
    /// New return type when changed (`None` leaves each declaration's return type untouched).
    pub return_type: Option<ResolvedReturn<'db>>,
    /// Original return type (when non-void and resolved).
    pub old_return_type: Option<Type<'db>>,
    /// Whether the original method had a `void` return type (always `false` for constructors).
    pub old_is_void: bool,
    /// New access modifier when changed (`None` leaves access untouched).
    pub access: Option<AccessModifier>,
    /// Number of parameters in the original signature.
    pub old_param_count: usize,
    /// Original parameter semantic types (element type for varargs).
    pub old_param_types: Vec<Option<Type<'db>>>,
    /// Original vararg flags per old parameter index.
    pub old_param_varargs: Vec<bool>,
    /// New parameter list.
    pub params: Vec<ResolvedParam<'db>>,
    /// Whether any parameter was added, removed, reordered, renamed, retyped, or toggled vararg.
    pub params_changed: bool,
    /// Whether the call-site argument shape changed (add, remove, reorder, or vararg change).
    pub call_args_changed: bool,
    /// Whether any parameter type, arity, or vararg status changed.
    pub param_types_changed: bool,
    /// Whether the functional signature shape changed (parameter count/order/types or return type).
    pub shape_changed: bool,
    /// New `throws` clause types when changed (`None` leaves `throws` untouched).
    pub throws: Option<Vec<(Type<'db>, TypeRef, SmolStr)>>,
    /// Newly added checked exception types that callers must catch or declare.
    pub added_checked_exceptions: Vec<(Type<'db>, SmolStr)>,
    /// Keep the old signature as a delegating overload and leave callers untouched.
    pub keep_delegating_overload: bool,
    /// Policy for side-effecting arguments of removed parameters.
    pub side_effect_policy: SideEffectPolicy,
}

/// Checks whether changing `family` to `sig` clashes with an existing member
/// of any class in `family` or with a method in a supertype or workspace
/// subtype (JLS 8.4.2, 8.4.8.3), violates Java access or functional-interface
/// rules, or produces an incompatible delegating overload (`REQ-1440`).
///
/// Uses `vlie_infer` erasure (`vlie_infer::erased_parameter_names` and
/// `vlie_infer::parameter_erasure`) so generic erasure and vararg-vs-array
/// clashes are refused before any edit.
///
/// # Errors
/// Returns [`Refusal::SignatureTaken`], [`Refusal::WouldOverride`],
/// [`Refusal::Lambda`], [`Refusal::InvalidAccess`], or
/// [`Refusal::InvalidOption`] when a clash or illegal change is detected.
pub fn signature_clash<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    check_functional_interface(db, family, sig)?;
    check_access_rules(db, family, sig)?;
    check_delegating_rules(db, family, sig)?;

    let family_members: Vec<MemberId<'db>> = family.iter().map(|m| m.member).collect();
    let new_name = sig.new_name.as_str();

    for entry in family {
        let new_erased = new_erased_params(db, entry, sig);
        let old_erased = existing_erased_params(db, entry.view, entry.owner, entry.member.index);

        if sig.keep_delegating_overload
            && (entry.is_root || entry.is_constructor)
            && !sig.name_changed
            && erasures_equal(&new_erased, &old_erased)
        {
            return Err(Refusal::SignatureTaken);
        }

        if entry.is_constructor {
            for other in class_constructors(db, entry.view, entry.owner) {
                if other == entry.member {
                    continue;
                }
                let theirs = existing_erased_params(db, entry.view, other.owner, other.index);
                if erasures_equal(&new_erased, &theirs) {
                    return Err(Refusal::SignatureTaken);
                }
            }
            continue;
        }

        for other in class_methods(db, entry.view, entry.owner, new_name) {
            if family_members.contains(&other) {
                continue;
            }
            let theirs = existing_erased_params(db, entry.view, other.owner, other.index);
            if erasures_equal(&new_erased, &theirs) {
                return Err(Refusal::SignatureTaken);
            }
        }

        if sig.params.is_empty() && is_record_component(db, entry.owner, new_name) {
            return Err(Refusal::SignatureTaken);
        }

        let is_private_or_static = member_function_item(db, entry.member).is_some_and(|item| {
            item.modifiers.contains(Modifiers::STATIC)
                || item.visibility == vlie_def::Visibility::Private
        });
        for (rel_view, rel_class) in
            crate::implementation::related_classes(db, entry.view, entry.owner)
        {
            for other in class_methods(db, rel_view, rel_class, new_name) {
                if family_members.contains(&other) {
                    continue;
                }
                let other_private = type_decl(db, rel_view, rel_class)
                    .member(db, other.index)
                    .is_some_and(|m| m.visibility == vlie_def::Visibility::Private);
                if other_private && is_supertype_of(db, entry.view, entry.owner, rel_class) {
                    continue;
                }
                if is_private_or_static
                    && other_private
                    && is_supertype_of(db, rel_view, rel_class, entry.owner)
                {
                    continue;
                }
                let theirs = vlie_infer::erased_parameter_names(
                    db,
                    entry.view,
                    entry.owner,
                    rel_class,
                    other.index,
                )
                .map(|names| names.into_vec().into_iter().map(Some).collect())
                .unwrap_or_else(|| existing_erased_params(db, rel_view, rel_class, other.index));
                if erasures_equal(&new_erased, &theirs) {
                    return Err(Refusal::WouldOverride);
                }
            }
        }
    }

    Ok(())
}

/// Refuses changing the functional shape of an abstract method when a lambda
/// can implement its interface or a workspace subtype (`Refusal::Lambda`).
fn check_functional_interface(
    db: &dyn Db,
    family: &[FamilyMember<'_>],
    sig: &ResolvedSignature<'_>,
) -> Result<(), Refusal> {
    if !sig.shape_changed || sig.is_constructor {
        return Ok(());
    }
    for entry in family {
        if entry.is_abstract
            && crate::implementation::has_functional_interface(db, entry.view, entry.owner)
        {
            return Err(Refusal::Lambda);
        }
    }
    Ok(())
}

fn check_access_rules(
    db: &dyn Db,
    family: &[FamilyMember<'_>],
    sig: &ResolvedSignature<'_>,
) -> Result<(), Refusal> {
    let Some(new_access) = sig.access else {
        return Ok(());
    };
    if sig.is_constructor {
        // JLS 8.9.2: enum constructors may only be `private` or package-private.
        if let Some(entry) = family.first()
            && type_decl(db, entry.view, entry.owner).kind(db) == DeclKind::Enum
            && matches!(
                new_access,
                AccessModifier::Public | AccessModifier::Protected
            )
        {
            return Err(Refusal::InvalidAccess);
        }
        return Ok(());
    }
    let has_interface = family.iter().any(|m| m.is_interface_member);
    if has_interface
        && matches!(
            new_access,
            AccessModifier::Protected | AccessModifier::Package
        )
    {
        return Err(Refusal::InvalidAccess);
    }
    if has_interface && new_access == AccessModifier::Private {
        if family.len() > 1 || family.iter().any(|m| m.is_abstract) {
            return Err(Refusal::InvalidAccess);
        }
        let release = vlie_salsa::resolve_target_versions(db, family[0].file.file_id(db)).java;
        if release < JavaVersion(9) {
            return Err(Refusal::InvalidAccess);
        }
    }
    if new_access == AccessModifier::Private
        && (family.len() > 1 || family.iter().any(|m| m.is_abstract))
    {
        return Err(Refusal::InvalidAccess);
    }
    Ok(())
}

fn check_delegating_rules<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    if !sig.keep_delegating_overload {
        return Ok(());
    }
    if !sig.is_constructor
        && !sig.old_is_void
        && matches!(sig.return_type, Some(ResolvedReturn::Void))
    {
        return Err(Refusal::InvalidOption(SmolStr::new_static(
            "a delegating overload cannot return a value from a void method",
        )));
    }
    let Some(primary) = family.first() else {
        return Ok(());
    };
    let mut checker = SubtypeChecker::new(db, primary.view);

    // Check that the new return type converts to the old return type.
    if !sig.is_constructor
        && !sig.old_is_void
        && let Some(ResolvedReturn::Type {
            semantic: new_ret, ..
        }) = &sig.return_type
        && let Some(old_ret) = sig.old_return_type
        && !checker.is_assignable(*new_ret, old_ret)
    {
        return Err(Refusal::InvalidOption(SmolStr::new_static(
            "new return type is not assignable to the delegating overload's return type",
        )));
    }

    // Check that each forwarded old parameter converts to its new parameter type.
    for param in &sig.params {
        let ParamSource::Existing(old_idx) = param.source else {
            continue;
        };
        if !param.type_changed && !param.vararg_changed {
            continue;
        }
        let Some(old_elem) = sig.old_param_types.get(old_idx).copied().flatten() else {
            continue;
        };
        let Some(new_elem) = param.semantic_type else {
            continue;
        };
        let old_was_vararg = sig.old_param_varargs.get(old_idx).copied().unwrap_or(false);
        let old_ty = if old_was_vararg {
            Type::new(db, TypeKind::Array(old_elem), Nullability::NotNull)
        } else {
            old_elem
        };
        let new_ty = if param.is_vararg {
            Type::new(db, TypeKind::Array(new_elem), Nullability::NotNull)
        } else {
            new_elem
        };
        // Passing an old non-vararg `T` to a new vararg `T...` accepts `T` as a
        // single element, or an array `T[]` directly.
        let fits = checker.is_assignable(old_ty, new_ty)
            || (param.is_vararg && !old_was_vararg && checker.is_assignable(old_ty, new_elem));
        if !fits {
            return Err(Refusal::InvalidOption(SmolStr::new_static(
                "old parameter type is not assignable to the new parameter type in the delegating overload",
            )));
        }
    }

    // An interface root requires Java 8+ to declare a `default` delegating method.
    for entry in family.iter().filter(|m| m.is_root && m.is_interface_member) {
        let release = vlie_salsa::resolve_target_versions(db, entry.file.file_id(db)).java;
        if release < JavaVersion(8) {
            return Err(Refusal::InvalidOption(SmolStr::new_static(
                "interface delegating overloads require Java 8 or later",
            )));
        }
    }
    Ok(())
}

/// Erased canonical parameter names for `sig` as declared on `entry.owner`.
fn new_erased_params<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
) -> Vec<Option<String>> {
    let old_erased = existing_erased_params(db, entry.view, entry.owner, entry.member.index);
    sig.params
        .iter()
        .map(|param| {
            if let ParamSource::Existing(old_idx) = param.source
                && !param.type_changed
                && !param.vararg_changed
                && let Some(existing) = old_erased.get(old_idx)
            {
                return existing.clone();
            }
            erase_param_type(db, entry, sig, param)
        })
        .collect()
}

fn erase_param_type<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    param: &ResolvedParam<'db>,
) -> Option<String> {
    let from = vlie_infer::MemberRef {
        file: sig.primary_file,
        owner: sig.primary_owner,
        index: sig.primary_index,
    };
    let to = vlie_infer::MemberRef {
        file: entry.file.file_id(db),
        owner: entry.owner,
        index: entry.member.index,
    };
    let base_ty = if let Some(sem) = param.semantic_type {
        vlie_infer::adapt_member_type(db, from, to, sem)?
    } else if let ParamSource::Existing(old_idx) = param.source {
        let old_elem = sig.old_param_types.get(old_idx).copied().flatten()?;
        vlie_infer::adapt_member_type(db, from, to, old_elem)?
    } else {
        let fim = vlie_resolve::file_import_map(db, entry.file);
        vlie_infer::resolve_member_type_ref(
            db,
            &fim,
            entry.owner,
            entry.member.index,
            &param.type_ref,
        )?
    };
    // Always wrap vararg element type in one array dimension, including
    // `int[]...` which erases to `int[][]` (JLS 8.4.1).
    let ty = if param.is_vararg {
        Type::new(db, TypeKind::Array(base_ty), Nullability::NotNull)
    } else {
        base_ty
    };
    erased_type_name(db, entry.view, ty)
}

/// Converts a semantic [`Type`] to its JVM erased canonical name via
/// [`vlie_infer::parameter_erasure`].
pub(crate) fn erased_type_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<String> {
    let erased = vlie_infer::parameter_erasure(db, view, ty)?;
    canonical_erased_name(db, view, erased)
}

fn canonical_erased_name<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<String> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            let fqn = base.fqn(db);
            let dotted: Vec<&str> = (!fqn.package.is_empty())
                .then_some(fqn.package.as_str())
                .into_iter()
                .chain(fqn.class_path.iter().map(|s| s.as_str()))
                .collect();
            Some(vlie_def::jvm_mapped_name(&dotted.join("."), view.target_platform(db)).to_owned())
        }
        TypeKind::Array(element) => {
            Some(format!("{}[]", canonical_erased_name(db, view, *element)?))
        }
        TypeKind::Primitive(p) => Some(format!("{p:?}")),
        _ => None,
    }
}

fn existing_erased_params<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<Option<String>> {
    if let Some(names) = vlie_infer::erased_parameter_names(db, view, owner, owner, index) {
        return names.into_vec().into_iter().map(Some).collect();
    }
    let refs = crate::moniker::param_type_refs(db, view, owner, index);
    let DeclOrigin::Source(file_id) = owner.origin(db) else {
        return refs.iter().map(|_| None).collect();
    };
    let Some(file) = db.lookup_file(file_id) else {
        return refs.iter().map(|_| None).collect();
    };
    let fim = vlie_resolve::file_import_map(db, file);
    refs.iter()
        .map(|r| {
            let ty = vlie_infer::resolve_type_ref_with_owner(db, &fim, r, Some(owner));
            if matches!(ty.kind(db), TypeKind::Error) {
                None
            } else {
                erased_type_name(db, view, ty)
            }
        })
        .collect()
}

fn erasures_equal(a: &[Option<String>], b: &[Option<String>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match (x, y) {
            (Some(x), Some(y)) => x == y,
            _ => true,
        })
}

pub(super) fn class_methods<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Vec<MemberId<'db>> {
    if let Some(items) = vlie_hir::local_or_anon_members(db, owner) {
        return (0u32..)
            .zip(items.iter())
            .filter(|(_, item)| {
                matches!(item, vlie_def::MemberItem::Method(m) if m.name.as_str() == name)
            })
            .map(|(index, _)| MemberId::new(owner, index))
            .collect();
    }
    type_decl(db, view, owner)
        .members_by_name(db, &vlie_def::Name::new(name))
        .iter()
        .filter(|member| matches!(member.kind, MemberDeclKind::Method { .. }))
        .map(|member| MemberId::new(owner, member.member_index))
        .collect()
}

fn class_constructors<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
) -> Vec<MemberId<'db>> {
    type_decl(db, view, owner)
        .members(db)
        .iter()
        .filter(|member| matches!(member.kind, MemberDeclKind::Constructor { .. }))
        .map(|member| MemberId::new(owner, member.member_index))
        .collect()
}

fn is_supertype_of<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    crate::implementation::all_supertypes(db, view, sub).contains(&sup)
}

fn is_record_component(db: &dyn Db, owner: TypeId<'_>, name: &str) -> bool {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return false;
    };
    db.lookup_file(file).is_some_and(|source| {
        let tree = vlie_def::queries::item_tree(db, source);
        vlie_def::class_item_for_fqn(tree, &owner.fqn(db)).is_some_and(|class| {
            class
                .record_components
                .iter()
                .any(|component| component.name.as_str() == name)
        })
    })
}
