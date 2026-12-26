// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolving `ChangeSignatureOptions` against a target declaration's current
//! signature into a validated [`ResolvedSignature`].

use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::JavaVersion;
use vlie_def::{Modifiers, TypeRef};
use vlie_salsa::Db;
use vlie_types::Type;

use super::calls::OldParamsMeta;
use super::clash::{ParamSource, ResolvedParam, ResolvedReturn, ResolvedSignature};
use super::default_expr::{ResolvedDefault, is_checked_exception};
use super::family::{FamilyMember, member_constructor_item, member_function_item};
use super::options::{
    ChangeSignatureOptions, CurrentSignature, ParameterChange, check_java_identifier,
    parse_java_type,
};
use crate::refactor::change_signature::Refusal;

pub(super) fn resolve_signature<'db>(
    db: &'db dyn Db,
    primary: &FamilyMember<'db>,
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
) -> Result<ResolvedSignature<'db>, Refusal> {
    let release = vlie_salsa::resolve_target_versions(db, primary.file.file_id(db)).java;
    let fim = vlie_resolve::file_import_map(db, primary.file);

    let (new_name, name_changed) = resolve_name(current, options, release)?;
    let old_is_void = !current.is_constructor && current.return_type.as_deref() == Some("void");
    let old_return_type = resolve_old_return_type(db, &fim, primary, old_is_void);
    let return_type =
        resolve_return_type(db, &fim, primary, current, options).map_err(|err| match err {
            Refusal::InvalidOption(reason) => Refusal::InvalidOption(format_smolstr!(
                "`{}`: {reason}",
                super::options::OPT_RETURN_TYPE
            )),
            other => other,
        })?;
    let access = options.access.filter(|&a| a != current.access);

    let old_item_params = existing_item_type_refs(db, primary);
    let old_param_types: Vec<Option<Type<'db>>> = old_item_params
        .iter()
        .map(|tr| {
            vlie_infer::resolve_member_type_ref(db, &fim, primary.owner, primary.member.index, tr)
        })
        .collect();
    let old_param_varargs: Vec<bool> = current.params.iter().map(|p| p.is_vararg).collect();

    let params_res = resolve_params(
        db,
        &fim,
        primary,
        current,
        options,
        &old_item_params,
        release,
    )
    .map_err(|err| match err {
        Refusal::InvalidOption(reason) => Refusal::InvalidOption(format_smolstr!(
            "`{}`: {reason}",
            super::options::OPT_PARAMETERS
        )),
        other => other,
    })?;
    let (throws, added_checked_exceptions) = resolve_throws(db, &fim, primary, current, options)
        .map_err(|err| match err {
            Refusal::InvalidOption(reason) => Refusal::InvalidOption(format_smolstr!(
                "`{}`: {reason}",
                super::options::OPT_THROWS
            )),
            other => other,
        })?;

    if !name_changed
        && return_type.is_none()
        && access.is_none()
        && !params_res.params_changed
        && throws.is_none()
    {
        return Err(Refusal::NoChange);
    }

    let shape_changed =
        params_res.call_args_changed || params_res.param_types_changed || return_type.is_some();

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
        old_param_types,
        old_param_varargs,
        params: params_res.params,
        params_changed: params_res.params_changed,
        call_args_changed: params_res.call_args_changed,
        param_types_changed: params_res.param_types_changed,
        shape_changed,
        throws,
        added_checked_exceptions,
        keep_delegating_overload: options.keep_delegating_overload,
        side_effect_policy: options.side_effect_policy,
    })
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
            let _ = check_java_identifier(
                name,
                release,
                vlie_parser::ast::java::make::NameContext::Ordinary,
            )?;
            Ok((name.clone(), true))
        }
        _ => Ok((current.name.clone(), false)),
    }
}

fn resolve_old_return_type<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    primary: &FamilyMember<'db>,
    old_is_void: bool,
) -> Option<Type<'db>> {
    if primary.is_constructor || old_is_void {
        return None;
    }
    let item = member_function_item(db, primary.member)?;
    let ret_ref = item.return_type?;
    vlie_infer::resolve_member_type_ref(db, fim, primary.owner, primary.member.index, &ret_ref)
}

fn resolve_return_type<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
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
    Ok(Some(ResolvedReturn::Type { semantic, type_ref }))
}

struct ResolvedParamsResult<'db> {
    params: Vec<ResolvedParam<'db>>,
    params_changed: bool,
    call_args_changed: bool,
    param_types_changed: bool,
}

fn resolve_params<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    primary: &FamilyMember<'db>,
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
    old_item_params: &[TypeRef],
    release: JavaVersion,
) -> Result<ResolvedParamsResult<'db>, Refusal> {
    let Some(changes) = &options.parameters else {
        let params = current
            .params
            .iter()
            .enumerate()
            .map(|(i, orig)| ResolvedParam {
                source: ParamSource::Existing(i),
                name: orig.name.clone(),
                semantic_type: None,
                type_ref: old_item_params.get(i).cloned().unwrap_or(TypeRef::Error),
                is_vararg: orig.is_vararg,
                type_changed: false,
                vararg_changed: false,
                name_changed: false,
            })
            .collect();
        return Ok(ResolvedParamsResult {
            params,
            params_changed: false,
            call_args_changed: false,
            param_types_changed: false,
        });
    };

    let mut seen_old: FxHashSet<usize> = FxHashSet::default();
    let mut seen_names: FxHashSet<SmolStr> = FxHashSet::default();
    let mut resolved = Vec::with_capacity(changes.len());
    let mut params_changed = false;
    let mut call_args_changed = false;
    let mut param_types_changed = false;

    for (new_idx, change) in changes.iter().enumerate() {
        match change {
            ParameterChange::Existing {
                old_index,
                new_type,
                new_name,
                is_vararg,
            } => {
                let orig = current.params.get(*old_index).ok_or_else(|| {
                    Refusal::InvalidOption(format_smolstr!(
                        "parameter index #{old_index} out of range"
                    ))
                })?;
                if !seen_old.insert(*old_index) {
                    return Err(Refusal::InvalidOption(format_smolstr!(
                        "duplicate parameter index #{old_index}"
                    )));
                }
                let final_name = new_name.clone().unwrap_or_else(|| orig.name.clone());
                let name_changed = final_name != orig.name;
                if name_changed {
                    let _ = check_java_identifier(
                        &final_name,
                        release,
                        vlie_parser::ast::java::make::NameContext::Ordinary,
                    )?;
                    params_changed = true;
                }
                if !seen_names.insert(final_name.clone()) {
                    return Err(Refusal::InvalidOption(format_smolstr!(
                        "duplicate parameter name `{final_name}`"
                    )));
                }
                let final_vararg = is_vararg.unwrap_or(orig.is_vararg);
                let vararg_changed = final_vararg != orig.is_vararg;
                if vararg_changed {
                    params_changed = true;
                    call_args_changed = true;
                    param_types_changed = true;
                }
                if *old_index != new_idx {
                    params_changed = true;
                    call_args_changed = true;
                }
                let (type_ref, semantic_type, type_changed) = if let Some(raw) =
                    new_type.as_deref().filter(|t| *t != orig.ty.as_str())
                {
                    let (tr, _) = parse_java_type(raw).ok_or_else(|| {
                        Refusal::InvalidOption(format_smolstr!("invalid parameter type `{raw}`"))
                    })?;
                    let sem = resolve_type_in_member(db, fim, primary, &tr, raw)?;
                    params_changed = true;
                    param_types_changed = true;
                    (tr, Some(sem), true)
                } else {
                    let tr = old_item_params
                        .get(*old_index)
                        .cloned()
                        .unwrap_or(TypeRef::Error);
                    (tr, None, false)
                };
                resolved.push(ResolvedParam {
                    source: ParamSource::Existing(*old_index),
                    name: final_name,
                    semantic_type,
                    type_ref,
                    is_vararg: final_vararg,
                    type_changed,
                    vararg_changed,
                    name_changed,
                });
            }
            ParameterChange::Added {
                ty,
                name,
                default_value,
                is_vararg,
            } => {
                let _ = check_java_identifier(
                    name,
                    release,
                    vlie_parser::ast::java::make::NameContext::Ordinary,
                )?;
                if !seen_names.insert(name.clone()) {
                    return Err(Refusal::InvalidOption(format_smolstr!(
                        "duplicate parameter name `{name}`"
                    )));
                }
                let (tr, _) = parse_java_type(ty).ok_or_else(|| {
                    Refusal::InvalidOption(format_smolstr!("invalid parameter type `{ty}`"))
                })?;
                let sem = resolve_type_in_member(db, fim, primary, &tr, ty)?;
                let default = if *is_vararg && default_value.trim().is_empty() {
                    None
                } else {
                    Some(ResolvedDefault::parse_and_check(
                        db,
                        primary,
                        default_value,
                        Some(sem),
                    )?)
                };
                params_changed = true;
                call_args_changed = true;
                param_types_changed = true;
                resolved.push(ResolvedParam {
                    source: ParamSource::Added { default },
                    name: name.clone(),
                    semantic_type: Some(sem),
                    type_ref: tr,
                    is_vararg: *is_vararg,
                    type_changed: true,
                    vararg_changed: false,
                    name_changed: false,
                });
            }
        }
    }

    if seen_old.len() != current.params.len() {
        params_changed = true;
        call_args_changed = true;
        param_types_changed = true;
    }
    if resolved
        .iter()
        .take(resolved.len().saturating_sub(1))
        .any(|p| p.is_vararg)
    {
        return Err(Refusal::InvalidOption(SmolStr::new_static(
            "varargs parameter must be the last parameter",
        )));
    }

    Ok(ResolvedParamsResult {
        params: resolved,
        params_changed,
        call_args_changed,
        param_types_changed,
    })
}

type ResolvedThrows<'db> = (
    Option<Vec<(Type<'db>, TypeRef, SmolStr)>>,
    Vec<(Type<'db>, SmolStr)>,
);

fn resolve_throws<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    primary: &FamilyMember<'db>,
    current: &CurrentSignature,
    options: &ChangeSignatureOptions,
) -> Result<ResolvedThrows<'db>, Refusal> {
    let Some(list) = &options.throws else {
        return Ok((None, Vec::new()));
    };
    if list == &current.throws {
        return Ok((None, Vec::new()));
    }
    let old_throws: Vec<Type<'db>> = current
        .throws
        .iter()
        .filter_map(|raw| {
            let (tr, _) = parse_java_type(raw)?;
            vlie_infer::resolve_member_type_ref(db, fim, primary.owner, primary.member.index, &tr)
        })
        .collect();
    let mut checker = vlie_infer::SubtypeChecker::new(db, primary.view);
    let mut resolved = Vec::with_capacity(list.len());
    let mut added_checked = Vec::new();

    for raw in list {
        let (tr, _) = parse_java_type(raw).ok_or_else(|| {
            Refusal::InvalidOption(format_smolstr!("invalid exception type `{raw}`"))
        })?;
        let sem = resolve_type_in_member(db, fim, primary, &tr, raw)?;
        let already_covered = old_throws
            .iter()
            .any(|&old_ty| checker.is_subtype(sem, old_ty));
        if !already_covered && is_checked_exception(db, primary.view, sem) {
            added_checked.push((sem, raw.clone()));
        }
        resolved.push((sem, tr, raw.clone()));
    }
    Ok((Some(resolved), added_checked))
}

fn resolve_type_in_member<'db>(
    db: &'db dyn Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    entry: &FamilyMember<'db>,
    type_ref: &TypeRef,
    raw: &str,
) -> Result<Type<'db>, Refusal> {
    vlie_infer::resolve_member_type_ref(db, fim, entry.owner, entry.member.index, type_ref)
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

pub(super) fn build_old_params_meta<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    current: &CurrentSignature,
) -> OldParamsMeta<'db> {
    let fim = vlie_resolve::file_import_map(db, entry.file);
    let type_refs = existing_item_type_refs(db, entry);
    let (is_vararg, is_primitive): (Vec<bool>, Vec<bool>) = if entry.is_constructor {
        let params = member_constructor_item(db, entry.member)
            .map(|c| c.params)
            .unwrap_or_default();
        params
            .iter()
            .map(|p| {
                let vararg = p.modifiers.contains(Modifiers::VARARG);
                let prim = !vararg && matches!(p.type_ref.unannotated(), TypeRef::Primitive(_));
                (vararg, prim)
            })
            .unzip()
    } else {
        let params = member_function_item(db, entry.member)
            .map(|f| f.params)
            .unwrap_or_default();
        params
            .iter()
            .map(|p| {
                let vararg = p.modifiers.contains(Modifiers::VARARG);
                let prim = !vararg && matches!(p.type_ref.unannotated(), TypeRef::Primitive(_));
                (vararg, prim)
            })
            .unzip()
    };
    let types = type_refs
        .iter()
        .map(|tr| {
            vlie_infer::resolve_member_type_ref(db, &fim, entry.owner, entry.member.index, tr)
        })
        .collect();
    OldParamsMeta {
        names: current.params.iter().map(|p| p.name.clone()).collect(),
        is_vararg,
        is_primitive,
        types,
    }
}
