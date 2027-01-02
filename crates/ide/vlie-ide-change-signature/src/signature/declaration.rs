// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Surgical Java declaration header edits, Javadoc `@param` maintenance,
//! and optional delegating overload insertion.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::JavaVersion;
use vlie_parse_queries::ast::java::{self, make};
use vlie_parse_queries::positioning::significant_range;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind::*;
use vlie_type_model::Type;

use super::clash::{ParamSource, ResolvedParam, ResolvedReturn, ResolvedSignature};
use super::delegate::build_java_delegating_overload;
use super::family::{FamilyMember, param_node_name, value_parameter_nodes};
use super::kotlin_decl::edit_kotlin_declaration;
use super::list_text::{Item, replace_items};
use super::options::{AccessModifier, check_java_identifier};
use crate::navigation::header_name;
use crate::refactor::change_signature::{Refusal, doc, edits::Edits, list::List};
use crate::refactor::types::{Slot, TypeSyntax, TypeWriter};

struct JavaDeclCtx<'a, 'db> {
    db: &'db dyn Db,
    entry: &'a FamilyMember<'db>,
    source: &'a str,
    root: &'a SyntaxNode,
    node: &'a SyntaxNode,
    param_list: &'a SyntaxNode,
    old_params: &'a [SyntaxNode],
    sig: &'a ResolvedSignature<'db>,
    release: JavaVersion,
}

/// Applies surgical header, Javadoc, and optional delegating-overload edits
/// for `entry` into `edits`, collecting required imports in `imports`.
pub(super) fn edit_declaration_header<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    edits: &mut Edits,
    imports: &mut Vec<SmolStr>,
) -> Result<(), Refusal> {
    if entry.is_kotlin(db) {
        return edit_kotlin_declaration(db, entry, sig, edits, imports);
    }
    edit_java_declaration_header(db, entry, sig, edits, imports)
}

fn edit_java_declaration_header<'db>(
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
    let release = vlie_salsa::resolve_target_versions(db, file.file_id(db)).java;
    let sig_start = significant_range(&root, node.text_range()).start();
    let mut writer = TypeWriter::new(db, file, sig_start);

    let ctx = JavaDeclCtx {
        db,
        entry,
        source,
        root: &root,
        node: &node,
        param_list: &param_list,
        old_params: &old_params,
        sig,
        release,
    };

    let delegating = if sig.keep_delegating_overload && (entry.is_root || entry.is_constructor) {
        Some(build_java_delegating_overload(
            db,
            entry,
            &node,
            &old_params,
            sig,
            release,
            &mut writer,
        )?)
    } else {
        None
    };

    if sig.access.is_some() {
        edit_java_access(&ctx, edits);
    }

    if !entry.is_constructor
        && let Some(ret) = &sig.return_type
    {
        edit_java_return_type(&ctx, ret, &mut writer, edits)?;
    }

    if sig.name_changed && !entry.is_constructor {
        let name_tok = header_name(&node).ok_or(Refusal::SyntaxError)?;
        edits.replace(name_tok.text_range(), sig.new_name.as_str());
    }

    if sig.params_changed {
        edit_java_params(&ctx, &mut writer, edits)?;
    }

    if let Some(new_throws) = &sig.throws {
        edit_java_throws(&ctx, new_throws, &mut writer, edits)?;
    }

    update_comment(&node, &old_params, sig, edits);

    if let Some(delegating_text) = delegating {
        let indent = line_indent(source, sig_start);
        let newline = vlie_formatter::line_ending(source);
        let insert_at = significant_range(&root, node.text_range()).end();
        edits.insert(insert_at, &format!("{newline}{indent}{delegating_text}"));
    }

    imports.extend(writer.imports().iter().cloned());
    Ok(())
}

fn edit_java_access(ctx: &JavaDeclCtx<'_, '_>, edits: &mut Edits) {
    let Some(requested) = ctx.sig.access else {
        return;
    };
    let mod_list = ctx.node.children().find(|c| c.kind() == MODIFIER_LIST);
    let existing_tok = mod_list.as_ref().and_then(|list| {
        list.children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| matches!(t.kind(), PUBLIC_KW | PROTECTED_KW | PRIVATE_KW))
    });
    let current = existing_tok
        .as_ref()
        .map(|t| match t.kind() {
            PUBLIC_KW => AccessModifier::Public,
            PROTECTED_KW => AccessModifier::Protected,
            _ => AccessModifier::Private,
        })
        .unwrap_or(if ctx.entry.is_interface_member {
            AccessModifier::Public
        } else {
            AccessModifier::Package
        });

    let effective = effective_member_access(ctx.entry, current, requested);
    if effective == current {
        return;
    }
    let keyword = |kind| {
        mod_list.as_ref().and_then(|list| {
            list.children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| t.kind() == kind)
        })
    };
    if ctx.entry.is_interface_member {
        // An instance method with a body is `private` or `default` (JLS 9.4).
        if let Some(default) = keyword(DEFAULT_KW) {
            if let Some(public) = keyword(PUBLIC_KW) {
                let end = public
                    .next_token()
                    .filter(|next| next.kind() == WHITESPACE)
                    .map_or(public.text_range().end(), |ws| ws.text_range().end());
                edits.replace(TextRange::new(public.text_range().start(), end), "");
            }
            edits.replace(default.text_range(), "private");
            return;
        }
        if let Some(private) = keyword(PRIVATE_KW)
            && keyword(STATIC_KW).is_none()
        {
            edits.replace(private.text_range(), "default");
            return;
        }
    }

    let new_kw = match effective {
        AccessModifier::Public => Some("public"),
        AccessModifier::Protected => Some("protected"),
        AccessModifier::Private => Some("private"),
        AccessModifier::Package => None,
    };

    match (existing_tok, new_kw) {
        (Some(tok), Some(kw)) => {
            edits.replace(tok.text_range(), kw);
        }
        (Some(tok), None) => {
            let end = tok
                .next_token()
                .filter(|next| next.kind() == WHITESPACE)
                .map_or(tok.text_range().end(), |ws| ws.text_range().end());
            edits.replace(TextRange::new(tok.text_range().start(), end), "");
        }
        (None, Some(kw)) => {
            let insert_at = first_non_annotation_token_start(ctx.root, ctx.node);
            edits.insert(insert_at, &format!("{kw} "));
        }
        (None, None) => {}
    }
}

/// Computes the effective access modifier for `entry` given its `current`
/// access and the `requested` change.
pub(super) fn effective_member_access(
    entry: &FamilyMember<'_>,
    current: AccessModifier,
    requested: AccessModifier,
) -> AccessModifier {
    if entry.is_interface_member {
        if requested == AccessModifier::Private {
            AccessModifier::Private
        } else {
            AccessModifier::Public
        }
    } else if !entry.is_root && current > requested {
        current
    } else {
        requested
    }
}

fn first_non_annotation_token_start(root: &SyntaxNode, node: &SyntaxNode) -> TextSize {
    if let Some(mod_list) = node.children().find(|c| c.kind() == MODIFIER_LIST) {
        if let Some(first_kw) = mod_list
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| !t.kind().is_trivia())
        {
            return first_kw.text_range().start();
        }
        let after_mods = mod_list.text_range().end();
        if let Some(tok) = node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| !t.kind().is_trivia() && t.text_range().start() >= after_mods)
        {
            return tok.text_range().start();
        }
    }
    significant_range(root, node.text_range()).start()
}

fn edit_java_return_type<'db>(
    ctx: &JavaDeclCtx<'_, 'db>,
    ret: &ResolvedReturn<'db>,
    writer: &mut TypeWriter<'db>,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let new_text = match ret {
        ResolvedReturn::Void => "void".to_owned(),
        ResolvedReturn::Type(semantic) => {
            let written = write_adapted_java_type(ctx.db, ctx.entry, ctx.sig, *semantic, writer)?;
            written.syntax().text().to_string()
        }
    };
    if let Some(void_tok) = ctx
        .node
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == VOID_KW)
    {
        edits.replace(void_tok.text_range(), new_text);
    } else if let Some(ty_node) = ctx.node.children().find(|c| {
        c.text_range().end() <= ctx.param_list.text_range().start()
            && matches!(c.kind(), CLASS_TYPE | PRIMITIVE_TYPE | ARRAY_TYPE)
    }) {
        let range = significant_range(ctx.root, ty_node.text_range());
        edits.replace(range, new_text);
        if let Some(dims) = ctx.node.children().find(|c| {
            c.kind() == DIMENSIONS && c.text_range().start() >= ctx.param_list.text_range().end()
        }) {
            edits.replace(dims.text_range(), "");
        }
    } else {
        return Err(Refusal::SyntaxError);
    }
    Ok(())
}

fn edit_java_params<'db>(
    ctx: &JavaDeclCtx<'_, 'db>,
    writer: &mut TypeWriter<'db>,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    // The receiver parameter `C this` comes before those that take a value.
    let receivers: Vec<TextRange> = ctx
        .param_list
        .children()
        .filter(|p| p.kind() == PARAM && vlie_item_tree::decl_syntax::is_receiver_parameter(p))
        .map(|receiver| significant_range(ctx.root, receiver.text_range()))
        .collect();
    let list = List::of(ctx.param_list).ok_or(Refusal::SyntaxError)?;
    if list.len() != receivers.len() + ctx.old_params.len() {
        return Err(Refusal::SyntaxError);
    }
    let mut items: Vec<Item> = (0..receivers.len())
        .map(|index| Item {
            old: Some(index),
            text: ctx.source[list.item(index)].to_owned(),
        })
        .collect();
    for param in &ctx.sig.params {
        items.push(match param.source {
            ParamSource::Existing(old) => {
                let index = receivers.len() + old;
                let mut changed = Edits::default();
                edit_java_param(ctx, old, param, writer, &mut changed)?;
                Item {
                    old: Some(index),
                    text: changed.text(ctx.source, list.item(index)),
                }
            }
            ParamSource::Added { .. } => Item {
                old: None,
                text: added_java_param(ctx, param, writer)?,
            },
        });
    }
    replace_items(ctx.param_list, ctx.source, &items, edits)
}

/// Gives the old parameter at `old` the name and type of `param`, and keeps
/// its annotations, modifiers and comments.
fn edit_java_param<'db>(
    ctx: &JavaDeclCtx<'_, 'db>,
    old: usize,
    param: &ResolvedParam<'db>,
    writer: &mut TypeWriter<'db>,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let node = ctx.old_params.get(old).ok_or(Refusal::SyntaxError)?;
    if param.name_changed {
        let name = header_name(node).ok_or(Refusal::SyntaxError)?;
        edits.replace(name.text_range(), param.name.as_str());
    }
    if !param.type_changed && !param.vararg_changed {
        return Ok(());
    }
    let ty = node
        .children()
        .find(|c| matches!(c.kind(), CLASS_TYPE | PRIMITIVE_TYPE | ARRAY_TYPE))
        .map(|ty| significant_range(ctx.root, ty.text_range()))
        .ok_or(Refusal::SyntaxError)?;
    let ellipsis = node
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == ELLIPSIS);
    let dimensions = node.children().find(|c| c.kind() == DIMENSIONS);
    let mut written = if param.type_changed {
        let semantic = param.semantic_type.ok_or(Refusal::UnrepresentableType)?;
        write_adapted_java_type(ctx.db, ctx.entry, ctx.sig, semantic, writer)?
            .syntax()
            .text()
            .to_string()
    } else {
        ctx.source[ty].to_owned()
    };
    // `int a[]` can't be of variable arity, so its brackets join the type.
    if let Some(dimensions) = dimensions
        && (param.type_changed || param.is_vararg)
    {
        if !param.type_changed {
            written.push_str(dimensions.text().to_string().trim());
        }
        edits.replace(dimensions.text_range(), "");
    }
    match ellipsis {
        Some(ellipsis) if !param.is_vararg => edits.replace(ellipsis.text_range(), ""),
        None if param.is_vararg => written.push_str("..."),
        _ => {}
    }
    edits.replace(ty, written);
    Ok(())
}

fn added_java_param<'db>(
    ctx: &JavaDeclCtx<'_, 'db>,
    param: &ResolvedParam<'db>,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    let semantic = param.semantic_type.ok_or(Refusal::UnrepresentableType)?;
    let ty = write_adapted_java_type(ctx.db, ctx.entry, ctx.sig, semantic, writer)?;
    let name = check_java_identifier(&param.name, ctx.release, make::NameContext::Ordinary)?;
    let built = if param.is_vararg {
        make::vararg_parameter(&[], &ty, &name)
    } else {
        make::parameter(&[], &ty, &name)
    };
    Ok(built.syntax().text().to_string())
}

fn edit_java_throws<'db>(
    ctx: &JavaDeclCtx<'_, 'db>,
    new_throws: &[Type<'db>],
    writer: &mut TypeWriter<'db>,
    edits: &mut Edits,
) -> Result<(), Refusal> {
    let mut rendered = Vec::with_capacity(new_throws.len());
    for sem in new_throws {
        let written = write_adapted_java_type(ctx.db, ctx.entry, ctx.sig, *sem, writer)?;
        rendered.push(written.syntax().text().to_string());
    }
    let throws_kw = ctx
        .node
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == THROWS_KW);
    let throws_list = ctx.node.children().find(|c| c.kind() == THROWS_LIST);

    match (throws_kw, throws_list) {
        (Some(kw), Some(list)) => {
            if rendered.is_empty() {
                let start = kw
                    .prev_token()
                    .filter(|t| t.kind() == WHITESPACE)
                    .map_or(kw.text_range().start(), |ws| ws.text_range().start());
                let end = significant_range(ctx.root, list.text_range()).end();
                edits.replace(TextRange::new(start, end), "");
            } else {
                let range = significant_range(ctx.root, list.text_range());
                edits.replace(range, rendered.join(", "));
            }
        }
        _ => {
            if !rendered.is_empty() {
                let after = ctx
                    .node
                    .children()
                    .find(|c| {
                        c.kind() == DIMENSIONS
                            && c.text_range().start() >= ctx.param_list.text_range().end()
                    })
                    .map_or(ctx.param_list.text_range().end(), |d| d.text_range().end());
                edits.insert(after, &format!(" throws {}", rendered.join(", ")));
            }
        }
    }
    Ok(())
}

/// Writes `semantic`, a type of the primary declaration, as the declaration
/// of `entry` has it.
///
/// # Errors
/// Returns [`Refusal::UnrepresentableType`] for a type that can't be written
/// there.
pub(super) fn write_adapted_java_type<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    sig: &ResolvedSignature<'db>,
    semantic: Type<'db>,
    writer: &mut TypeWriter<'db>,
) -> Result<java::Type, Refusal> {
    let adapted = sig
        .adapt(db, entry, semantic)
        .ok_or(Refusal::UnrepresentableType)?;
    match writer.write(adapted, Slot::Other) {
        Ok(TypeSyntax::Java(ty)) => Ok(ty),
        _ => Err(Refusal::UnrepresentableType),
    }
}

fn line_indent(source: &str, offset: TextSize) -> &str {
    let before = &source[..usize::from(offset)];
    let line = before.rsplit('\n').next().unwrap_or_default();
    let trimmed_len = line.trim_start_matches([' ', '\t']).len();
    &line[..line.len() - trimmed_len]
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ModifierKeyword {
    Public,
    Protected,
    Private,
    Static,
    Final,
    Abstract,
    Default,
    Native,
    Synchronized,
    Strictfp,
}

pub(super) fn keyword_to_make_modifier<'a>(kw: ModifierKeyword) -> make::Modifier<'a> {
    match kw {
        ModifierKeyword::Public => make::Modifier::Public,
        ModifierKeyword::Protected => make::Modifier::Protected,
        ModifierKeyword::Private => make::Modifier::Private,
        ModifierKeyword::Static => make::Modifier::Static,
        ModifierKeyword::Final => make::Modifier::Final,
        ModifierKeyword::Abstract => make::Modifier::Abstract,
        ModifierKeyword::Default => make::Modifier::Default,
        ModifierKeyword::Native => make::Modifier::Native,
        ModifierKeyword::Synchronized => make::Modifier::Synchronized,
        ModifierKeyword::Strictfp => make::Modifier::Strictfp,
    }
}

pub(super) fn extract_java_modifiers(
    node: &SyntaxNode,
) -> (Vec<java::Annotation>, Vec<ModifierKeyword>) {
    let mut annotations = Vec::new();
    let mut keywords = Vec::new();
    let Some(list) = node.children().find(|c| c.kind() == MODIFIER_LIST) else {
        return (annotations, keywords);
    };
    for child in list.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Node(n) => {
                if let Some(ann) = java::Annotation::cast(n) {
                    annotations.push(ann);
                }
            }
            rowan::NodeOrToken::Token(tok) => {
                let kw = match tok.kind() {
                    PUBLIC_KW => Some(ModifierKeyword::Public),
                    PROTECTED_KW => Some(ModifierKeyword::Protected),
                    PRIVATE_KW => Some(ModifierKeyword::Private),
                    STATIC_KW => Some(ModifierKeyword::Static),
                    FINAL_KW => Some(ModifierKeyword::Final),
                    ABSTRACT_KW => Some(ModifierKeyword::Abstract),
                    DEFAULT_KW => Some(ModifierKeyword::Default),
                    NATIVE_KW => Some(ModifierKeyword::Native),
                    SYNCHRONIZED_KW => Some(ModifierKeyword::Synchronized),
                    STRICTFP_KW => Some(ModifierKeyword::Strictfp),
                    _ => None,
                };
                if let Some(kw) = kw {
                    keywords.push(kw);
                }
            }
        }
    }
    (annotations, keywords)
}

pub(super) fn extract_java_type_params(node: &SyntaxNode) -> Vec<java::TypeParam> {
    node.children()
        .find(|c| c.kind() == TYPE_PARAM_LIST)
        .into_iter()
        .flat_map(|list| list.children().filter_map(java::TypeParam::cast))
        .collect()
}

/// Removes the `@param` tag of each removed parameter from the documentation
/// comment of `node`, and renames that of each renamed one.
pub(super) fn update_comment(
    node: &SyntaxNode,
    old_params: &[SyntaxNode],
    sig: &ResolvedSignature<'_>,
    edits: &mut Edits,
) {
    let comment = node
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .take_while(|tok| tok.kind().is_trivia())
        .filter(|tok| tok.kind() == DOC_COMMENT)
        .last();
    let Some(comment) = comment else {
        return;
    };
    let text = comment.text();
    let base = comment.text_range().start();

    let kept: FxHashSet<usize> = sig
        .params
        .iter()
        .filter_map(|p| match p.source {
            ParamSource::Existing(i) => Some(i),
            ParamSource::Added { .. } => None,
        })
        .collect();
    for (idx, old_node) in old_params.iter().enumerate() {
        if kept.contains(&idx) {
            continue;
        }
        let Some(old_name) = param_node_name(old_node) else {
            continue;
        };
        if let Some(tag) = doc::parameter_tag(text, &old_name)
            && let (Ok(s), Ok(e)) = (TextSize::try_from(tag.start), TextSize::try_from(tag.end))
        {
            edits.replace(TextRange::new(base + s, base + e), "");
        }
    }

    for param in &sig.params {
        let ParamSource::Existing(old_idx) = param.source else {
            continue;
        };
        if !param.name_changed {
            continue;
        }
        let Some(old_name) = old_params.get(old_idx).and_then(param_node_name) else {
            continue;
        };
        if let Some(tag) = doc::parameter_tag(text, &old_name) {
            let slice = &text[tag.clone()];
            if let Some(param_kw) = slice.find("@param") {
                let after_kw = &slice[param_kw + "@param".len()..];
                let skip = after_kw
                    .find(|c: char| !c.is_whitespace() && c != '[')
                    .unwrap_or(after_kw.len());
                let name_slice = &after_kw[skip..];
                if name_slice.starts_with(old_name.as_str()) {
                    let start_off = tag.start + param_kw + "@param".len() + skip;
                    let end_off = start_off + old_name.len();
                    if let (Ok(s), Ok(e)) =
                        (TextSize::try_from(start_off), TextSize::try_from(end_off))
                    {
                        edits.replace(TextRange::new(base + s, base + e), param.name.as_str());
                    }
                }
            }
        }
    }
}
