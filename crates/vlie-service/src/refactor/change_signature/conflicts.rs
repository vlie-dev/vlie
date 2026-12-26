// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the changed signature can clash with: another declaration of the
//! class, one it would override, and an overload a call would then mean.

use vlie_def::{MemberDeclKind, Modifiers};
use vlie_hir::MemberId;
use vlie_salsa::{Db, TypeId};

use super::call::Call;
use super::declaration::Declaration;
use super::effects::Evaluation;
use super::{Change, Refusal};
use crate::moniker::{erased_parameters, param_erasures, same_erasure};
use crate::navigation::type_decl;
use crate::signature::Call as Resolution;

/// What `parameters` has for each parameter of `declaration`, its receiver
/// first, once `change` is made.
fn changed<T>(declaration: &Declaration<'_>, change: Change, mut parameters: Vec<T>) -> Vec<T> {
    let receivers = usize::from(declaration.item.receiver_type.is_some());
    match change {
        Change::Remove(index) => {
            parameters.remove(index + receivers);
        }
        Change::Swap(left) => parameters.swap(left + receivers, left + receivers + 1),
    }
    parameters
}

/// Whether the signature `change` gives `declaration` is free.
///
/// # Errors
///
/// What has it already.
pub(super) fn signature(declaration: &Declaration<'_>, change: Change) -> Result<(), Refusal> {
    let (db, view, owner) = (declaration.db, declaration.view, declaration.member.owner);
    let index = declaration.member.index;
    let new = changed(
        declaration,
        change,
        erased_parameters(db, view, owner, index),
    );
    let name = declaration.item.name.as_str();
    let clashes = |member: MemberId<'_>| {
        same_erasure(
            &new,
            &erased_parameters(db, view, member.owner, member.index),
        )
    };
    let class = type_decl(db, view, owner);
    if class.is_kotlin_file_facade(db) {
        let package = crate::navigation::file_package(db, declaration.file);
        let taken = crate::callables::kotlin_callables(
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
        .any(|member| member != declaration.member && clashes(member));
        return if taken || accessor(declaration, new.len()) {
            Err(Refusal::SignatureTaken)
        } else {
            Ok(())
        };
    }
    if methods(db, view, owner, name)
        .into_iter()
        .any(|member| member != declaration.member && clashes(member))
        || accessor(declaration, new.len())
    {
        return Err(Refusal::SignatureTaken);
    }
    // A type variable of either class can stand for any type.
    let new_open = changed(declaration, change, param_erasures(db, view, owner, index));
    for (view, class) in crate::implementation::related_classes(db, view, owner) {
        let overridden = methods(db, view, class, name).into_iter().any(|member| {
            let theirs = erased_parameters(db, view, member.owner, member.index);
            let open = param_erasures(db, view, member.owner, member.index);
            theirs.len() == new.len()
                && (same_erasure(&new, &theirs)
                    || new.iter().zip(&theirs).zip(new_open.iter().zip(&open)).all(
                        |((mine, theirs), (new_open, open))| {
                            new_open.is_none() || open.is_none() || mine.0 == theirs.0
                        },
                    ))
        });
        if overridden {
            return Err(Refusal::WouldOverride);
        }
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
    let id = crate::symbol::SymbolId::of(db, &declaration.symbol());
    let same = |member: MemberId<'_>| {
        member == declaration.member
            || crate::symbol::SymbolId::of_in(db, access.view, &vlie_hir::DefKind::Function(member))
                == id
    };
    if found
        .overloads
        .into_iter()
        .filter(|&member| !same(member))
        .any(|member| takes(db, access.view, member, arguments, kotlin))
    {
        return Err(Refusal::OtherOverload(
            declaration.item.name.as_str().into(),
        ));
    }
    Ok(())
}

/// Whether `member` can be called with `arguments` arguments, by their number.
fn takes<'db>(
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
