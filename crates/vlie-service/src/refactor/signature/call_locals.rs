// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Side-effecting local variable hoisting and Kotlin named-argument rewriting
//! for Java change signature call sites.

use std::fmt::Write as _;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind::*};
use vlie_parser::ast::java::{Expr, make as java_make};
use vlie_parser::ast::kotlin::{KtExpr, make as kotlin_make};
use vlie_parser::positioning::significant_range;
use vlie_parser::{AstNode, SyntaxNode};
use vlie_salsa::{Db, SourceFile};

use super::calls::OldParamsMeta;
use super::clash::{ParamSource, ResolvedSignature};
use super::options::{SideEffectPolicy, check_java_identifier};
use crate::refactor::change_signature::Refusal;
use crate::refactor::change_signature::call::{Argument, Call};
use crate::refactor::change_signature::edits::Edits;
use crate::refactor::change_signature::effects::{Effects, Evaluation, strip_parens};
use crate::refactor::change_signature::hoist::{self, enclosing_statement, spread, trailing_range};
use crate::refactor::change_signature::list::List;
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};

/// Bundled hoisting context for one call site.
pub(super) struct HoistCtx<'a, 'db> {
    pub(super) evaluation: &'a Evaluation<'db>,
    pub(super) call: &'a Call,
    pub(super) is_kotlin: bool,
    pub(super) cutoff: usize,
    pub(super) arg_effects: &'a [Effects],
    pub(super) hoisted_removed: &'a FxHashSet<usize>,
    pub(super) inverted_args: &'a FxHashSet<usize>,
    pub(super) keep_removed_effects: bool,
    pub(super) old_to_new: &'a FxHashMap<usize, usize>,
    pub(super) old_meta: &'a OldParamsMeta<'db>,
}

/// Computes the evaluation effects of passing `argument` to its old parameter.
pub(super) fn passed_effects(
    evaluation: &Evaluation<'_>,
    argument: &Argument,
    old_meta: &OldParamsMeta<'_>,
) -> Effects {
    let value = spread(&argument.value).unwrap_or_else(|| argument.value.clone());
    let mut effects = evaluation.of(&value);
    if let Some(idx) = argument.parameter
        && old_meta.is_primitive.get(idx).copied().unwrap_or(false)
        && !evaluation.is_primitive(&value)
    {
        effects |= Effects::THROW;
    }
    effects
}

/// Introduces locals for reordered side-effecting arguments and hoists removed
/// side-effecting expressions in original left-to-right order before the
/// enclosing statement, returning a map from original argument index to its
/// local variable name.
pub(super) fn hoist_reordered_and_removed<'db>(
    ctx: &HoistCtx<'_, 'db>,
    edits: &mut Edits,
    imports: &mut Vec<SmolStr>,
    used_local_names: &mut FxHashSet<SmolStr>,
) -> Result<FxHashMap<usize, String>, Refusal> {
    let evaluation = ctx.evaluation;
    let source = evaluation.file.content(evaluation.db);
    let new_pos_of_arg = |arg_idx: usize| -> Option<usize> {
        ctx.call.arguments[arg_idx]
            .parameter
            .and_then(|p| ctx.old_to_new.get(&p).copied())
    };

    let mut to_hoist: Vec<usize> = Vec::new();
    let mut combined_hoisted_effects = Effects::NONE;
    for idx in (0..=ctx.cutoff).rev() {
        let is_removed_effect = ctx.keep_removed_effects && ctx.hoisted_removed.contains(&idx);
        let is_kept = new_pos_of_arg(idx).is_some();
        if is_removed_effect
            || (is_kept
                && (ctx.inverted_args.contains(&idx)
                    || ctx.arg_effects[idx].order_matters(combined_hoisted_effects)))
        {
            to_hoist.push(idx);
            combined_hoisted_effects |= ctx.arg_effects[idx];
        }
    }
    to_hoist.reverse();

    let mut arg_replacements: FxHashMap<usize, String> = FxHashMap::default();
    if to_hoist.is_empty() {
        return Ok(arg_replacements);
    }

    let mut before = evaluation.of_callee(&ctx.call.callee);
    let statement = enclosing_statement(evaluation, &ctx.call.node, &mut before)?;
    if combined_hoisted_effects.order_matters(before) {
        return Err(Refusal::EvaluationOrder);
    }
    let stmt_start = significant_range(evaluation.root, statement.text_range()).start();
    let prefix = statement_indent_and_newline(source, stmt_start, ctx.is_kotlin);
    let scope_names = collect_enclosing_identifiers(&statement);
    let mut writer = TypeWriter::new(evaluation.db, evaluation.file, stmt_start);

    let mut statements_text = String::new();
    for idx in to_hoist {
        let arg = &ctx.call.arguments[idx];
        if ctx.hoisted_removed.contains(&idx) && new_pos_of_arg(idx).is_none() {
            let val = spread(&arg.value).unwrap_or_else(|| arg.value.clone());
            let val = strip_parens(val);
            if !is_valid_statement_expr(&val, ctx.is_kotlin) {
                return Err(Refusal::NoStatement);
            }
            let val_range = significant_range(evaluation.root, val.text_range());
            let text = edits.text(source, val_range);
            let semi = if ctx.is_kotlin { "" } else { ";" };
            let _ = write!(statements_text, "{text}{semi}{prefix}");
        } else {
            let param_idx = arg.parameter.ok_or(Refusal::ArgumentMismatch)?;
            let base_name = ctx
                .old_meta
                .names
                .get(param_idx)
                .map_or("arg", SmolStr::as_str);
            let local_name = pick_fresh_name(
                evaluation.db,
                evaluation.file,
                base_name,
                &scope_names,
                used_local_names,
            );
            let decl_stmt =
                build_hoisted_local(ctx, arg, param_idx, &local_name, edits, &mut writer)?;
            let _ = write!(statements_text, "{decl_stmt}{prefix}");
            arg_replacements.insert(idx, local_name);
        }
    }
    edits.insert(stmt_start, &statements_text);
    imports.extend(writer.imports().iter().cloned());
    Ok(arg_replacements)
}

/// Bundled context for rewriting a Kotlin call that uses named arguments.
pub(super) struct NamedCallCtx<'a, 'db> {
    pub(super) evaluation: &'a Evaluation<'db>,
    pub(super) call: &'a Call,
    pub(super) list: Option<&'a List>,
    pub(super) calls_kotlin_override: bool,
    pub(super) sig: &'a ResolvedSignature<'db>,
    pub(super) old_meta: &'a OldParamsMeta<'db>,
}

/// Rewrites a Kotlin call that uses named arguments: keeps existing named
/// argument evaluation order, renames labels for renamed parameters, removes
/// arguments for removed parameters, and inserts defaults for added parameters.
pub(super) fn rewrite_kotlin_named_call<'db>(
    ctx: &NamedCallCtx<'_, 'db>,
    edits: &mut Edits,
    imports: &mut Vec<SmolStr>,
) -> Result<(), Refusal> {
    let evaluation = ctx.evaluation;
    let call = ctx.call;
    let sig = ctx.sig;
    let old_meta = ctx.old_meta;
    let source = evaluation.file.content(evaluation.db);
    let mut old_to_new: FxHashMap<usize, usize> = FxHashMap::default();
    for (new_pos, p) in sig.params.iter().enumerate() {
        if let ParamSource::Existing(old_idx) = p.source {
            old_to_new.insert(old_idx, new_pos);
        }
    }

    for param in &sig.params {
        if let ParamSource::Existing(old_idx) = param.source
            && param.vararg_changed
            && !param.is_vararg
        {
            let matching: Vec<&Argument> = call
                .arguments
                .iter()
                .filter(|a| a.parameter == Some(old_idx))
                .collect();
            if matching.len() != 1 || spread(&matching[0].value).is_some() {
                return Err(Refusal::Vararg);
            }
        }
    }

    let removed_args: Vec<&Argument> = call
        .arguments
        .iter()
        .filter(|a| a.parameter.is_some_and(|p| !old_to_new.contains_key(&p)))
        .collect();
    for arg in &removed_args {
        let effects = passed_effects(evaluation, arg, old_meta);
        if effects.matter() {
            match sig.side_effect_policy {
                SideEffectPolicy::KeepAsStatement => {
                    hoist::hoist(evaluation, edits, call, arg, effects, &removed_args)?;
                }
                SideEffectPolicy::Drop => {}
                SideEffectPolicy::Refuse => return Err(Refusal::EvaluationOrder),
            }
        }
    }

    let mut out_args: Vec<String> = Vec::new();
    let has_trailing_lambda = call.arguments.last().is_some_and(|a| a.position.is_none());
    let mut keep_trailing_lambda = false;
    let last_new_index = sig.params.len().saturating_sub(1);

    let mut any_named_seen = false;
    for arg in &call.arguments {
        let Some(old_idx) = arg.parameter else {
            continue;
        };
        let Some(&new_idx) = old_to_new.get(&old_idx) else {
            continue;
        };
        let new_param = &sig.params[new_idx];
        let val_range = significant_range(evaluation.root, arg.value.text_range());
        let val_text = edits.text(source, val_range);
        if arg.position.is_none() {
            if new_idx == last_new_index {
                keep_trailing_lambda = true;
            } else {
                out_args.push(format!("{} = {val_text}", new_param.name));
            }
            continue;
        }
        if arg.name.is_some() || any_named_seen || (ctx.calls_kotlin_override && new_idx != old_idx)
        {
            any_named_seen = true;
            out_args.push(format!("{} = {val_text}", new_param.name));
        } else {
            out_args.push(val_text);
        }
    }

    let call_offset = significant_range(evaluation.root, call.node.text_range()).start();
    let mut writer = TypeWriter::new(evaluation.db, evaluation.file, call_offset);
    for param in &sig.params {
        if let ParamSource::Added { default: Some(def) } = &param.source {
            let rendered = def.render(evaluation.db, evaluation.file, call_offset, &mut writer)?;
            out_args.push(format!("{} = {rendered}", param.name));
        }
    }
    imports.extend(writer.imports().iter().cloned());

    let joined = out_args.join(", ");
    if let Some(list) = ctx.list {
        edits.replace(TextRange::new(list.open, list.close), joined);
        if has_trailing_lambda && !keep_trailing_lambda {
            let trail = trailing_range(call).ok_or(Refusal::SyntaxError)?;
            edits.replace(trail, "");
        }
    } else if has_trailing_lambda {
        let trail = trailing_range(call).ok_or(Refusal::SyntaxError)?;
        if keep_trailing_lambda {
            edits.insert(trail.start(), &format!("({joined})"));
        } else {
            edits.replace(trail, format!("({joined})"));
        }
    }
    Ok(())
}

fn is_valid_statement_expr(value: &SyntaxNode, is_kotlin: bool) -> bool {
    if value
        .descendants()
        .any(|n| matches!(n.kind(), TYPE_PATTERN | RECORD_PATTERN))
    {
        return false;
    }
    if is_kotlin {
        !matches!(value.kind(), KT_LABELED_EXPR | KT_ANNOTATED_EXPR)
    } else {
        match value.kind() {
            CALL_EXPR | NEW_EXPR | ASSIGN_EXPR | POSTFIX_EXPR => true,
            UNARY_EXPR => value
                .children_with_tokens()
                .any(|c| matches!(c.kind(), PLUS_PLUS | MINUS_MINUS)),
            _ => false,
        }
    }
}

fn build_hoisted_local<'db>(
    ctx: &HoistCtx<'_, 'db>,
    arg: &Argument,
    param_idx: usize,
    local_name: &str,
    edits: &Edits,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    let evaluation = ctx.evaluation;
    let source = evaluation.file.content(evaluation.db);
    let value = spread(&arg.value).unwrap_or_else(|| arg.value.clone());
    let val_range = significant_range(evaluation.root, value.text_range());
    let val_text = edits.text(source, val_range);

    if ctx.is_kotlin {
        let ident: kotlin_make::Identifier = local_name
            .parse()
            .map_err(|_| Refusal::UnrepresentableType)?;
        let parsed = vlie_parser::parse_text(
            "Init.kt",
            &format!("val x = {val_text}\n"),
            Language::Kotlin,
            vlie_parser::ParseMode::Full,
        );
        if let Some(kt_expr) = parsed
            .cst()
            .descendants()
            .find_map(KtExpr::cast)
            .filter(|e| e.syntax().text().to_string().trim() == val_text.trim())
        {
            let decl =
                kotlin_make::property(kotlin_make::Binding::Val, &ident, None, Some(&kt_expr));
            return Ok(decl.syntax().text().to_string());
        }
        return Ok(format!("val {local_name} = {val_text}"));
    }

    let ty = crate::expression_types::expression_type(evaluation.db, evaluation.file, val_range)
        .or_else(|| ctx.old_meta.types.get(param_idx).copied().flatten())
        .ok_or(Refusal::UnrepresentableType)?;
    let TypeSyntax::Java(ast_ty) = writer
        .write(ty, Slot::Other)
        .map_err(|_| Refusal::UnrepresentableType)?
    else {
        return Err(Refusal::UnrepresentableType);
    };
    let release =
        vlie_salsa::resolve_target_versions(evaluation.db, evaluation.file.file_id(evaluation.db))
            .java;
    let ident = check_java_identifier(local_name, release, java_make::NameContext::Ordinary)?;
    let parsed = vlie_parser::parse_text(
        "Init.java",
        &format!("class P {{ void m() {{ Object x = {val_text}; }} }}\n"),
        Language::Java,
        vlie_parser::ParseMode::Full,
    );
    let init_expr = parsed
        .cst()
        .descendants()
        .find(|n| n.kind() == DECLARATOR)
        .and_then(|d| d.children().find_map(Expr::cast))
        .ok_or(Refusal::SyntaxError)?;
    let decl = java_make::local_variable(&[], &ast_ty, &ident, &init_expr);
    Ok(decl.syntax().text().to_string())
}

fn statement_indent_and_newline(source: &str, at: TextSize, is_kotlin: bool) -> String {
    let line = source[..usize::from(at)]
        .rsplit('\n')
        .next()
        .unwrap_or_default();
    let starts_line = line.trim().is_empty() && usize::from(at) > line.len();
    if !starts_line {
        if is_kotlin {
            "; ".to_owned()
        } else {
            " ".to_owned()
        }
    } else if source.contains("\r\n") {
        format!("\r\n{line}")
    } else {
        format!("\n{line}")
    }
}

fn collect_enclosing_identifiers(statement: &SyntaxNode) -> FxHashSet<SmolStr> {
    let scope = statement
        .ancestors()
        .find(|n| {
            matches!(
                n.kind(),
                METHOD_DECL | CONSTRUCTOR_DECL | KT_FUN_DECL | CLASS_BODY | KT_CLASS_BODY
            )
        })
        .unwrap_or_else(|| statement.clone());
    scope
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| t.kind() == IDENT)
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        .collect()
}

fn pick_fresh_name(
    db: &dyn Db,
    file: SourceFile,
    base: &str,
    scope_names: &FxHashSet<SmolStr>,
    used: &mut FxHashSet<SmolStr>,
) -> String {
    let release = vlie_salsa::resolve_target_versions(db, file.file_id(db)).java;
    let is_valid = |candidate: &str| {
        if file.language(db).is_kotlin() {
            candidate.parse::<kotlin_make::Identifier>().is_ok()
        } else {
            java_make::Identifier::new(candidate, release, java_make::NameContext::Ordinary).is_ok()
        }
    };
    let clean = if is_valid(base) { base } else { "arg" };
    if !scope_names.contains(clean) && !used.contains(clean) {
        used.insert(SmolStr::new(clean));
        return clean.to_owned();
    }
    for n in 0u32.. {
        let candidate = format!("{clean}{n}");
        if is_valid(&candidate)
            && !scope_names.contains(candidate.as_str())
            && !used.contains(candidate.as_str())
        {
            used.insert(SmolStr::new(&candidate));
            return candidate;
        }
    }
    unreachable!("unbounded counter always finds an unused local name")
}
