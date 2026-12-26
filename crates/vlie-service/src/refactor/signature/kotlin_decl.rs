// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Updating workspace Kotlin overriders of a changed Java method: name,
//! visibility widening, parameter annotations/modifiers/vararg toggles, and
//! return types.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_common::SyntaxKind::*;
use vlie_parser::positioning::significant_range;
use vlie_parser::{AstNode, SyntaxNode};
use vlie_salsa::Db;
use vlie_types::Type;

use super::clash::{ParamSource, ResolvedParam, ResolvedReturn, ResolvedSignature};
use super::family::{FamilyMember, value_parameter_nodes};
use super::options::AccessModifier;
use crate::navigation::header_name;
use crate::refactor::change_signature::{Refusal, edits::Edits};
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};

struct KtDeclCtx<'a, 'db> {
    db: &'db dyn Db,
    entry: &'a FamilyMember<'db>,
    source: &'a str,
    root: &'a SyntaxNode,
    sig: &'a ResolvedSignature<'db>,
}

/// Updates a workspace Kotlin `KT_FUN_DECL` that overrides a changed Java
/// method in the same transaction, preserving parameter annotations and
/// modifiers and widening `protected` visibility when the Java base becomes
/// `public`.
pub(super) fn edit_kotlin_declaration<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    edits: &mut Edits,
    imports: &mut Vec<SmolStr>,
) -> Result<(), Refusal> {
    let file = entry.file;
    let source = file.content(db);
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let node = entry.cst_node(db).ok_or(Refusal::SyntaxError)?;
    let (param_list, old_params) = value_parameter_nodes(&node).ok_or(Refusal::SyntaxError)?;
    let mut writer = TypeWriter::new(db, file, node.text_range().start());

    let ctx = KtDeclCtx {
        db,
        entry,
        source,
        root: &root,
        sig,
    };

    if sig.access == Some(AccessModifier::Public)
        && let Some(mod_list) = node.children().find(|c| c.kind() == KT_MODIFIER_LIST)
        && let Some(vis_tok) = mod_list
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| matches!(t.text(), "protected" | "internal" | "private"))
    {
        edits.replace(vis_tok.text_range(), "public");
    }

    if sig.name_changed {
        let name_tok = header_name(&node).ok_or(Refusal::SyntaxError)?;
        edits.replace(name_tok.text_range(), sig.new_name.as_str());
    }

    if sig.params_changed {
        let mut rendered = Vec::with_capacity(sig.params.len());
        for param in &sig.params {
            match &param.source {
                ParamSource::Existing(old_idx) => {
                    let old_node = old_params.get(*old_idx).ok_or(Refusal::SyntaxError)?;
                    rendered.push(render_existing_kotlin_param(
                        &ctx,
                        old_node,
                        param,
                        &mut writer,
                    )?);
                }
                ParamSource::Added { .. } => {
                    let sem = param.semantic_type.ok_or(Refusal::UnrepresentableType)?;
                    let ty_str = write_adapted_kotlin_type(&ctx, sem, &mut writer)?;
                    let prefix = if param.is_vararg { "vararg " } else { "" };
                    rendered.push(format!("{prefix}{}: {ty_str}", param.name));
                }
            }
        }
        let open = param_list
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| t.kind() == L_PAREN)
            .ok_or(Refusal::SyntaxError)?;
        let close = param_list
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|t| t.kind() == R_PAREN)
            .last()
            .ok_or(Refusal::SyntaxError)?;
        edits.replace(
            TextRange::new(open.text_range().end(), close.text_range().start()),
            rendered.join(", "),
        );
    }

    if let Some(ret) = &sig.return_type {
        let colon = node
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| t.kind() == COLON && t.text_range().start() >= param_list.text_range().end());
        let ret_node = colon.as_ref().and_then(|c| {
            node.children().find(|ch| {
                ch.text_range().start() >= c.text_range().end()
                    && matches!(
                        ch.kind(),
                        KT_USER_TYPE | KT_NULLABLE_TYPE | KT_FUNCTION_TYPE | KT_PAREN_TYPE
                    )
            })
        });
        match ret {
            ResolvedReturn::Void => {
                if let (Some(c), Some(r)) = (colon, ret_node) {
                    edits.replace(
                        TextRange::new(c.text_range().start(), r.text_range().end()),
                        "",
                    );
                }
            }
            ResolvedReturn::Type { semantic, .. } => {
                let ty_str = write_adapted_kotlin_type(&ctx, *semantic, &mut writer)?;
                if let Some(r) = ret_node {
                    let range = significant_range(&root, r.text_range());
                    edits.replace(range, ty_str);
                } else {
                    edits.insert(param_list.text_range().end(), &format!(": {ty_str}"));
                }
            }
        }
    }

    imports.extend(writer.imports().iter().cloned());
    Ok(())
}

/// Surgically edits an existing Kotlin parameter's name, type, and/or `vararg`
/// modifier while preserving any annotations and other modifiers verbatim.
fn render_existing_kotlin_param<'db>(
    ctx: &KtDeclCtx<'_, 'db>,
    old_node: &SyntaxNode,
    param: &ResolvedParam<'db>,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    let full_range = significant_range(ctx.root, old_node.text_range());
    if !param.type_changed && !param.name_changed && !param.vararg_changed {
        return Ok(ctx.source[std::ops::Range::<usize>::from(full_range)].to_owned());
    }
    let mut local_edits = Edits::default();
    if param.vararg_changed {
        let vararg_tok = old_node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| t.text() == "vararg");
        if param.is_vararg && vararg_tok.is_none() {
            let name_tok = header_name(old_node).ok_or(Refusal::SyntaxError)?;
            local_edits.insert(name_tok.text_range().start(), "vararg ");
        } else if !param.is_vararg
            && let Some(tok) = vararg_tok
        {
            let end = tok
                .next_token()
                .filter(|next| next.kind() == WHITESPACE)
                .map_or(tok.text_range().end(), |ws| ws.text_range().end());
            local_edits.replace(TextRange::new(tok.text_range().start(), end), "");
        }
    }
    if param.name_changed {
        let name_tok = header_name(old_node).ok_or(Refusal::SyntaxError)?;
        local_edits.replace(name_tok.text_range(), param.name.as_str());
    }
    if param.type_changed {
        let sem = param.semantic_type.ok_or(Refusal::UnrepresentableType)?;
        let ty_str = write_adapted_kotlin_type(ctx, sem, writer)?;
        let ty_node = old_node
            .children()
            .find(|c| {
                matches!(
                    c.kind(),
                    KT_USER_TYPE | KT_NULLABLE_TYPE | KT_FUNCTION_TYPE | KT_PAREN_TYPE
                )
            })
            .ok_or(Refusal::SyntaxError)?;
        let range = significant_range(ctx.root, ty_node.text_range());
        local_edits.replace(range, ty_str);
    }
    Ok(local_edits.text(ctx.source, full_range))
}

fn write_adapted_kotlin_type<'db>(
    ctx: &KtDeclCtx<'_, 'db>,
    semantic: Type<'db>,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    let adapted = vlie_infer::adapt_member_type(
        ctx.db,
        vlie_infer::MemberRef {
            file: ctx.sig.primary_file,
            owner: ctx.sig.primary_owner,
            index: ctx.sig.primary_index,
        },
        vlie_infer::MemberRef {
            file: ctx.entry.file.file_id(ctx.db),
            owner: ctx.entry.owner,
            index: ctx.entry.member.index,
        },
        semantic,
    )
    .ok_or(Refusal::UnrepresentableType)?;
    match writer.write(adapted, Slot::Other) {
        Ok(TypeSyntax::Kotlin(kt)) => Ok(kt.syntax().text().to_string()),
        _ => Err(Refusal::UnrepresentableType),
    }
}
