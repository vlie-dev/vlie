// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolving `ChangeSignatureOptions` against a target declaration's current
//! signature into a validated [`ResolvedSignature`].

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::JavaVersion;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::ast::java::make::NameContext;
use vlie_salsa::Db;
use vlie_type_model::{Type, TypeKind};

use super::after::After;
use super::clash::{ParamSource, ResolvedParam, ResolvedReturn, ResolvedSignature};
use super::default_expr::{ResolvedDefault, applied, is_checked_exception};
use super::family::{FamilyMember, member_constructor_item, member_function_item};
use super::options::{
    ChangeSignatureOptions, CurrentSignature, OPT_PARAMETERS, OPT_RETURN_TYPE, OPT_THROWS,
    ParameterChange, check_java_identifier, parse_java_type,
};
use crate::refactor::change_signature::Refusal;

pub(super) fn resolve_signature<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
) -> Result<ResolvedSignature<'db>, Refusal> {
    let release = vlie_salsa::resolve_target_versions(db, primary.file.file_id(db)).java;
    let fim = vlie_name_resolution::file_import_map(db, primary.file);

    let (new_name, name_changed) = resolve_name(current, options, release)?;
    let old_is_void = !current.is_constructor && current.return_type.as_deref() == Some("void");
    let old_return_type = resolve_old_return_type(db, &fim, primary, old_is_void);
    let return_type = resolve_return_type(db, &fim, primary, current, options)
        .map_err(|err| under(OPT_RETURN_TYPE, err))?;
    let access = options.access.filter(|&a| a != current.access);

    let old_param_varargs: Vec<bool> = current.params.iter().map(|p| p.is_vararg).collect();
    let old_param_types: Vec<Option<Type<'db>>> = existing_item_type_refs(db, primary)
        .iter()
        .zip(&old_param_varargs)
        .map(|(written, &is_vararg)| {
            let (owner, index) = (primary.owner, primary.member.index);
            let ty =
                vlie_inference_bodies::resolve_member_type_ref(db, &fim, owner, index, written)?;
            // The declaration of `T...` has the type `T[]`.
            match ty.kind(db) {
                TypeKind::Array(element) if is_vararg => Some(*element),
                _ => Some(ty),
            }
        })
        .collect();

    let params = resolve_params(db, &fim, primary, current, options, release)
        .map_err(|err| under(OPT_PARAMETERS, err))?;
    let kept_in_place = params.len() == current.params.len()
        && params.iter().enumerate().all(
            |(index, param)| matches!(param.source, ParamSource::Existing(old) if old == index),
        );
    let call_args_changed = !kept_in_place || params.iter().any(|param| param.vararg_changed);
    let param_types_changed = params.len() != current.params.len()
        || params
            .iter()
            .any(|param| param.type_changed || param.vararg_changed);
    let params_changed =
        call_args_changed || param_types_changed || params.iter().any(|param| param.name_changed);
    let throws = resolve_throws(db, &fim, primary, current, options)
        .map_err(|err| under(OPT_THROWS, err))?;

    if !name_changed
        && return_type.is_none()
        && access.is_none()
        && !params_changed
        && throws.declared.is_none()
    {
        return Err(Refusal::NoChange);
    }

    let shape_changed = call_args_changed || param_types_changed || return_type.is_some();

    Ok(ResolvedSignature {
        primary_file: primary.file.file_id(db),
        primary_owner: primary.owner,
        primary_index: primary.member.index,
        old_name: current.name.clone(),
        new_name,
        name_changed,
        is_constructor: current.is_constructor,
        old_access: current.access,
        return_type,
        old_return_type,
        old_is_void,
        access,
        old_param_count: current.params.len(),
        old_param_names: current.params.iter().map(|p| p.name.clone()).collect(),
        old_param_types,
        old_param_varargs,
        params,
        params_changed,
        call_args_changed,
        param_types_changed,
        shape_changed,
        throws: throws.declared,
        added_checked_exceptions: throws.added_checked,
        removed_checked_exceptions: throws.removed_checked,
        keep_delegating_overload: options.keep_delegating_overload,
        side_effect_policy: options.side_effect_policy,
        after: After::default(),
    })
}

/// `refusal` with the option `key` that it is about.
fn under(key: &str, refusal: Refusal) -> Refusal {
    match refusal {
        Refusal::InvalidOption(reason) => {
            Refusal::InvalidOption(format_smolstr!("`{key}`: {reason}"))
        }
        other => other,
    }
}

fn resolve_name(
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
    release: JavaVersion,
) -> Result<(SmolStr, bool), Refusal> {
    match &options.name {
        Some(name) if name.as_str() != current.name.as_str() => {
            if current.is_constructor {
                return Err(Refusal::InvalidOption(SmolStr::new_static(
                    "cannot rename a constructor via change signature",
                )));
            }
            check_java_identifier(name, release, NameContext::Ordinary)?;
            Ok((name.clone(), true))
        }
        _ => Ok((current.name.clone(), false)),
    }
}

fn resolve_old_return_type<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    primary: &FamilyMember<'db>,
    old_is_void: bool,
) -> Option<Type<'db>> {
    if primary.is_constructor || old_is_void {
        return None;
    }
    let item = member_function_item(db, primary.member)?;
    let ret_ref = item.return_type?;
    vlie_inference_bodies::resolve_member_type_ref(
        db,
        fim,
        primary.owner,
        primary.member.index,
        &ret_ref,
    )
}

fn resolve_return_type<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    primary: &FamilyMember<'db>,
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
) -> Result<Option<ResolvedReturn<'db>>, Refusal> {
    let Some(ret) = &options.return_type else {
        return Ok(None);
    };
    if current.is_constructor {
        return Err(Refusal::InvalidOption(SmolStr::new_static(
            "a constructor has no return type",
        )));
    }
    let trimmed = ret.trim();
    if current.return_type.as_deref() == Some(trimmed) {
        return Ok(None);
    }
    if trimmed == "void" {
        return Ok(Some(ResolvedReturn::Void));
    }
    let (type_ref, _) = parse_java_type(trimmed).ok_or_else(|| {
        Refusal::InvalidOption(format_smolstr!("invalid return type `{trimmed}`"))
    })?;
    let semantic = resolve_type_in_member(db, fim, primary, &type_ref, trimmed)?;
    Ok(Some(ResolvedReturn::Type(semantic)))
}

/// Reads the new parameter list, or the old one where the options have none.
fn resolve_params<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    primary: &FamilyMember<'db>,
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
    release: JavaVersion,
) -> Result<Vec<ResolvedParam<'db>>, Refusal> {
    let kept: Vec<ParameterChange>;
    let changes = if let Some(changes) = &options.parameters {
        changes
    } else {
        kept = (0..current.params.len())
            .map(|old_index| ParameterChange::Existing {
                old_index,
                new_type: None,
                new_name: None,
                is_vararg: None,
            })
            .collect();
        &kept
    };
    let in_member = |raw: &str| {
        let (written, _) = parse_java_type(raw).ok_or_else(|| {
            Refusal::InvalidOption(format_smolstr!("invalid parameter type `{raw}`"))
        })?;
        resolve_type_in_member(db, fim, primary, &written, raw)
    };
    let mut seen_old: FxHashSet<usize> = FxHashSet::default();
    let mut seen_names: FxHashSet<SmolStr> = FxHashSet::default();
    let mut resolved = Vec::with_capacity(changes.len());
    for change in changes {
        let param = match change {
            ParameterChange::Existing {
                old_index,
                new_type,
                new_name,
                is_vararg,
            } => {
                let old = current.params.get(*old_index).ok_or_else(|| {
                    Refusal::InvalidOption(format_smolstr!(
                        "parameter index #{old_index} out of range"
                    ))
                })?;
                if !seen_old.insert(*old_index) {
                    return Err(Refusal::InvalidOption(format_smolstr!(
                        "duplicate parameter index #{old_index}"
                    )));
                }
                let name = new_name.clone().unwrap_or_else(|| old.name.clone());
                let is_vararg = is_vararg.unwrap_or(old.is_vararg);
                let semantic_type = new_type
                    .as_deref()
                    .filter(|raw| *raw != old.ty.as_str())
                    .map(in_member)
                    .transpose()?;
                ResolvedParam {
                    source: ParamSource::Existing(*old_index),
                    name_changed: name != old.name,
                    name,
                    type_changed: semantic_type.is_some(),
                    semantic_type,
                    vararg_changed: is_vararg != old.is_vararg,
                    is_vararg,
                }
            }
            ParameterChange::Added {
                ty,
                name,
                default_value,
                is_vararg,
            } => {
                let semantic = in_member(ty)?;
                let default = if *is_vararg && default_value.trim().is_empty() {
                    None
                } else {
                    Some(Box::new(ResolvedDefault::parse_and_check(
                        db,
                        primary,
                        default_value,
                        semantic,
                    )?))
                };
                ResolvedParam {
                    source: ParamSource::Added { default },
                    name: name.clone(),
                    semantic_type: Some(semantic),
                    is_vararg: *is_vararg,
                    type_changed: true,
                    vararg_changed: false,
                    name_changed: true,
                }
            }
        };
        if param.name_changed {
            check_java_identifier(&param.name, release, NameContext::Ordinary)?;
        }
        if !seen_names.insert(param.name.clone()) {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "duplicate parameter name `{}`",
                param.name
            )));
        }
        resolved.push(param);
    }
    if resolved
        .iter()
        .take(resolved.len().saturating_sub(1))
        .any(|param| param.is_vararg)
    {
        return Err(Refusal::InvalidOption(SmolStr::new_static(
            "varargs parameter must be the last parameter",
        )));
    }
    Ok(resolved)
}

/// A `throws` clause as the change asks for it.
#[derive(Default)]
struct ResolvedThrows<'db> {
    /// The new clause, or `None` where it stays.
    declared: Option<Vec<Type<'db>>>,
    added_checked: Vec<(Type<'db>, SmolStr)>,
    removed_checked: Vec<Type<'db>>,
}

fn resolve_throws<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    primary: &FamilyMember<'db>,
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
) -> Result<ResolvedThrows<'db>, Refusal> {
    let Some(list) = options
        .throws
        .as_ref()
        .filter(|list| **list != current.throws)
    else {
        return Ok(ResolvedThrows::default());
    };
    let old: Vec<Type<'db>> = current
        .throws
        .iter()
        .filter_map(|raw| {
            let (written, _) = parse_java_type(raw)?;
            vlie_inference_bodies::resolve_member_type_ref(
                db,
                fim,
                primary.owner,
                primary.member.index,
                &written,
            )
        })
        .collect();
    let extends = |sub, sup| super::exceptions::extends(db, primary.view, sub, sup);
    let throwable =
        vlie_declaration_index::resolve_type_id_in_view(db, primary.view, "java.lang", "Throwable")
            .map(|class| applied(db, class));
    let mut resolved = ResolvedThrows::default();
    let mut declared = Vec::with_capacity(list.len());
    for raw in list {
        let (written, _) = parse_java_type(raw).ok_or_else(|| {
            Refusal::InvalidOption(format_smolstr!("invalid exception type `{raw}`"))
        })?;
        let ty = resolve_type_in_member(db, fim, primary, &written, raw)?;
        // Primitive, array, and void types can never be thrown (JLS 8.4.6).
        if matches!(
            ty.kind(db),
            TypeKind::Primitive(_) | TypeKind::Array(_) | TypeKind::Unit
        ) {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "`{raw}` is no exception; name a subclass of `Throwable`"
            )));
        }
        // A type variable's bound is an exception, or the code has an error.
        let class = matches!(ty.kind(db), TypeKind::Applied { .. });
        if class && throwable.is_some_and(|throwable| !extends(ty, throwable)) {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "`{raw}` is no exception; name a subclass of `Throwable`"
            )));
        }
        if is_checked_exception(db, primary.view, ty) && !old.iter().any(|&old| extends(ty, old)) {
            resolved.added_checked.push((ty, raw.clone()));
        }
        declared.push(ty);
    }
    resolved.removed_checked = old
        .into_iter()
        .filter(|&old| {
            is_checked_exception(db, primary.view, old)
                && !declared.iter().any(|&new| extends(old, new))
        })
        .collect();
    resolved.declared = Some(declared);
    Ok(resolved)
}

fn resolve_type_in_member<'db>(
    db: &'db dyn Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    entry: &FamilyMember<'db>,
    type_ref: &TypeRef,
    raw: &str,
) -> Result<Type<'db>, Refusal> {
    vlie_inference_bodies::resolve_member_type_ref(
        db,
        fim,
        entry.owner,
        entry.member.index,
        type_ref,
    )
    .ok_or_else(|| {
        Refusal::InvalidOption(format_smolstr!("type `{raw}` does not resolve in scope"))
    })
}

fn existing_item_type_refs(db: &dyn Db, entry: &FamilyMember<'_>) -> Vec<TypeRef> {
    if entry.is_constructor {
        member_constructor_item(db, entry.member)
            .map(|c| c.params.into_iter().map(|p| p.type_ref).collect())
            .unwrap_or_default()
    } else {
        member_function_item(db, entry.member)
            .map(|f| f.params.into_iter().map(|p| p.type_ref).collect())
            .unwrap_or_default()
    }
}
