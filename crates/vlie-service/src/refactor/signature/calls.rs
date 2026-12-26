// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rewriting Java and Kotlin call sites, static/Kotlin imports, enum constant
//! calls, and implicit `super()` invocations, and checking method/callable
//! references, access narrowing, checked exceptions, and overload ambiguity.

use std::cmp::Reverse;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{FileId, SyntaxKind::*};
use vlie_def::{KotlinValueParam, LastArgument};
use vlie_hir::DefKind;
use vlie_parser::positioning::significant_range;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_types::{Type, TypeKind};

use super::FileEditsMap;
use super::call_checks::{
    check_caller_access, check_java_checked_exceptions, constructor_extra_sites,
    rewrite_file_imports, rewrite_implicit_super_calls,
};
use super::call_locals::{
    HoistCtx, NamedCallCtx, hoist_reordered_and_removed, passed_effects, rewrite_kotlin_named_call,
};
use super::clash::{ParamSource, ResolvedSignature};
use super::family::FamilyMember;
use super::options::SideEffectPolicy;
use crate::refactor::change_signature::Refusal;
use crate::refactor::change_signature::call::{Argument, Call, java_call, kotlin_call};
use crate::refactor::change_signature::conflicts;
use crate::refactor::change_signature::edits::Edits;
use crate::refactor::change_signature::effects::{Effects, Evaluation};
use crate::refactor::change_signature::hoist::{spread, trailing_range};
use crate::refactor::change_signature::list::List;
use crate::refactor::types::TypeWriter;
use crate::references::{ReferenceKind, aliased_references, find_references};
use crate::transaction::TransactionError;

/// Metadata describing the original parameter list used to map call arguments.
pub(super) struct OldParamsMeta<'db> {
    pub(super) names: Vec<SmolStr>,
    pub(super) is_vararg: Vec<bool>,
    pub(super) is_primitive: Vec<bool>,
    pub(super) types: Vec<Option<Type<'db>>>,
}

struct FileCallCtx<'a, 'db> {
    evaluation: &'a Evaluation<'db>,
    family_symbols: &'a [DefKind<'db>],
    sig: &'a ResolvedSignature<'db>,
    old_meta: &'a OldParamsMeta<'db>,
}

struct CallSite {
    call: Call,
    name_range: TextRange,
    is_kotlin: bool,
    calls_kotlin_override: bool,
}

enum UseSite {
    Call(CallSite),
    Reference { name_range: TextRange },
}

/// Rewrites every Java and Kotlin call site (and validates every method and
/// callable reference, access narrowing, checked exception, overload ambiguity,
/// static import, enum constant, and implicit `super()`) across the workspace
/// for `family` into the shared `file_edits` map.
pub(super) fn rewrite_all_calls<'db>(
    db: &'db dyn Db,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
    old_meta: &OldParamsMeta<'db>,
    file_edits: &mut FileEditsMap,
) -> Result<(), TransactionError> {
    let check_only_exceptions = sig.keep_delegating_overload;
    if check_only_exceptions && sig.added_checked_exceptions.is_empty() {
        return Ok(());
    }

    let mut by_file: Vec<(FileId, Vec<(TextRange, bool)>)> = Vec::new();
    let mut positions: FxHashMap<SmolStr, usize> = FxHashMap::default();
    let mut seen_ranges: FxHashSet<(SmolStr, TextRange)> = FxHashSet::default();

    let mut add_site =
        |file: FileId, range: TextRange, is_import: bool| -> Result<(), TransactionError> {
            let source = db
                .lookup_file(file)
                .ok_or(TransactionError::MissingFile(file))?;
            let path = source.path(db).clone();
            if !seen_ranges.insert((path.clone(), range)) {
                return Ok(());
            }
            let pos = *positions.entry(path).or_insert_with(|| {
                by_file.push((file, Vec::new()));
                by_file.len() - 1
            });
            by_file[pos].1.push((range, is_import));
            Ok(())
        };

    for entry in family {
        for r in find_references(db, &entry.symbol, false) {
            match r.kind {
                ReferenceKind::Declaration => {}
                ReferenceKind::Import => {
                    if !check_only_exceptions && sig.name_changed && !sig.is_constructor {
                        add_site(r.file, r.range, true)?;
                    }
                }
                _ => {
                    add_site(r.file, r.range, false)?;
                }
            }
        }
        for (file, range) in aliased_references(db, &entry.symbol) {
            add_site(file, range, false)?;
        }
        if entry.is_constructor {
            for (file, range) in constructor_extra_sites(db, entry) {
                add_site(file, range, false)?;
            }
        }
    }

    let family_symbols: Vec<DefKind<'db>> = family.iter().map(|m| m.symbol).collect();
    let job = RewriteJob {
        db,
        family,
        family_symbols: &family_symbols,
        sig,
        old_meta,
        check_only_exceptions,
    };

    for (file, sites) in by_file {
        rewrite_file_calls(&job, file, &sites, file_edits)?;
    }

    for entry in family {
        if entry.is_constructor {
            rewrite_implicit_super_calls(db, entry, sig, file_edits)?;
        }
    }

    Ok(())
}

struct RewriteJob<'a, 'db> {
    db: &'db dyn Db,
    family: &'a [FamilyMember<'db>],
    family_symbols: &'a [DefKind<'db>],
    sig: &'a ResolvedSignature<'db>,
    old_meta: &'a OldParamsMeta<'db>,
    check_only_exceptions: bool,
}

fn rewrite_file_calls<'db>(
    job: &RewriteJob<'_, 'db>,
    file: FileId,
    sites: &[(TextRange, bool)],
    file_edits: &mut FileEditsMap,
) -> Result<(), TransactionError> {
    let db = job.db;
    let family = job.family;
    let sig = job.sig;
    let old_meta = job.old_meta;
    let check_only_exceptions = job.check_only_exceptions;
    let source = db
        .lookup_file(file)
        .ok_or(TransactionError::MissingFile(file))?;
    if !check_only_exceptions && !sites.is_empty() && vlie_salsa::is_generated(db, source) {
        return Err(Refusal::GeneratedCall.into());
    }
    let parse = vlie_parser::queries::full_cst(db, source);
    let root = parse.cst();
    let evaluation = Evaluation {
        db,
        file: source,
        root: &root,
    };
    let ctx = FileCallCtx {
        evaluation: &evaluation,
        family_symbols: job.family_symbols,
        sig,
        old_meta,
    };

    let mut calls: Vec<CallSite> = Vec::new();
    let mut ref_renames: Vec<TextRange> = Vec::new();
    let mut import_tokens: Vec<SyntaxToken> = Vec::new();

    for &(range, is_import) in sites {
        let token = root
            .covering_element(range)
            .into_token()
            .ok_or(Refusal::NotACall)?;
        if is_import {
            import_tokens.push(token);
            continue;
        }
        match classify_use(db, source, &token, sig, old_meta)? {
            UseSite::Reference { name_range } => {
                if check_only_exceptions {
                    if !source.language(db).is_kotlin()
                        && let Some((_, exc_name)) = sig.added_checked_exceptions.first()
                    {
                        return Err(Refusal::UnhandledException(exc_name.clone()).into());
                    }
                    continue;
                }
                if sig.shape_changed {
                    return Err(Refusal::MethodReference.into());
                }
                check_caller_access(db, source, &root, name_range.start(), family, sig)?;
                if !source.language(db).is_kotlin()
                    && let Some((_, exc_name)) = sig.added_checked_exceptions.first()
                {
                    return Err(Refusal::UnhandledException(exc_name.clone()).into());
                }
                if sig.name_changed
                    && !sig.is_constructor
                    && vlie_parser::identifier_name(token.text()) == sig.old_name.as_str()
                {
                    ref_renames.push(name_range);
                }
            }
            UseSite::Call(site) => {
                if check_only_exceptions {
                    check_java_checked_exceptions(db, source, &root, &site.call.node, sig)?;
                    continue;
                }
                let call_range = site.call.node.text_range();
                if parse
                    .errors
                    .iter()
                    .any(|e| e.range.intersect(call_range).is_some())
                {
                    return Err(Refusal::SyntaxError.into());
                }
                check_caller_access(db, source, &root, site.name_range.start(), family, sig)?;
                check_java_checked_exceptions(db, source, &root, &site.call.node, sig)?;
                calls.push(site);
            }
        }
    }

    if check_only_exceptions {
        return Ok(());
    }

    calls.sort_by_key(|site| {
        let r = site.call.node.text_range();
        (r.end(), Reverse(r.start()))
    });
    calls.dedup_by_key(|site| site.call.node.text_range());

    let (edits, imports) = file_edits.entry_for(file);
    let mut used_local_names: FxHashSet<SmolStr> = FxHashSet::default();

    rewrite_file_imports(db, source, &root, &import_tokens, family, sig, edits);

    for name_range in ref_renames {
        edits.replace(name_range, sig.new_name.as_str());
    }

    for site in &calls {
        rewrite_single_call(&ctx, site, edits, imports, &mut used_local_names)?;
    }

    Ok(())
}

fn classify_use<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
    sig: &ResolvedSignature<'db>,
    old_meta: &OldParamsMeta<'db>,
) -> Result<UseSite, Refusal> {
    let parent = token.parent().ok_or(Refusal::NotACall)?;

    if is_method_or_callable_ref(&parent) {
        return Ok(UseSite::Reference {
            name_range: token.text_range(),
        });
    }

    if sig.is_constructor {
        if let Some(mut call) = java_constructor_call(token) {
            match_java_args(&mut call, old_meta)?;
            return Ok(UseSite::Call(CallSite {
                call,
                name_range: token.text_range(),
                is_kotlin: false,
                calls_kotlin_override: false,
            }));
        }
        if let Some(mut call) = kotlin_constructor_call(token) {
            match_kotlin_args(&mut call, old_meta)?;
            return Ok(UseSite::Call(CallSite {
                call,
                name_range: token.text_range(),
                is_kotlin: true,
                calls_kotlin_override: false,
            }));
        }
        return Err(Refusal::NotACall);
    }

    if parent.kind() == NAME_REF {
        let mut call = java_call(parent).ok_or(Refusal::NotACall)?;
        match_java_args(&mut call, old_meta)?;
        return Ok(UseSite::Call(CallSite {
            call,
            name_range: token.text_range(),
            is_kotlin: false,
            calls_kotlin_override: false,
        }));
    }
    if parent.kind() == KT_NAME_REF {
        let mut call = kotlin_call(&parent).ok_or(Refusal::NotACall)?;
        match_kotlin_args(&mut call, old_meta)?;
        let calls_kotlin_override =
            crate::navigation::symbol_at(db, file, token.text_range().start())
                .and_then(|sym| crate::symbol::owner_of(&sym))
                .and_then(|owner| match owner.origin(db) {
                    vlie_salsa::DeclOrigin::Source(fid) => db.lookup_file(fid),
                    _ => None,
                })
                .is_some_and(|decl_file| decl_file.language(db).is_kotlin());
        return Ok(UseSite::Call(CallSite {
            call,
            name_range: token.text_range(),
            is_kotlin: true,
            calls_kotlin_override,
        }));
    }

    Err(Refusal::NotACall)
}

fn is_method_or_callable_ref(node: &SyntaxNode) -> bool {
    node.ancestors()
        .take(4)
        .any(|anc| matches!(anc.kind(), METHOD_REF_EXPR | KT_CALLABLE_REF))
}

fn java_constructor_call(token: &SyntaxToken) -> Option<Call> {
    let parent = token.parent()?;
    let enum_const = if parent.kind() == ENUM_CONSTANT {
        Some(parent.clone())
    } else if parent.kind() == NAME {
        parent.parent().filter(|p| p.kind() == ENUM_CONSTANT)
    } else {
        None
    };
    if let Some(enum_const) = enum_const {
        let list = enum_const.children().find(|c| c.kind() == ARG_LIST);
        let arguments = list
            .as_ref()
            .map(|l| {
                l.children()
                    .enumerate()
                    .map(|(position, value)| Argument {
                        value,
                        name: None,
                        parameter: None,
                        position: Some(position),
                    })
                    .collect()
            })
            .unwrap_or_default();
        return Some(Call {
            node: enum_const.clone(),
            callee: enum_const,
            list,
            arguments,
        });
    }
    if matches!(parent.kind(), THIS_EXPR | SUPER_EXPR) {
        let call = parent.parent().filter(|n| n.kind() == CALL_EXPR)?;
        let list = call.children().find(|c| c.kind() == ARG_LIST)?;
        let arguments = list
            .children()
            .enumerate()
            .map(|(position, value)| Argument {
                value,
                name: None,
                parameter: None,
                position: Some(position),
            })
            .collect();
        return Some(Call {
            node: call,
            callee: parent,
            list: Some(list),
            arguments,
        });
    }
    let new_expr = parent.ancestors().find(|a| a.kind() == NEW_EXPR)?;
    let list = new_expr.children().find(|c| c.kind() == ARG_LIST)?;
    if token.text_range().start() >= list.text_range().start() {
        return None;
    }
    let callee = new_expr.first_child().filter(|c| *c != list)?;
    let arguments = list
        .children()
        .enumerate()
        .map(|(position, value)| Argument {
            value,
            name: None,
            parameter: None,
            position: Some(position),
        })
        .collect();
    Some(Call {
        node: new_expr,
        callee,
        list: Some(list),
        arguments,
    })
}

fn kotlin_constructor_call(token: &SyntaxToken) -> Option<Call> {
    let parent = token.parent()?;
    if parent.kind() == KT_NAME_REF
        && let Some(call) = kotlin_call(&parent)
    {
        return Some(call);
    }
    let call_node = parent.ancestors().find(|a| {
        matches!(
            a.kind(),
            KT_CONSTRUCTOR_DELEGATION_CALL | KT_DELEGATION_SPECIFIER | KT_CALL_EXPR
        )
    })?;
    let list = call_node
        .children()
        .find(|c| c.kind() == KT_VALUE_ARG_LIST)?;
    let arguments: Vec<Argument> = list
        .children()
        .filter(|c| c.kind() == KT_VALUE_ARG)
        .enumerate()
        .map(|(position, arg)| {
            let value = arg.last_child()?;
            Some(Argument {
                name: crate::refactor::change_signature::call::label(&arg)
                    .filter(|(_, lbl)| *lbl != value)
                    .map(|l| l.0),
                value,
                parameter: None,
                position: Some(position),
            })
        })
        .collect::<Option<_>>()?;
    let callee = call_node.first_child().filter(|c| *c != list)?;
    Some(Call {
        node: call_node,
        callee,
        list: Some(list),
        arguments,
    })
}

fn match_java_args(call: &mut Call, old_meta: &OldParamsMeta<'_>) -> Result<(), Refusal> {
    let param_count = old_meta.names.len();
    let variadic = param_count > 0 && old_meta.is_vararg[param_count - 1];
    let passed = call.arguments.len();
    if passed != param_count && !(variadic && passed + 1 >= param_count) {
        return Err(Refusal::ArgumentMismatch);
    }
    for (pos, arg) in call.arguments.iter_mut().enumerate() {
        arg.parameter = Some(if variadic {
            pos.min(param_count - 1)
        } else {
            pos
        });
    }
    Ok(())
}

fn match_kotlin_args(call: &mut Call, old_meta: &OldParamsMeta<'_>) -> Result<(), Refusal> {
    let params: Vec<KotlinValueParam> = old_meta
        .names
        .iter()
        .enumerate()
        .map(|(i, name)| KotlinValueParam {
            name: name.clone(),
            has_default: false,
            is_vararg: old_meta.is_vararg[i],
        })
        .collect();
    let names: Vec<_> = call.arguments.iter().map(|a| a.name.clone()).collect();
    let last = if call.arguments.last().is_some_and(|a| a.position.is_none()) {
        LastArgument::ToLastParameter
    } else {
        LastArgument::InOrder
    };
    let matched = vlie_def::map_kotlin_call_args(&params, call.arguments.len(), &names, last)
        .ok_or(Refusal::ArgumentMismatch)?;
    let variadic = params.iter().position(|p| p.is_vararg);
    for (arg, param) in call.arguments.iter_mut().zip(matched) {
        arg.parameter = Some(param.or(variadic).ok_or(Refusal::ArgumentMismatch)?);
    }
    Ok(())
}

fn rewrite_single_call<'db>(
    ctx: &FileCallCtx<'_, 'db>,
    site: &CallSite,
    edits: &mut Edits,
    imports: &mut Vec<SmolStr>,
    used_local_names: &mut FxHashSet<SmolStr>,
) -> Result<(), Refusal> {
    let evaluation = ctx.evaluation;
    let sig = ctx.sig;
    let old_meta = ctx.old_meta;
    let call = &site.call;
    let source = evaluation.file.content(evaluation.db);

    if sig.name_changed && !sig.is_constructor {
        let old_tok_text = &source[std::ops::Range::<usize>::from(site.name_range)];
        if vlie_parser::identifier_name(old_tok_text) == sig.old_name.as_str() {
            edits.replace(site.name_range, sig.new_name.as_str());
        }
    }

    let has_named_args = site.is_kotlin && call.arguments.iter().any(|a| a.name.is_some());

    // Check overload ambiguity via `#810`'s `conflicts::overload_for_family`
    // whenever name, argument count/order, or parameter types change.
    if sig.name_changed || sig.call_args_changed || sig.param_types_changed {
        let new_arg_count = compute_new_arg_count(call, sig);
        conflicts::overload_for_family(
            evaluation,
            ctx.family_symbols,
            call,
            &sig.new_name,
            sig.name_changed,
            new_arg_count,
        )?;
    }

    if !sig.call_args_changed && !has_named_args {
        return Ok(());
    }

    let list = call.list.as_ref().and_then(List::of);
    if call.list.is_some() && list.is_none() {
        return Err(Refusal::SyntaxError);
    }

    if has_named_args {
        let named_ctx = NamedCallCtx {
            evaluation,
            call,
            list: list.as_ref(),
            calls_kotlin_override: site.calls_kotlin_override,
            sig,
            old_meta,
        };
        return rewrite_kotlin_named_call(&named_ctx, edits, imports);
    }

    // Refuse vararg -> non-vararg toggle when this call passes != 1 arg, a
    // spread, or an array to a non-array parameter.
    check_vararg_toggle(evaluation, call, sig)?;

    let arg_effects: Vec<Effects> = call
        .arguments
        .iter()
        .map(|arg| passed_effects(evaluation, arg, old_meta))
        .collect();

    let mut old_to_new: FxHashMap<usize, usize> = FxHashMap::default();
    for (new_pos, p) in sig.params.iter().enumerate() {
        if let ParamSource::Existing(old_idx) = p.source {
            old_to_new.insert(old_idx, new_pos);
        }
    }

    let hoisted_removed: FxHashSet<usize> = call
        .arguments
        .iter()
        .enumerate()
        .filter(|(i, a)| {
            a.parameter.is_some_and(|p| !old_to_new.contains_key(&p)) && arg_effects[*i].matter()
        })
        .map(|(i, _)| i)
        .collect();
    if !hoisted_removed.is_empty() && sig.side_effect_policy == SideEffectPolicy::Refuse {
        return Err(Refusal::EvaluationOrder);
    }
    let keep_removed_effects = sig.side_effect_policy == SideEffectPolicy::KeepAsStatement;

    let new_pos_of_arg = |arg_idx: usize| -> Option<usize> {
        call.arguments[arg_idx]
            .parameter
            .and_then(|p| old_to_new.get(&p).copied())
    };
    let mut inverted_args: FxHashSet<usize> = FxHashSet::default();
    let mut max_hoist_cutoff: Option<usize> = None;
    for i in 0..call.arguments.len() {
        let Some(pos_i) = new_pos_of_arg(i) else {
            if keep_removed_effects && hoisted_removed.contains(&i) {
                max_hoist_cutoff = Some(max_hoist_cutoff.map_or(i, |m| m.max(i)));
            }
            continue;
        };
        for j in (i + 1)..call.arguments.len() {
            if let Some(pos_j) = new_pos_of_arg(j) {
                if pos_i > pos_j && arg_effects[i].order_matters(arg_effects[j]) {
                    inverted_args.insert(i);
                    inverted_args.insert(j);
                    max_hoist_cutoff = Some(max_hoist_cutoff.map_or(j, |m| m.max(j)));
                }
            } else if keep_removed_effects
                && hoisted_removed.contains(&j)
                && arg_effects[i].order_matters(arg_effects[j])
            {
                inverted_args.insert(i);
                max_hoist_cutoff = Some(max_hoist_cutoff.map_or(j, |m| m.max(j)));
            }
        }
    }

    let arg_replacements = if let Some(cutoff) = max_hoist_cutoff {
        let hoist_ctx = HoistCtx {
            evaluation,
            call,
            is_kotlin: site.is_kotlin,
            cutoff,
            arg_effects: &arg_effects,
            hoisted_removed: &hoisted_removed,
            inverted_args: &inverted_args,
            keep_removed_effects,
            old_to_new: &old_to_new,
            old_meta,
        };
        hoist_reordered_and_removed(&hoist_ctx, edits, imports, used_local_names)?
    } else {
        FxHashMap::default()
    };

    let call_offset = significant_range(evaluation.root, call.node.text_range()).start();
    let mut writer = TypeWriter::new(evaluation.db, evaluation.file, call_offset);
    let mut new_args: Vec<String> = Vec::new();
    let has_trailing_lambda = call.arguments.last().is_some_and(|a| a.position.is_none());
    let mut keep_trailing_lambda = false;
    let last_new_index = sig.params.len().saturating_sub(1);

    for (new_idx, param) in sig.params.iter().enumerate() {
        match &param.source {
            ParamSource::Existing(old_idx) => {
                let matching: Vec<(usize, &Argument)> = call
                    .arguments
                    .iter()
                    .enumerate()
                    .filter(|(_, a)| a.parameter == Some(*old_idx))
                    .collect();
                for (arg_idx, arg) in matching {
                    if arg.position.is_none() {
                        if new_idx == last_new_index && !arg_replacements.contains_key(&arg_idx) {
                            keep_trailing_lambda = true;
                        } else if let Some(local) = arg_replacements.get(&arg_idx) {
                            new_args.push(local.clone());
                        } else {
                            let r = significant_range(evaluation.root, arg.value.text_range());
                            new_args.push(edits.text(source, r));
                        }
                    } else if let Some(local) = arg_replacements.get(&arg_idx) {
                        new_args.push(local.clone());
                    } else {
                        let r = match (arg.position, &list) {
                            (Some(pos), Some(l)) if pos < l.len() => l.item(pos),
                            _ => significant_range(evaluation.root, arg.value.text_range()),
                        };
                        new_args.push(edits.text(source, r));
                    }
                }
            }
            ParamSource::Added { default } => {
                if let Some(def) = default {
                    new_args.push(def.render(
                        evaluation.db,
                        evaluation.file,
                        call_offset,
                        &mut writer,
                    )?);
                }
            }
        }
    }
    imports.extend(writer.imports().iter().cloned());

    let joined = new_args.join(", ");
    if let Some(list) = &list {
        edits.replace(TextRange::new(list.open, list.close), joined);
        if has_trailing_lambda && !keep_trailing_lambda {
            let trail = trailing_range(call).ok_or(Refusal::SyntaxError)?;
            edits.replace(trail, "");
        }
    } else if has_trailing_lambda {
        let trail = trailing_range(call).ok_or(Refusal::SyntaxError)?;
        if keep_trailing_lambda {
            if !new_args.is_empty() {
                edits.insert(trail.start(), &format!("({joined})"));
            }
        } else {
            edits.replace(trail, format!("({joined})"));
        }
    } else if call.node.kind() == ENUM_CONSTANT && !new_args.is_empty() {
        edits.insert(site.name_range.end(), &format!("({joined})"));
    }

    Ok(())
}

fn compute_new_arg_count(call: &Call, sig: &ResolvedSignature<'_>) -> usize {
    let mut count = 0usize;
    for param in &sig.params {
        match &param.source {
            ParamSource::Existing(old_idx) => {
                count += call
                    .arguments
                    .iter()
                    .filter(|a| a.parameter == Some(*old_idx))
                    .count();
            }
            ParamSource::Added { default } => {
                if default.is_some() {
                    count += 1;
                }
            }
        }
    }
    count
}

fn check_vararg_toggle(
    evaluation: &Evaluation<'_>,
    call: &Call,
    sig: &ResolvedSignature<'_>,
) -> Result<(), Refusal> {
    for param in &sig.params {
        let ParamSource::Existing(old_idx) = param.source else {
            continue;
        };
        if !param.vararg_changed || param.is_vararg {
            continue;
        }
        let matching: Vec<&Argument> = call
            .arguments
            .iter()
            .filter(|a| a.parameter == Some(old_idx))
            .collect();
        if matching.len() != 1 || spread(&matching[0].value).is_some() {
            return Err(Refusal::Vararg);
        }
        let val_range = significant_range(evaluation.root, matching[0].value.text_range());
        let target_is_array = param
            .semantic_type
            .or_else(|| sig.old_param_types.get(old_idx).copied().flatten())
            .is_some_and(|ty| matches!(ty.kind(evaluation.db), TypeKind::Array(_)));
        if !target_is_array
            && let Some(arg_ty) =
                crate::expression_types::expression_type(evaluation.db, evaluation.file, val_range)
            && matches!(arg_ty.kind(evaluation.db), TypeKind::Array(_))
        {
            return Err(Refusal::Vararg);
        }
    }
    Ok(())
}
