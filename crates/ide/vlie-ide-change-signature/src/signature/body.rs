// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Body invariant checks (removed-parameter usage, local/pattern/parameter
//! name collisions, field/property capture) and body parameter renames.

use std::borrow::Cow;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind::*;

use super::clash::{ParamSource, ResolvedSignature};
use super::family::{FamilyMember, param_node_name, value_parameter_nodes};
use crate::navigation::{header_name, names, symbol_at};
use crate::refactor::change_signature::{Refusal, edits::Edits};
use crate::references::ReferenceKind;
use crate::rename::kotlin_name;

struct BodyCtx<'a, 'db> {
    db: &'db VlieDatabase,
    file: SourceFile,
    root: &'a SyntaxNode,
    node: &'a SyntaxNode,
    old_params: &'a [SyntaxNode],
    sig: &'a ResolvedSignature<'db>,
}

/// Renames the parameters in the body of `entry`. This comes before the calls
/// are rewritten, so that a call in the body takes the renamed ones with it.
///
/// # Errors
/// Returns [`Refusal::Used`] for a removed parameter that the body uses, and
/// [`Refusal::InvalidOption`] for a new name that means something else there.
pub(super) fn prepare_body_edits<'db>(
    db: &'db VlieDatabase,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let file = entry.file;
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let node = entry.cst_node(db).ok_or(Refusal::SyntaxError)?;
    let (param_list, old_params) = value_parameter_nodes(&node).ok_or(Refusal::SyntaxError)?;
    check_family_member_param_names(&old_params, sig)?;

    let ctx = BodyCtx {
        db,
        file,
        root: &root,
        node: &node,
        old_params: &old_params,
        sig,
    };
    let Some(body_range) = body_range_of(&node, &param_list) else {
        return Ok(());
    };
    check_removed_params_unused(&ctx, body_range)?;
    check_and_rename_body_parameters(&ctx, body_range, edits)?;
    Ok(())
}

/// Checks that the resulting parameter names of `entry` contain no duplicates
/// (even when an overrider uses different parameter names than the primary
/// declaration).
fn check_family_member_param_names(
    old_params: &[SyntaxNode],
    sig: &ResolvedSignature<'_>,
) -> Result<(), Refusal> {
    let mut final_names: FxHashSet<SmolStr> = FxHashSet::default();
    for param in &sig.params {
        let effective_name = match &param.source {
            ParamSource::Existing(old_idx) if !param.name_changed => old_params
                .get(*old_idx)
                .and_then(param_node_name)
                .unwrap_or_else(|| param.name.clone()),
            _ => param.name.clone(),
        };
        if !final_names.insert(effective_name.clone()) {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "parameter name `{effective_name}` collides with an existing parameter in an \
                 overrider"
            )));
        }
    }
    Ok(())
}

/// Refuses with [`Refusal::Used`] if any removed parameter is still referenced
/// in the body.
fn check_removed_params_unused(
    ctx: &BodyCtx<'_, '_>,
    body_range: TextRange,
) -> Result<(), Refusal> {
    let kept: FxHashSet<usize> = ctx
        .sig
        .params
        .iter()
        .filter_map(|p| match p.source {
            ParamSource::Existing(i) => Some(i),
            ParamSource::Added { .. } => None,
        })
        .collect();
    let refs = crate::file_references(ctx.db, ctx.file);
    for (idx, old_node) in ctx.old_params.iter().enumerate() {
        if kept.contains(&idx) {
            continue;
        }
        let Some(name_tok) = header_name(old_node) else {
            continue;
        };
        if let Some(local @ DefKind::Local { .. }) =
            symbol_at(ctx.db, ctx.file, name_tok.text_range().start())
        {
            let used = refs
                .of(&local)
                .iter()
                .filter(|(range, kind)| {
                    *kind != ReferenceKind::Declaration && body_range.contains_range(*range)
                })
                .any(|(range, _)| {
                    ctx.root
                        .covering_element(*range)
                        .into_token()
                        .is_none_or(|tok| !is_kotlin_arg_label(&tok))
                });
            if used {
                return Err(Refusal::Used);
            }
            let spelled = vlie_parse_queries::identifier_name(name_tok.text());
            let unresolved_match = ctx
                .node
                .descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .filter(|tok| {
                    tok.kind() == IDENT
                        && body_range.contains_range(tok.text_range())
                        && names(tok, spelled)
                        && !is_kotlin_arg_label(tok)
                })
                .any(|tok| {
                    symbol_at(ctx.db, ctx.file, tok.text_range().start())
                        .is_none_or(|sym| sym == local)
                });
            if unresolved_match {
                return Err(Refusal::Used);
            }
        }
    }
    Ok(())
}

/// The range of a Java or Kotlin declaration's body (covering both block
/// bodies and Kotlin `= expr` expression bodies).
fn body_range_of(node: &SyntaxNode, param_list: &SyntaxNode) -> Option<TextRange> {
    if let Some(block) = node
        .children()
        .find(|c| matches!(c.kind(), BLOCK | KT_BLOCK))
    {
        return Some(block.text_range());
    }
    if node.kind() == KT_FUN_DECL {
        let eq = node
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| t.kind() == EQ && t.text_range().start() >= param_list.text_range().end())?;
        return Some(TextRange::new(
            eq.text_range().end(),
            node.text_range().end(),
        ));
    }
    None
}

/// The names that the body declares itself.
fn declared_names(ctx: &BodyCtx<'_, '_>, body_range: TextRange) -> FxHashSet<SmolStr> {
    let mut declared_in_body: FxHashSet<SmolStr> = FxHashSet::default();
    let mut stack: Vec<SyntaxNode> = ctx.node.children().collect();
    while let Some(node) = stack.pop() {
        if !body_range.contains_range(node.text_range())
            && !node.text_range().contains_range(body_range)
        {
            continue;
        }
        // Declarations inside nested or anonymous classes live in their own
        // scope and do not collide with the enclosing method's parameters
        // (JLS 6.4).
        if matches!(
            node.kind(),
            CLASS_BODY
                | CLASS_DECL
                | INTERFACE_DECL
                | ENUM_DECL
                | RECORD_DECL
                | ANNOTATION_DECL
                | KT_CLASS_BODY
                | KT_CLASS_DECL
                | KT_OBJECT_DECL
        ) {
            continue;
        }
        if body_range.contains_range(node.text_range())
            && matches!(
                node.kind(),
                DECLARATOR
                    | FOR_EACH_STMT
                    | CATCH_CLAUSE
                    | PARAM
                    | TYPE_PATTERN
                    | RECORD_PATTERN
                    | KT_PROPERTY_DECL
                    | KT_PARAM
                    | KT_LAMBDA_PARAM
                    | KT_DESTRUCTURING_COMPONENT
            )
            && let Some(tok) = header_name(&node)
        {
            declared_in_body.insert(vlie_parse_queries::identifier_name(tok.text()).into());
        }
        stack.extend(node.children());
    }
    declared_in_body
}

/// Every simple name of the body that isn't a parameter of the function: a
/// field, a local around the class, or a class or package that a parameter of
/// the name would obscure (JLS 6.4.2).
fn other_simple_names(ctx: &BodyCtx<'_, '_>, body_range: TextRange) -> FxHashSet<SmolStr> {
    let own: FxHashSet<DefKind<'_>> = ctx
        .old_params
        .iter()
        .filter_map(header_name)
        .filter_map(|name| symbol_at(ctx.db, ctx.file, name.text_range().start()))
        .collect();
    let mut other_names: FxHashSet<SmolStr> = FxHashSet::default();
    for tok in ctx
        .node
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| t.kind() == IDENT && body_range.contains_range(t.text_range()))
    {
        if !is_unqualified_name_use(&tok) {
            continue;
        }
        let symbol = symbol_at(ctx.db, ctx.file, tok.text_range().start());
        let inner_local = matches!(
            symbol,
            Some(DefKind::Local { body_owner, .. })
                if body_range.contains(vlie_hir_queries::body_base_offset(ctx.db, body_owner))
        );
        if !inner_local
            && !symbol.is_some_and(|symbol| {
                matches!(symbol, DefKind::Function(_)) || own.contains(&symbol)
            })
        {
            other_names.insert(vlie_parse_queries::identifier_name(tok.text()).into());
        }
    }
    other_names
}

fn check_and_rename_body_parameters(
    ctx: &BodyCtx<'_, '_>,
    body_range: TextRange,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let declared_in_body = declared_names(ctx, body_range);
    let other_names = other_simple_names(ctx, body_range);

    for param in &ctx.sig.params {
        let introduced = matches!(param.source, ParamSource::Added { .. }) || param.name_changed;
        if !introduced {
            continue;
        }
        if declared_in_body.contains(&param.name) {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "parameter name `{}` collides with a local or pattern variable in the body",
                param.name
            )));
        }
        if other_names.contains(&param.name) {
            return Err(Refusal::InvalidOption(format_smolstr!(
                "parameter name `{}` would hide what the body uses that name for; choose another",
                param.name
            )));
        }
    }

    let refs = crate::file_references(ctx.db, ctx.file);
    for param in &ctx.sig.params {
        let ParamSource::Existing(old_idx) = param.source else {
            continue;
        };
        if !param.name_changed {
            continue;
        }
        let Some(old_node) = ctx.old_params.get(old_idx) else {
            continue;
        };
        let Some(old_tok) = header_name(old_node) else {
            continue;
        };
        let Some(local @ DefKind::Local { .. }) =
            symbol_at(ctx.db, ctx.file, old_tok.text_range().start())
        else {
            continue;
        };
        let name = if ctx.file.language(ctx.db).is_kotlin() {
            kotlin_name(&param.name)
        } else {
            Cow::Borrowed(param.name.as_str())
        };
        for &(range, kind) in refs.of(&local) {
            if kind == ReferenceKind::Declaration || !body_range.contains_range(range) {
                continue;
            }
            if ctx
                .root
                .covering_element(range)
                .into_token()
                .is_some_and(|tok| is_kotlin_arg_label(&tok))
            {
                continue;
            }
            edits.replace(range, &*name);
        }
    }
    Ok(())
}

/// Whether `tok` is an unqualified identifier in an expression (`count`, NOT
/// `this.count` or `obj.count`).
fn is_unqualified_name_use(tok: &SyntaxToken) -> bool {
    let Some(name_ref) = tok.parent() else {
        return false;
    };
    if !matches!(name_ref.kind(), NAME_REF | KT_NAME_REF) {
        return false;
    }
    let Some(expr) = name_ref.parent() else {
        return false;
    };
    if !matches!(expr.kind(), NAME_EXPR | KT_NAME_EXPR) {
        return false;
    }
    !expr.parent().is_some_and(|p| {
        matches!(
            p.kind(),
            FIELD_ACCESS_EXPR | KT_DOT_EXPR | KT_SAFE_ACCESS_EXPR
        ) && p.last_child().as_ref() == Some(&expr)
    })
}

fn is_kotlin_arg_label(token: &SyntaxToken) -> bool {
    token.parent().is_some_and(|name| {
        name.kind() == KT_NAME_REF && name.parent().is_some_and(|arg| arg.kind() == KT_VALUE_ARG)
    })
}
