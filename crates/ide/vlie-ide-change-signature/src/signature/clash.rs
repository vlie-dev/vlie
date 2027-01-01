// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The resolved signature, and what of the override family's classes and
//! their relatives has its name and parameters already.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::MemberId;
use vlie_item_tree::{Modifiers, TypeRef, Visibility};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeKind};

use super::after::{After, inside};
use super::default_expr::ResolvedDefault;
use super::family::{FamilyMember, member_function_item};
use super::options::{AccessModifier, SideEffectPolicy};
use crate::implementation::ChangedMethod;
use crate::member_stub::semantic::Semantic;
use crate::moniker::param_type_refs;
use crate::navigation::type_decl;
use crate::refactor::change_signature::{Refusal, conflicts};

/// A resolved return type for the target signature.
#[derive(Clone, Debug)]
pub(super) enum ResolvedReturn<'db> {
    /// `void` return type.
    Void,
    /// Non-void type resolved in the primary declaration's scope.
    Type(Type<'db>),
}

/// One resolved parameter in the new signature.
#[derive(Clone, Debug)]
pub(super) struct ResolvedParam<'db> {
    /// Source of this parameter.
    pub(super) source: ParamSource<'db>,
    /// New parameter name.
    pub(super) name: SmolStr,
    /// Semantic element type resolved in the primary declaration's scope
    /// (for vararg parameters, the element type `T`, not `T[]`).
    pub(super) semantic_type: Option<Type<'db>>,
    /// Whether this parameter is variable-arity (`T... name`).
    pub(super) is_vararg: bool,
    /// Whether this parameter's type changed from its original declaration.
    pub(super) type_changed: bool,
    /// Whether this parameter's vararg state changed from its original declaration.
    pub(super) vararg_changed: bool,
    /// Whether this parameter's name changed from its original declaration.
    pub(super) name_changed: bool,
}

/// Where a [`ResolvedParam`] originates.
#[derive(Clone, Debug)]
pub(super) enum ParamSource<'db> {
    /// Kept (possibly reordered, renamed, retyped, or vararg-toggled) from old index.
    Existing(usize),
    /// Newly added parameter with its resolved default argument expression
    /// (`None` only for an empty vararg default that passes zero arguments).
    Added {
        default: Option<Box<ResolvedDefault<'db>>>,
    },
}

/// Validated, resolved signature change plan ready for clash checks and edits.
#[derive(Clone, Debug)]
pub(super) struct ResolvedSignature<'db> {
    /// Primary member's declaring file (for adapting generic types across overriders).
    pub(super) primary_file: FileId,
    /// Primary member's declaring type.
    pub(super) primary_owner: TypeId<'db>,
    /// Primary member's index inside `primary_owner`.
    pub(super) primary_index: u32,
    /// Target's original name.
    pub(super) old_name: SmolStr,
    /// New method name (equals `old_name` for constructors or unrenamed methods).
    pub(super) new_name: SmolStr,
    /// Whether the method name changed.
    pub(super) name_changed: bool,
    /// Whether the target is a constructor.
    pub(super) is_constructor: bool,
    /// Target's original access modifier.
    pub(super) old_access: AccessModifier,
    /// New return type when changed (`None` leaves each declaration's return type untouched).
    pub(super) return_type: Option<ResolvedReturn<'db>>,
    /// Original return type (when non-void and resolved).
    pub(super) old_return_type: Option<Type<'db>>,
    /// Whether the original method had a `void` return type (always `false` for constructors).
    pub(super) old_is_void: bool,
    /// New access modifier when changed (`None` leaves access untouched).
    pub(super) access: Option<AccessModifier>,
    /// Number of parameters in the original signature.
    pub(super) old_param_count: usize,
    /// The original parameters' names in the primary declaration.
    pub(super) old_param_names: Vec<SmolStr>,
    /// Original parameter semantic types (element type for varargs).
    pub(super) old_param_types: Vec<Option<Type<'db>>>,
    /// Original vararg flags per old parameter index.
    pub(super) old_param_varargs: Vec<bool>,
    /// New parameter list.
    pub(super) params: Vec<ResolvedParam<'db>>,
    /// Whether any parameter was added, removed, reordered, renamed, retyped, or toggled vararg.
    pub(super) params_changed: bool,
    /// Whether the call-site argument shape changed (add, remove, reorder, or vararg change).
    pub(super) call_args_changed: bool,
    /// Whether any parameter type, arity, or vararg status changed.
    pub(super) param_types_changed: bool,
    /// Whether the functional signature shape changed (parameter count/order/types or return type).
    pub(super) shape_changed: bool,
    /// New `throws` clause types when changed (`None` leaves `throws` untouched).
    pub(super) throws: Option<Vec<Type<'db>>>,
    /// Newly added checked exception types that callers must catch or declare.
    pub(super) added_checked_exceptions: Vec<(Type<'db>, SmolStr)>,
    /// The checked exceptions that the new `throws` clause no longer covers.
    pub(super) removed_checked_exceptions: Vec<Type<'db>>,
    /// Keep the old signature as a delegating overload and leave callers untouched.
    pub(super) keep_delegating_overload: bool,
    /// Policy for side-effecting arguments of removed parameters.
    pub(super) side_effect_policy: SideEffectPolicy,
    /// The code with these types.
    pub(super) after: After<'db>,
}

impl<'db> ResolvedSignature<'db> {
    /// The type of the new parameter `param`, of its elements for `T...`.
    pub(super) fn element_type(&self, param: &ResolvedParam<'db>) -> Option<Type<'db>> {
        param.semantic_type.or_else(|| match param.source {
            ParamSource::Existing(old) => self.old_param_types.get(old).copied().flatten(),
            ParamSource::Added { .. } => None,
        })
    }

    /// `ty`, a type of the primary declaration, as the declaration of
    /// `entry` has it, or `None` where that one has no counterpart.
    pub(super) fn adapt(
        &self,
        db: &'db dyn Db,
        entry: &FamilyMember<'db>,
        ty: Type<'db>,
    ) -> Option<Type<'db>> {
        let from = vlie_inference_bodies::MemberRef {
            file: self.primary_file,
            owner: self.primary_owner,
            index: self.primary_index,
        };
        let to = vlie_inference_bodies::MemberRef {
            file: entry.file.file_id(db),
            owner: entry.owner,
            index: entry.member.index,
        };
        vlie_inference_bodies::adapt_member_type(db, from, to, ty)
    }
}

/// Checks that no class of `family` has a member with the name and erased
/// parameters of `sig` (JLS 8.4.2), and that none of a related class would be
/// one method with it or clash with it (JLS 8.4.8).
///
/// # Errors
/// Returns [`Refusal::SignatureTaken`] for a member of the same class and
/// [`Refusal::WouldOverride`] for one of a related class.
pub(super) fn signature_clash<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    let family_members: FxHashSet<MemberId<'db>> = family.iter().map(|m| m.member).collect();
    for entry in family {
        db.unwind_if_revision_cancelled();
        let new = new_erased_params(db, entry, sig);
        let old = existing_erased_params(db, entry.view, entry.owner, entry.member.index);
        if sig.keep_delegating_overload
            && entry.is_root
            && !sig.name_changed
            && erasures_equal(&new, &old)
        {
            return Err(Refusal::SignatureTaken);
        }
        let siblings = if entry.is_constructor {
            class_constructors(db, entry.view, entry.owner)
        } else {
            conflicts::methods(db, entry.view, entry.owner, &sig.new_name)
        };
        let taken = siblings
            .into_iter()
            .filter(|other| !family_members.contains(other))
            .any(|other| {
                let theirs = existing_erased_params(db, entry.view, other.owner, other.index);
                erasures_equal(&new, &theirs)
            });
        if taken {
            return Err(Refusal::SignatureTaken);
        }
        if entry.is_constructor {
            continue;
        }
        if sig.params.is_empty() && is_record_component(db, entry.owner, &sig.new_name) {
            return Err(Refusal::SignatureTaken);
        }
        check_related(db, entry, sig, &family_members)?;
    }
    Ok(())
}

/// Refuses a method of a class related to that of `entry` which the changed
/// one would override, implement or hide, or the other way round, or which no
/// class can have beside it. A type that decides it and doesn't resolve
/// refuses too.
fn check_related<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    family_members: &FxHashSet<MemberId<'db>>,
) -> Result<(), Refusal> {
    let not_inherited = member_function_item(db, entry.member).is_some_and(|item| {
        item.modifiers.contains(Modifiers::STATIC) || item.visibility == Visibility::Private
    });
    let new = [new_param_types(db, entry, sig)];
    let changed = ChangedMethod::new(db, entry.view, entry.member, &new);
    for (view, class) in crate::implementation::related_classes(db, entry.view, entry.owner) {
        let decl = type_decl(db, view, class);
        if has_accessor(db, &decl, &sig.new_name, sig.params.len()) {
            return Err(Refusal::WouldOverride);
        }
        for other in conflicts::methods(db, view, class, &sig.new_name) {
            if family_members.contains(&other) {
                continue;
            }
            let private = decl
                .member(db, other.index)
                .is_some_and(|m| m.visibility == Visibility::Private);
            if private
                && (is_supertype_of(db, entry.view, entry.owner, class)
                    || not_inherited && is_supertype_of(db, view, class, entry.owner))
            {
                continue;
            }
            let theirs = param_type_refs(db, view, class, other.index);
            let theirs = conflicts::member_signatures(db, view, other, theirs);
            if changed.collides(view, other, &theirs) {
                return Err(Refusal::WouldOverride);
            }
        }
    }
    Ok(())
}

/// Whether `decl`, a Kotlin class, has a property whose accessor has the name `name`
/// and as many parameters.
fn has_accessor(
    db: &dyn Db,
    decl: &vlie_declaration_index::TypeDecl,
    name: &str,
    parameters: usize,
) -> bool {
    parameters <= 1
        && decl.members(db).iter().any(|member| {
            matches!(
                member.kind,
                MemberDeclKind::Property {
                    receiver_type_index: None,
                    ..
                }
            ) && if parameters == 0 {
                vlie_item_tree::jvm_names::getter_name(member.name.as_str()) == name
            } else {
                vlie_item_tree::jvm_names::setter_name(member.name.as_str()) == name
            }
        })
}

/// The parameter types that `sig` gives the declaration of `entry`, as that
/// one writes them.
fn new_param_types<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
) -> Vec<TypeRef> {
    let old = param_type_refs(db, entry.view, entry.owner, entry.member.index);
    let semantic = Semantic {
        db,
        view: entry.view,
        kotlin: entry.is_kotlin(db),
    };
    sig.params
        .iter()
        .map(|param| {
            if let ParamSource::Existing(index) = param.source
                && !param.type_changed
                && !param.vararg_changed
                && let Some(kept) = old.get(index)
            {
                return kept.clone();
            }
            sig.element_type(param)
                .and_then(|ty| sig.adapt(db, entry, ty))
                .and_then(|ty| semantic.type_ref(inside(db, ty, param.is_vararg)))
                .unwrap_or(TypeRef::Error)
        })
        .collect()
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
    let base_ty = sig.element_type(param)?;
    let base_ty = sig.adapt(db, entry, base_ty)?;
    // Always wrap vararg element type in one array dimension, including
    // `int[]...` which erases to `int[][]` (JLS 8.4.1).
    let ty = if param.is_vararg {
        Type::new(db, TypeKind::Array(base_ty), Nullability::NotNull)
    } else {
        base_ty
    };
    vlie_inference_bodies::parameter_erasure_name(db, entry.view, ty)
}

pub(super) fn existing_erased_params<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Vec<Option<String>> {
    if let Some(names) =
        vlie_inference_bodies::erased_parameter_names(db, view, owner, owner, index)
    {
        return names.into_vec().into_iter().map(Some).collect();
    }
    let refs = param_type_refs(db, view, owner, index);
    let DeclOrigin::Source(file_id) = owner.origin(db) else {
        return refs.iter().map(|_| None).collect();
    };
    let Some(file) = db.lookup_file(file_id) else {
        return refs.iter().map(|_| None).collect();
    };
    let fim = vlie_name_resolution::file_import_map(db, file);
    refs.iter()
        .map(|r| {
            let ty = vlie_inference_bodies::resolve_type_ref_with_owner(db, &fim, r, Some(owner));
            if matches!(ty.kind(db), TypeKind::Error) {
                None
            } else {
                vlie_inference_bodies::parameter_erasure_name(db, view, ty)
            }
        })
        .collect()
}

pub(super) fn erasures_equal(a: &[Option<String>], b: &[Option<String>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| match (x, y) {
            (Some(x), Some(y)) => x == y,
            _ => true,
        })
}

pub(super) fn class_constructors<'db>(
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

pub(super) fn is_record_component(db: &dyn Db, owner: TypeId<'_>, name: &str) -> bool {
    record_components(db, owner)
        .iter()
        .any(|component| component.name.as_str() == name)
}

/// The erased types of the components of the record that declares `entry`,
/// which its canonical constructor takes.
pub(super) fn record_component_erasures(
    db: &dyn Db,
    entry: &FamilyMember<'_>,
) -> Vec<Option<String>> {
    let fim = vlie_name_resolution::file_import_map(db, entry.file);
    record_components(db, entry.owner)
        .iter()
        .map(|component| {
            let ty = vlie_inference_bodies::resolve_type_ref_with_owner(
                db,
                &fim,
                &component.type_ref,
                Some(entry.owner),
            );
            let ty = if component.modifiers.contains(Modifiers::VARARG) {
                Type::new(db, TypeKind::Array(ty), Nullability::NotNull)
            } else {
                ty
            };
            vlie_inference_bodies::parameter_erasure_name(db, entry.view, ty)
        })
        .collect()
}

fn record_components(db: &dyn Db, owner: TypeId<'_>) -> Vec<vlie_item_tree::ParamItem> {
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return Vec::new();
    };
    db.lookup_file(file)
        .and_then(|source| {
            let tree = vlie_item_tree::queries::item_tree(db, source);
            vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(db))
                .map(|class| class.record_components.to_vec())
        })
        .unwrap_or_default()
}
