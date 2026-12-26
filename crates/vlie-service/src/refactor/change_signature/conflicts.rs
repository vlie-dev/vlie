// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the changed signature can clash with: another declaration of the
//! class, one it would override, and an overload a call would then mean.

use rustc_hash::FxHashSet;
use vlie_def::{ClassViewKey, MemberDeclKind, Modifiers};
use vlie_hir::MemberId;
use vlie_salsa::{Db, TypeId};

use super::call::Call;
use super::declaration::Declaration;
use super::effects::Evaluation;
use super::{Change, Refusal};
use crate::moniker::{erased_parameters, param_erasures, same_erasure};
use crate::navigation::type_decl;
use crate::references::{ReferenceKind, aliased_references, find_references_in};
use crate::signature::Call as Resolution;

/// What `parameters` has for each parameter of `declaration`, its receiver
/// first, once `change` is made.
fn changed<T>(
    declaration: &Declaration<'_>,
    change: Change<'_>,
    mut parameters: Vec<T>,
    added: T,
) -> Vec<T> {
    let receivers = usize::from(declaration.item.receiver_type.is_some());
    match change {
        Change::Remove(index) => {
            parameters.remove(index + receivers);
        }
        Change::Swap(left) => parameters.swap(left + receivers, left + receivers + 1),
        Change::Add(parameter) => parameters.insert(parameter.index + receivers, added),
    }
    parameters
}

/// The full signature and the overloads obtained by dropping defaults
/// from right to left, with extension receivers left in place.
fn projected<T: Clone>(
    parameters: Vec<T>,
    mut defaults: Vec<bool>,
    overloads: bool,
) -> Vec<Vec<T>> {
    let mut signatures = vec![parameters];
    if overloads {
        while let Some(index) = defaults.iter().rposition(|&default| default) {
            defaults.remove(index);
            let mut next = signatures.last().cloned().unwrap_or_default();
            next.remove(index);
            signatures.push(next);
        }
    }
    signatures
}

fn member_signatures<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Vec<Vec<(Option<String>, vlie_def::TypeRef)>> {
    let parameters = erased_parameters(db, view, member.owner, member.index);
    let Some(found) = type_decl(db, view, member.owner).member(db, member.index) else {
        return vec![parameters];
    };
    let MemberDeclKind::Method { params, .. } = &found.kind else {
        return vec![parameters];
    };
    let Some(receivers) = parameters.len().checked_sub(params.len()) else {
        return vec![parameters];
    };
    let defaults = std::iter::repeat_n(false, receivers)
        .chain(params.iter().map(|parameter| parameter.has_default))
        .collect();
    projected(
        parameters,
        defaults,
        found
            .annotations
            .iter()
            .any(|a| a.simple_name_is("JvmOverloads")),
    )
}

/// Whether the signature `change` gives `declaration` is free.
///
/// # Errors
///
/// What has it already.
pub(super) fn signature(declaration: &Declaration<'_>, change: Change<'_>) -> Result<(), Refusal> {
    let (db, view, owner) = (declaration.db, declaration.view, declaration.member.owner);
    let index = declaration.member.index;
    let added_type = if let Change::Add(added) = change {
        added.expected.clone()
    } else {
        vlie_def::TypeRef::Error
    };
    let added_open = crate::moniker::open_parameter_erasure(db, owner, &added_type);
    let added_erasure = crate::moniker::parameter_erasure(db, owner, index, &added_type);
    let new = changed(
        declaration,
        change,
        erased_parameters(db, view, owner, index),
        (added_erasure, added_type),
    );
    let defaults = changed(
        declaration,
        change,
        std::iter::repeat_n(false, usize::from(declaration.item.receiver_type.is_some()))
            .chain((0..declaration.parameters.len()).map(|index| declaration.has_default(index)))
            .collect(),
        true,
    );
    let signatures = projected(new, defaults.clone(), declaration.jvm_overloads());
    let name = declaration.item.name.as_str();
    let clashes = |member: MemberId<'_>| {
        let theirs = member_signatures(db, view, member);
        signatures
            .iter()
            .any(|mine| theirs.iter().any(|theirs| same_erasure(mine, theirs)))
    };
    let accessor_taken = signatures
        .iter()
        .any(|signature| accessor(declaration, signature.len()));
    let class = type_decl(db, view, owner);
    if class.is_kotlin_file_facade(db) {
        let package = crate::navigation::file_package(db, declaration.file);
        let members: Vec<_> = crate::callables::kotlin_callables(
            db,
            declaration.file,
            crate::callables::CallableLookup::Name(name),
        )
        .into_iter()
        .filter(|callable| callable.package == package)
        .filter_map(|callable| match callable.target {
            crate::callables::CallableTarget::Function(member) => Some(member),
            _ => None,
        })
        .filter(|&member| member != declaration.member)
        .collect();
        if accessor_taken || members.iter().copied().any(clashes) {
            return Err(Refusal::SignatureTaken);
        }
        if let Change::Add(added) = change {
            check_overload_calls(
                declaration,
                added,
                members.into_iter().map(|member| (view, member)),
            )?;
        }
        return Ok(());
    }
    let members: Vec<_> = methods(db, view, owner, name)
        .into_iter()
        .filter(|&member| member != declaration.member)
        .collect();
    if accessor_taken || members.iter().copied().any(clashes) {
        return Err(Refusal::SignatureTaken);
    }
    let mut other_members: Vec<_> = members.into_iter().map(|member| (view, member)).collect();
    // A type variable of either class can stand for any type.
    let new_open = changed(
        declaration,
        change,
        param_erasures(db, view, owner, index),
        added_open,
    );
    let open_signatures = projected(new_open, defaults, declaration.jvm_overloads());
    for (view, class) in crate::implementation::related_classes(db, view, owner) {
        let relatives = methods(db, view, class, name);
        let overridden = relatives.iter().copied().any(|member| {
            let theirs = member_signatures(db, view, member);
            let open = param_erasures(db, view, member.owner, member.index);
            signatures
                .iter()
                .zip(&open_signatures)
                .any(|(new, new_open)| {
                    theirs.iter().any(|theirs| {
                        same_erasure(new, theirs)
                            || theirs.len() == open.len()
                                && theirs.len() == new.len()
                                && new.iter().zip(theirs).zip(new_open.iter().zip(&open)).all(
                                    |((mine, theirs), (new_open, open))| {
                                        new_open.is_none() || open.is_none() || mine.0 == theirs.0
                                    },
                                )
                    })
                })
        });
        if overridden {
            return Err(Refusal::WouldOverride);
        }
        if matches!(change, Change::Add(_)) {
            other_members.extend(relatives.into_iter().map(|member| (view, member)));
        }
    }
    if let Change::Add(added) = change {
        check_overload_calls(declaration, added, other_members)?;
    }
    Ok(())
}

fn methods<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Vec<MemberId<'db>> {
    if let Some(items) = vlie_hir::local_or_anon_members(db, owner) {
        return (0u32..)
            .zip(items.iter())
            .filter(|(_, item)| {
                matches!(item, vlie_def::MemberItem::Method(method) if method.name.as_str() == name)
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

/// Whether the function would have the name and the parameters of an accessor:
/// a record component's, or a Kotlin property's getter or setter. An extension
/// function or property takes its receiver as the first of `parameters`.
fn accessor(declaration: &Declaration<'_>, parameters: usize) -> bool {
    let db = declaration.db;
    let name = declaration.item.name.as_str();
    let decl = type_decl(db, declaration.view, declaration.member.owner);
    if !declaration.is_kotlin() {
        return parameters == 0 && declaration.is_record_component(name);
    }
    decl.members(db).iter().any(|member| {
        let MemberDeclKind::Property {
            receiver_type_index,
            ..
        } = &member.kind
        else {
            return false;
        };
        let property = member.name.as_str();
        let receivers = usize::from(receiver_type_index.is_some());
        parameters == receivers && vlie_def::jvm_names::getter_name(property) == name
            || parameters == receivers + 1 && vlie_def::jvm_names::setter_name(property) == name
    })
}

/// Whether `call` keeps its target with `arguments` arguments.
///
/// # Errors
///
/// Another overload in scope takes as many.
pub(super) fn overload(
    evaluation: &Evaluation<'_>,
    declaration: &Declaration<'_>,
    call: &Call,
    arguments: usize,
) -> Result<(), Refusal> {
    let db = evaluation.db;
    let start =
        vlie_parser::positioning::significant_range(evaluation.root, call.node.text_range())
            .start();
    let access = crate::access::Access::at(db, evaluation.file, evaluation.root, start);
    let resolution = crate::signature::call_resolution(&access, call.node.text_range());
    let Some(Resolution::Members(found)) = resolution else {
        return Err(Refusal::UnresolvedCall);
    };
    let kotlin = evaluation.file.language(db).is_kotlin();
    if found
        .overloads
        .into_iter()
        .filter(|&member| !same_member(declaration, access.view, member))
        .any(|member| takes(db, access.view, member, arguments, kotlin))
    {
        return Err(Refusal::OtherOverload(
            declaration.item.name.as_str().into(),
        ));
    }
    Ok(())
}

/// Compare projected JVM members through their declared Kotlin function.
fn same_member<'db>(
    declaration: &Declaration<'db>,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> bool {
    let db = declaration.db;
    let vlie_def::DeclaredMember::Member { owner, index } =
        vlie_def::declared_member(db, view, member.owner, member.index)
    else {
        return false;
    };
    let member = MemberId::new(owner, index);
    member == declaration.member
        || crate::symbol::SymbolId::of_in(db, view.declared(), &vlie_hir::DefKind::Function(member))
            == crate::symbol::SymbolId::of(db, &declaration.symbol())
}

/// Refuse an insertion when a call of a sibling overload can also bind to
/// the changed function. Match argument shapes conservatively as with the
/// conflict check for the changed function's own calls.
fn check_overload_calls<'db>(
    declaration: &Declaration<'db>,
    added: &super::defaults::AddedParameter,
    members: impl IntoIterator<Item = (ClassViewKey<'db>, MemberId<'db>)>,
) -> Result<(), Refusal> {
    let db = declaration.db;
    let parameters = super::call::parameters_after_add(declaration, added);
    let java = projected(
        parameters
            .iter()
            .map(|parameter| parameter.is_vararg)
            .collect(),
        parameters
            .iter()
            .map(|parameter| parameter.has_default)
            .collect(),
        declaration.jvm_overloads(),
    );
    let receivers = usize::from(declaration.item.receiver_type.is_some());
    let continuations = usize::from(declaration.item.modifiers.contains(Modifiers::SUSPEND));
    let mut seen = FxHashSet::default();
    for (view, member) in members {
        if same_member(declaration, view, member) || !seen.insert((view, member)) {
            continue;
        }
        let symbol = vlie_hir::DefKind::Function(member);
        let references = find_references_in(db, view, &symbol, false)
            .into_iter()
            .filter(|reference| reference.kind != ReferenceKind::Import)
            .map(|reference| (reference.file, reference.range))
            .chain(aliased_references(db, &symbol));
        for (file, range) in references {
            let file = db.lookup_file(file).ok_or(Refusal::UnresolvedCall)?;
            let root = vlie_parser::queries::full_cst(db, file).cst();
            let Some(call) = root
                .covering_element(range)
                .into_token()
                .and_then(|token| Call::syntax_at(&token))
            else {
                continue;
            };
            let fits = if file.language(db).is_kotlin() {
                call.kotlin_mapping(&parameters).is_some()
            } else {
                let arguments = call.arguments.len();
                java.iter().any(|signature| {
                    let count = signature.len() + receivers + continuations;
                    arguments == count
                        || continuations == 0
                            && signature.last() == Some(&true)
                            && arguments + 1 >= count
                })
            };
            if !fits {
                continue;
            }
            let start =
                vlie_parser::positioning::significant_range(&root, call.node.text_range()).start();
            let access = crate::access::Access::at(db, file, &root, start);
            let Some(Resolution::Members(found)) =
                crate::signature::call_resolution(&access, call.node.text_range())
            else {
                return Err(Refusal::UnresolvedCall);
            };
            if found
                .overloads
                .into_iter()
                .any(|member| same_member(declaration, access.view, member))
            {
                return Err(Refusal::OtherOverload(
                    declaration.item.name.as_str().into(),
                ));
            }
        }
    }
    Ok(())
}

/// Whether `call` keeps its target within `family` when called with
/// `arguments` arguments and `new_name` (reusing `#810`'s overload check).
///
/// # Errors
/// Returns [`Refusal::UnresolvedCall`] when the call's overloads are unknown,
/// or [`Refusal::OtherOverload`] when another overload in scope can accept
/// `arguments` arguments.
pub(in crate::refactor) fn overload_for_family<'db>(
    evaluation: &Evaluation<'_>,
    family: &[vlie_hir::DefKind<'db>],
    call: &Call,
    new_name: &str,
    name_changed: bool,
    arguments: usize,
) -> Result<(), Refusal> {
    let db = evaluation.db;
    let start =
        vlie_parser::positioning::significant_range(evaluation.root, call.node.text_range())
            .start();
    let access = crate::access::Access::at(db, evaluation.file, evaluation.root, start);
    let kotlin = evaluation.file.language(db).is_kotlin();
    let family_ids: Vec<Option<crate::symbol::SymbolId>> = family
        .iter()
        .map(|sym| crate::symbol::SymbolId::of(db, sym))
        .collect();
    let is_in_family = |member: MemberId<'_>| {
        family.iter().any(|sym| {
            matches!(
                *sym,
                vlie_hir::DefKind::Function(m) | vlie_hir::DefKind::Constructor(m) if m == member
            )
        }) || {
            let fn_id = crate::symbol::SymbolId::of_in(
                db,
                access.view,
                &vlie_hir::DefKind::Function(member),
            );
            let ctor_id = crate::symbol::SymbolId::of_in(
                db,
                access.view,
                &vlie_hir::DefKind::Constructor(member),
            );
            (fn_id.is_some() && family_ids.contains(&fn_id))
                || (ctor_id.is_some() && family_ids.contains(&ctor_id))
        }
    };

    let is_constructor = family
        .iter()
        .any(|sym| matches!(sym, vlie_hir::DefKind::Constructor(_)));

    if is_constructor {
        let mut owners: Vec<TypeId<'_>> = Vec::new();
        for sym in family {
            if let vlie_hir::DefKind::Constructor(m) = *sym
                && !owners.contains(&m.owner)
            {
                owners.push(m.owner);
            }
        }
        for owner in owners {
            for member in type_decl(db, access.view, owner)
                .members(db)
                .iter()
                .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
                .map(|m| MemberId::new(owner, m.member_index))
            {
                if !is_in_family(member) && takes(db, access.view, member, arguments, kotlin) {
                    return Err(Refusal::OtherOverload(new_name.into()));
                }
            }
        }
        return Ok(());
    }

    if !name_changed {
        let resolution = crate::signature::call_resolution(&access, call.node.text_range());
        let Some(Resolution::Members(found)) = resolution else {
            return Err(Refusal::UnresolvedCall);
        };
        if found
            .overloads
            .into_iter()
            .filter(|&member| !is_in_family(member))
            .any(|member| takes(db, access.view, member, arguments, kotlin))
        {
            return Err(Refusal::OtherOverload(new_name.into()));
        }
        return Ok(());
    }

    // When the method is renamed, check whether any method named `new_name` on
    // the call's receiver hierarchy (or the family owners' hierarchies) could
    // accept `arguments` arguments.
    let mut owners: Vec<TypeId<'_>> = Vec::new();
    for sym in family {
        if let Some(owner) = crate::symbol::owner_of(sym)
            && !owners.contains(&owner)
        {
            owners.push(owner);
        }
    }
    for owner in owners {
        for class in std::iter::once(owner).chain(crate::implementation::all_supertypes(
            db,
            access.view,
            owner,
        )) {
            for member in methods(db, access.view, class, new_name) {
                if !is_in_family(member) && takes(db, access.view, member, arguments, kotlin) {
                    return Err(Refusal::OtherOverload(new_name.into()));
                }
            }
        }
    }
    Ok(())
}

/// Whether `member` can be called with `arguments` arguments, by their number.
pub(in crate::refactor) fn takes<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
    arguments: usize,
    kotlin: bool,
) -> bool {
    let (_, parameters) = crate::signature::call_parameters(db, view, member, kotlin);
    let declared = type_decl(db, view, member.owner).member(db, member.index);
    let (variadic, optional) = declared.map_or((true, true), |declared| {
        let params = match &declared.kind {
            MemberDeclKind::Method { params, .. } | MemberDeclKind::Constructor { params, .. } => {
                &params[..]
            }
            _ => &[],
        };
        (
            declared.modifiers.contains(Modifiers::VARARG) || params.iter().any(|p| p.is_vararg),
            // A class file doesn't say which Kotlin parameters have a default.
            kotlin && (params.iter().any(|p| p.has_default) || params.len() != parameters.len()),
        )
    });
    let most = parameters.len();
    arguments == most
        || variadic && arguments + 1 >= most
        || optional && (variadic || arguments < most)
}
