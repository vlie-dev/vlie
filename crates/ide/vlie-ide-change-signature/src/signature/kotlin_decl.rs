// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Updating workspace Kotlin overriders of a changed Java method: name,
//! visibility widening, parameter annotations/modifiers/vararg toggles, and
//! return types.

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_parse_queries::positioning::significant_range;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind::*;
use vlie_type_model::Type;

use super::clash::{ParamSource, ResolvedParam, ResolvedReturn, ResolvedSignature};
use super::declaration::update_comment;
use super::family::{FamilyMember, value_parameter_nodes};
use super::list_text::{Item, replace_items};
use super::options::AccessModifier;
use crate::navigation::header_name;
use crate::refactor::change_signature::{Refusal, edits::Edits, list::List};
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};
use crate::rename::kotlin_name;

struct KtDeclCtx<'a, 'db> {
    db: &'db dyn Db,
    entry: &'a FamilyMember<'db>,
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
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let node = entry.cst_node(db).ok_or(Refusal::SyntaxError)?;
    let (param_list, old_params) = value_parameter_nodes(&node).ok_or(Refusal::SyntaxError)?;
    let mut writer = TypeWriter::new(db, file, node.text_range().start());

    let ctx = KtDeclCtx {
        db,
        entry,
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
        edits.replace(name_tok.text_range(), kotlin_name(&sig.new_name));
    }

    if sig.params_changed {
        let list = List::of(&param_list).ok_or(Refusal::SyntaxError)?;
        if list.len() != old_params.len() {
            return Err(Refusal::SyntaxError);
        }
        let mut items = Vec::with_capacity(sig.params.len());
        for param in &sig.params {
            items.push(match param.source {
                ParamSource::Existing(old) => {
                    let mut changed = Edits::default();
                    edit_kotlin_param(&ctx, &old_params[old], param, &mut writer, &mut changed)?;
                    Item {
                        old: Some(old),
                        text: changed.text(source, list.item(old)),
                    }
                }
                ParamSource::Added { .. } => {
                    let semantic = param.semantic_type.ok_or(Refusal::UnrepresentableType)?;
                    let ty = write_adapted_kotlin_type(&ctx, semantic, &mut writer)?;
                    let prefix = if param.is_vararg { "vararg " } else { "" };
                    Item {
                        old: None,
                        text: format!("{prefix}{}: {ty}", kotlin_name(&param.name)),
                    }
                }
            });
        }
        replace_items(&param_list, source, &items, edits)?;
        update_comment(&node, &old_params, sig, edits);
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
            ResolvedReturn::Type(semantic) => {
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

/// Gives the parameter `old_node` the name and type of `param`, and keeps its
/// annotations, other modifiers and comments.
fn edit_kotlin_param<'db>(
    ctx: &KtDeclCtx<'_, 'db>,
    old_node: &SyntaxNode,
    param: &ResolvedParam<'db>,
    writer: &mut TypeWriter<'db>,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let mut add_vararg = false;
    if param.vararg_changed {
        let vararg_tok = old_node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| t.text() == "vararg");
        if param.is_vararg && vararg_tok.is_none() {
            add_vararg = true;
        } else if !param.is_vararg
            && let Some(tok) = vararg_tok
        {
            let end = tok
                .next_token()
                .filter(|next| next.kind() == WHITESPACE)
                .map_or(tok.text_range().end(), |ws| ws.text_range().end());
            edits.replace(TextRange::new(tok.text_range().start(), end), "");
        }
    }
    if add_vararg && param.name_changed {
        let name_tok = header_name(old_node).ok_or(Refusal::SyntaxError)?;
        edits.replace(
            name_tok.text_range(),
            format!("vararg {}", kotlin_name(&param.name)),
        );
    } else if add_vararg {
        let name_tok = header_name(old_node).ok_or(Refusal::SyntaxError)?;
        edits.insert(name_tok.text_range().start(), "vararg ");
    } else if param.name_changed {
        let name_tok = header_name(old_node).ok_or(Refusal::SyntaxError)?;
        edits.replace(name_tok.text_range(), kotlin_name(&param.name));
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
        edits.replace(range, ty_str);
    }
    Ok(())
}

fn write_adapted_kotlin_type<'db>(
    ctx: &KtDeclCtx<'_, 'db>,
    semantic: Type<'db>,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    let adapted = ctx
        .sig
        .adapt(ctx.db, ctx.entry, semantic)
        .ok_or(Refusal::UnrepresentableType)?;
    match writer.write(adapted, Slot::Other) {
        Ok(TypeSyntax::Kotlin(kt)) => Ok(kt.syntax().text().to_string()),
        _ => Err(Refusal::UnrepresentableType),
    }
}
