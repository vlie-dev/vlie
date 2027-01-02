// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Delegating overload generation for `keep_delegating_overload`.

use smol_str::SmolStr;
use vlie_core::JavaVersion;
use vlie_parse_queries::ast::java::{self, make};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind::*;

use super::clash::{ParamSource, ResolvedSignature};
use super::declaration::{
    ModifierKeyword, extract_java_modifiers, extract_java_type_params, keyword_to_make_modifier,
    write_adapted_java_type,
};
use super::exceptions::{added_defaults, declared_exceptions, extends};
use super::family::{FamilyMember, param_node_name};
use super::options::check_java_identifier;
use crate::navigation::header_name;
use crate::refactor::change_signature::Refusal;
use crate::refactor::types::TypeWriter;

/// Builds a Java delegating method or constructor with the old signature that
/// forwards to the new signature (passing old parameter names and rendered
/// default expressions, and including any newly added `throws` types).
pub(super) fn build_java_delegating_overload<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    node: &SyntaxNode,
    old_params: &[SyntaxNode],
    sig: &ResolvedSignature<'db>,
    release: JavaVersion,
    writer: &mut TypeWriter<'db>,
) -> Result<String, Refusal> {
    let (mut annotations, mut keywords) = extract_java_modifiers(node);
    // Drop only `@Override` / `@java.lang.Override`, preserving custom
    // annotations such as `@MyOverride`.
    annotations.retain(|ann| !is_override_annotation(ann));
    keywords.retain(|kw| *kw != ModifierKeyword::Abstract);
    if entry.is_interface_member
        && !keywords.contains(&ModifierKeyword::Static)
        && !keywords.contains(&ModifierKeyword::Private)
        && !keywords.contains(&ModifierKeyword::Default)
    {
        keywords.push(ModifierKeyword::Default);
    }
    let modifiers: Vec<make::Modifier<'_>> = annotations
        .iter()
        .map(make::Modifier::Annotation)
        .chain(keywords.iter().copied().map(keyword_to_make_modifier))
        .collect();
    let type_params = extract_java_type_params(node);

    let mut orig_params: Vec<java::Param> = Vec::with_capacity(old_params.len());
    let old_names: Vec<SmolStr> = old_params
        .iter()
        .map(|p| param_node_name(p).ok_or(Refusal::SyntaxError))
        .collect::<Result<Vec<_>, _>>()?;
    for p in old_params {
        orig_params.push(java::Param::cast(p.clone()).ok_or(Refusal::SyntaxError)?);
    }

    let insert_at = node.text_range().end();
    let mut forwarded = Vec::with_capacity(sig.params.len());
    for param in &sig.params {
        match &param.source {
            ParamSource::Existing(old_idx) => {
                let name = old_names.get(*old_idx).ok_or(Refusal::SyntaxError)?;
                forwarded.push(name.to_string());
            }
            ParamSource::Added { default } => {
                if let Some(expr) = default {
                    forwarded.push(expr.render(db, entry.file, insert_at, writer)?);
                }
            }
        }
    }
    for default in added_defaults(sig) {
        default.check_free(db, |name| old_names.iter().any(|old| old == name))?;
    }
    let arg_text = forwarded.join(", ");

    let throws = delegating_throws(db, entry, node, sig, writer)?;
    let ident = {
        let name = header_name(node).ok_or(Refusal::SyntaxError)?;
        check_java_identifier(name.text(), release, make::NameContext::Ordinary)?
    };
    let header = if entry.is_constructor {
        let built = make::constructor(&make::Constructor {
            modifiers: &modifiers,
            type_parameters: &type_params,
            name: &ident,
            parameters: &orig_params,
            throws: &throws,
            body: &make::block(&[]),
        });
        let text = built.syntax().text().to_string();
        text.strip_suffix(" {}")
            .unwrap_or(&text)
            .trim_end()
            .to_owned()
    } else {
        let written = node.children().find_map(java::Type::cast).map(|ty| {
            if let Some(dims) = node.children().find(|c| c.kind() == DIMENSIONS) {
                let combined = format!(
                    "{}{}",
                    ty.syntax().text().to_string().trim(),
                    dims.text().to_string().trim()
                );
                super::options::parse_java_type(&combined)
                    .map(|(_, parsed)| parsed)
                    .unwrap_or(ty)
            } else {
                ty
            }
        });
        let result = match &written {
            Some(ty) => make::MethodResult::Type(ty),
            None if sig.old_is_void => make::MethodResult::Void,
            None => return Err(Refusal::SyntaxError),
        };
        let built = make::method(&make::Method {
            modifiers: &modifiers,
            type_parameters: &type_params,
            result,
            name: &ident,
            parameters: &orig_params,
            throws: &throws,
            body: None,
        });
        let text = built.syntax().text().to_string();
        text.strip_suffix(';')
            .unwrap_or(&text)
            .trim_end()
            .to_owned()
    };

    let body = if entry.is_constructor {
        format!("{{ this({arg_text}); }}")
    } else if sig.old_is_void {
        format!("{{ {}({arg_text}); }}", sig.new_name)
    } else {
        format!("{{ return {}({arg_text}); }}", sig.new_name)
    };
    Ok(format!("{header} {body}"))
}

/// What the delegating overload throws: the types that `node` declares,
/// those that the method it calls newly declares, and those that evaluating
/// the new arguments throws.
fn delegating_throws<'db>(
    db: &'db dyn Db,
    entry: &FamilyMember<'db>,
    node: &SyntaxNode,
    sig: &ResolvedSignature<'db>,
    writer: &mut TypeWriter<'db>,
) -> Result<Vec<java::Type>, Refusal> {
    let mut throws: Vec<java::Type> = node
        .children()
        .find(|c| c.kind() == THROWS_LIST)
        .into_iter()
        .flat_map(|list| list.children().filter_map(java::Type::cast))
        .collect();
    if let Some(new_throws) = &sig.throws {
        let existing_texts: Vec<String> = throws
            .iter()
            .map(|t| t.syntax().text().to_string().trim().to_owned())
            .collect();
        for sem in new_throws {
            let written = write_adapted_java_type(db, entry, sig, *sem, writer)?;
            let text = written.syntax().text().to_string();
            if !existing_texts.iter().any(|e| e == text.trim()) {
                throws.push(written);
            }
        }
    }
    let mut declared = declared_exceptions(db, entry.member, entry.file);
    declared.extend(sig.throws.iter().flatten());
    for thrown in added_defaults(sig).flat_map(|default| default.thrown.iter().copied()) {
        if !declared
            .iter()
            .any(|&by| extends(db, entry.view, thrown, by))
        {
            throws.push(write_adapted_java_type(db, entry, sig, thrown, writer)?);
            declared.push(thrown);
        }
    }
    Ok(throws)
}

fn is_override_annotation(ann: &java::Annotation) -> bool {
    let text = ann.syntax().text().to_string();
    let name = text
        .trim()
        .strip_prefix('@')
        .unwrap_or(text.trim())
        .split('(')
        .next()
        .unwrap_or_default()
        .trim();
    name == "Override" || name == "java.lang.Override"
}
