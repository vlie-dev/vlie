// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the changed signature can clash with: another declaration of the
//! class, one it would override, and an overload a call would then mean.

use rustc_hash::FxHashSet;
use salsa::Database as _;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::MemberId;
use vlie_item_tree::Modifiers;
use vlie_salsa::{Db, DeclOrigin, TypeId, VlieDatabase};

use super::call::Call;
use super::declaration::Declaration;
use super::effects::Evaluation;
use super::{Change, Refusal};
use crate::implementation::ChangedMethod;
use crate::moniker::{erased_parameters, param_type_refs, same_erasure};
use crate::navigation::type_decl;
use crate::references::{ReferenceKind, aliased_references, find_references_in};
use crate::signature::Call as Resolution;

/// The erased parameters of one method.
type Erased = Vec<(Option<String>, vlie_item_tree::TypeRef)>;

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

/// `parameters`, one item for each JVM parameter of `member`, and those of
/// the overloads that `@JvmOverloads` generates for it.
pub fn member_signatures<'db, T: Clone>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
    parameters: Vec<T>,
) -> Vec<Vec<T>> {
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
pub(crate) fn signature(declaration: &Declaration<'_>, change: Change<'_>) -> Result<(), Refusal> {
    let (db, view, owner) = (declaration.db, declaration.view, declaration.member.owner);
    let index = declaration.member.index;
    let receivers = usize::from(declaration.item.receiver_type.is_some());
    let new = change.apply(
        receivers,
        erased_parameters(db, view, owner, index),
        |added| {
            let erasure = crate::moniker::parameter_erasure(db, owner, index, &added.expected);
            (erasure, added.expected.clone())
        },
    );
    if constructors(declaration)
        .iter()
        .any(|constructor| same_erasure(&new, constructor))
    {
        return Err(Refusal::SignatureTaken);
    }
    let defaults = change.apply(
        receivers,
        std::iter::repeat_n(false, receivers)
            .chain((0..declaration.parameters.len()).map(|index| declaration.has_default(index)))
            .collect(),
        |_| true,
    );
    let signatures = projected(new, defaults.clone(), declaration.jvm_overloads());
    let name = declaration.item.name.as_str();
    let clashes = |member: MemberId<'_>| {
        let theirs = erased_parameters(db, view, member.owner, member.index);
        let theirs = member_signatures(db, view, member, theirs);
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
        return check_overload_calls(
            declaration,
            change,
            members.into_iter().map(|member| (view, member)),
        );
    }
    let members: Vec<_> = methods(db, view, owner, name)
        .into_iter()
        .filter(|&member| member != declaration.member)
        .collect();
    if accessor_taken || members.iter().copied().any(clashes) {
        return Err(Refusal::SignatureTaken);
    }
    let mut other_members: Vec<_> = members.into_iter().map(|member| (view, member)).collect();
    let types = change.apply(
        receivers,
        param_type_refs(db, view, owner, index),
        |added| added.expected.clone(),
    );
    let types = projected(types, defaults, declaration.jvm_overloads());
    let changed = ChangedMethod::new(db, view, declaration.member, &types);
    for (view, class) in crate::implementation::related_classes(db, view, owner) {
        db.unwind_if_revision_cancelled();
        let relatives = methods(db, view, class, name);
        let overridden = relatives.iter().any(|&member| {
            let theirs = param_type_refs(db, view, member.owner, member.index);
            changed.collides(view, member, &member_signatures(db, view, member, theirs))
        });
        if overridden {
            return Err(Refusal::WouldOverride);
        }
        other_members.extend(relatives.into_iter().map(|member| (view, member)));
    }
    check_overload_calls(declaration, change, other_members)
}

/// The parameters of each constructor that shares a scope with a Kotlin
/// function of its class's name. Kotlin calls the two alike, so no two of
/// them take the same parameters.
fn constructors(declaration: &Declaration<'_>) -> Vec<Erased> {
    let (db, view, owner) = (declaration.db, declaration.view, declaration.member.owner);
    if !declaration.is_kotlin() || declaration.item.receiver_type.is_some() {
        return Vec::new();
    }
    let name = declaration.item.name.as_str();
    let class = if type_decl(db, view, owner).is_kotlin_file_facade(db) {
        let package = crate::navigation::file_package(db, declaration.file);
        vlie_declaration_index::ScopedTypeIndex::new(db, declaration.file.file_id(db))
            .lookup(&package, name)
            .first()
            .copied()
    } else {
        vlie_declaration_index::declared_nested_type_id_in(db, view, owner, name)
    };
    // A class of another module declares nothing in this one's scope.
    let Some(class) = class.filter(|class| matches!(class.origin(db), DeclOrigin::Source(_)))
    else {
        return Vec::new();
    };
    let decl = type_decl(db, view, class);
    if !decl.kind(db).is_class_like() {
        return Vec::new();
    }
    let members = decl.members(db);
    let mut declared = members
        .iter()
        .filter(|member| matches!(member.kind, MemberDeclKind::Constructor { .. }))
        .peekable();
    if declared.peek().is_none() {
        return vec![Vec::new()];
    }
    declared
        .filter(|constructor| constructor.visibility != vlie_item_tree::Visibility::Private)
        .map(|constructor| erased_parameters(db, view, class, constructor.member_index))
        .collect()
}

/// The methods that `owner` itself declares by `name`.
pub fn methods<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    owner: TypeId<'db>,
    name: &str,
) -> Vec<MemberId<'db>> {
    if let Some(items) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return (0u32..)
            .zip(items.iter())
            .filter(|(_, item)| {
                matches!(item, vlie_item_tree::MemberItem::Method(method) if method.name.as_str() == name)
            })
            .map(|(index, _)| MemberId::new(owner, index))
            .collect();
    }
    type_decl(db, view, owner)
        .members_by_name(db, &vlie_item_tree::Name::new(name))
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
        parameters == receivers && vlie_item_tree::jvm_names::getter_name(property) == name
            || parameters == receivers + 1
                && vlie_item_tree::jvm_names::setter_name(property) == name
    })
}

/// Whether `call` keeps its target with `arguments` arguments.
///
/// # Errors
///
/// Another overload in scope takes as many.
pub fn overload(
    evaluation: &Evaluation<'_>,
    declaration: &Declaration<'_>,
    call: &Call,
    arguments: usize,
) -> Result<(), Refusal> {
    let db = evaluation.db;
    let start =
        vlie_parse_queries::positioning::significant_range(evaluation.root, call.node.text_range())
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
    let vlie_declaration_index::DeclaredMember::Member { owner, index } =
        vlie_declaration_index::declared_member(db, view, member.owner, member.index)
    else {
        return false;
    };
    let member = MemberId::new(owner, index);
    member == declaration.member
        || crate::symbol::SymbolId::of_in(
            db,
            view.declared(),
            &vlie_hir_queries::DefKind::Function(member),
        ) == crate::symbol::SymbolId::of(db, &declaration.symbol())
}

/// Refuse `change` when a call of a sibling overload can also bind to the
/// changed function. Match argument shapes conservatively as with the
/// conflict check for the changed function's own calls.
fn check_overload_calls<'db>(
    declaration: &Declaration<'db>,
    change: Change<'_>,
    members: impl IntoIterator<Item = (ClassViewKey<'db>, MemberId<'db>)>,
) -> Result<(), Refusal> {
    let db = declaration.db;
    let parameters = super::call::parameters_after(declaration, change);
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
    // How many arguments the changed function takes. Finding the calls of an
    // overload that never takes as many would search the workspace in vain.
    let variadic = parameters.iter().any(|parameter| parameter.is_vararg);
    let fewest = parameters
        .iter()
        .filter(|parameter| !parameter.has_default && !parameter.is_vararg)
        .count();
    let hidden = receivers + continuations;
    let shares_count = |view, member| {
        variadic
            || (fewest..=parameters.len()).any(|count| {
                takes(db, view, member, count, true)
                    || takes(db, view, member, count + hidden, false)
            })
    };
    let mut seen = FxHashSet::default();
    for (view, member) in members {
        if same_member(declaration, view, member)
            || !seen.insert((view, member))
            || !shares_count(view, member)
        {
            continue;
        }
        let symbol = vlie_hir_queries::DefKind::Function(member);
        let references = find_references_in(db, view, &symbol, false)
            .into_iter()
            .filter(|reference| reference.kind != ReferenceKind::Import)
            .map(|reference| (reference.file, reference.range))
            .chain(aliased_references(db, &symbol));
        for (file, range) in references {
            let file = db.lookup_file(file).ok_or(Refusal::UnresolvedCall)?;
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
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
                vlie_parse_queries::positioning::significant_range(&root, call.node.text_range())
                    .start();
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

/// The methods outside `family` that `call` could mean by the number of its
/// arguments, once it has `arguments` of them and calls `new_name`.
///
/// # Errors
/// Returns [`Refusal::UnresolvedCall`] when the call's overloads are unknown.
pub fn rivals_of_family<'db>(
    db: &'db VlieDatabase,
    evaluation: &Evaluation<'_>,
    family: &[vlie_hir_queries::DefKind<'db>],
    call: &Call,
    new_name: &str,
    name_changed: bool,
    arguments: usize,
) -> Result<Vec<MemberId<'db>>, Refusal> {
    let start =
        vlie_parse_queries::positioning::significant_range(evaluation.root, call.node.text_range())
            .start();
    let access = crate::access::Access::at(db, evaluation.file, evaluation.root, start);
    let kotlin = evaluation.file.language(db).is_kotlin();
    let family_ids: Vec<Option<crate::symbol::SymbolId>> = family
        .iter()
        .map(|sym| crate::symbol::SymbolId::of(db, sym))
        .collect();
    let is_in_family = |member: MemberId<'db>| {
        family.iter().any(|sym| {
            matches!(
                *sym,
                vlie_hir_queries::DefKind::Function(m) | vlie_hir_queries::DefKind::Constructor(m) if m == member
            )
        }) || {
            let fn_id = crate::symbol::SymbolId::of_in(
                db,
                access.view,
                &vlie_hir_queries::DefKind::Function(member),
            );
            let ctor_id = crate::symbol::SymbolId::of_in(
                db,
                access.view,
                &vlie_hir_queries::DefKind::Constructor(member),
            );
            (fn_id.is_some() && family_ids.contains(&fn_id))
                || (ctor_id.is_some() && family_ids.contains(&ctor_id))
        }
    };

    let is_rival = |&member: &MemberId<'db>| {
        !is_in_family(member) && takes(db, access.view, member, arguments, kotlin)
    };

    let is_constructor = family
        .iter()
        .any(|sym| matches!(sym, vlie_hir_queries::DefKind::Constructor(_)));

    if is_constructor {
        let mut owners: Vec<TypeId<'_>> = Vec::new();
        for sym in family {
            if let vlie_hir_queries::DefKind::Constructor(m) = *sym
                && !owners.contains(&m.owner)
            {
                owners.push(m.owner);
            }
        }
        let mut rivals = Vec::new();
        for owner in owners {
            rivals.extend(
                type_decl(db, access.view, owner)
                    .members(db)
                    .iter()
                    .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
                    .map(|m| MemberId::new(owner, m.member_index))
                    .filter(is_rival),
            );
        }
        return Ok(rivals);
    }

    if !name_changed {
        let resolution = crate::signature::call_resolution(&access, call.node.text_range());
        let Some(Resolution::Members(found)) = resolution else {
            return Err(Refusal::UnresolvedCall);
        };
        return Ok(found.overloads.into_iter().filter(is_rival).collect());
    }

    // A subclass the call is made on can declare more methods named `new_name`
    // than the family's classes.
    let mut owners = match super::effects::receiver_class(db, evaluation, &call.callee) {
        Some(class) => vec![class],
        None => access.classes.clone(),
    };
    owners.extend(
        family
            .iter()
            .filter_map(vlie_analysis_symbols::symbol::owner_of),
    );
    let mut seen = FxHashSet::default();
    owners.retain(|&owner| seen.insert(owner));
    let mut rivals = Vec::new();
    for owner in owners {
        for class in std::iter::once(owner).chain(crate::implementation::all_supertypes(
            db,
            access.view,
            owner,
        )) {
            rivals.extend(
                methods(db, access.view, class, new_name)
                    .into_iter()
                    .filter(is_rival),
            );
        }
    }
    Ok(rivals)
}

/// Whether `member` can be called with `arguments` arguments, by their number.
pub fn takes<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    member: MemberId<'db>,
    arguments: usize,
    kotlin: bool,
) -> bool {
    let (_, parameters) =
        vlie_ide_declaration_rendering::render::call_parameters(db, view, member, kotlin);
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
