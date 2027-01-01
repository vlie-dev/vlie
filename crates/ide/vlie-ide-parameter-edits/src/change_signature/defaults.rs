// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Defaulted parameters and Java-compatible constant expressions.

use std::fmt::{Display, Write};

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::{Modifiers, TypeRef};
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::constant::Constant;

use super::declaration::may_read;
use super::default_check::{self, Added, WRITTEN_TYPES};
use super::effects::tokens;
use super::{Declaration, Refusal};

#[derive(Debug, PartialEq, Eq)]
pub struct AddedParameter {
    pub source: String,
    pub index: usize,
    pub name: SmolStr,
    pub expected: TypeRef,
    pub java_value: Option<String>,
}

impl AddedParameter {
    pub fn parse(
        declaration: &Declaration<'_>,
        index: usize,
        source: &str,
    ) -> Result<Self, Refusal> {
        if !declaration.is_kotlin() {
            return Err(Refusal::NotKotlin);
        }
        if index > declaration.parameters.len() {
            return Err(Refusal::ParameterPosition);
        }
        let text = format!("fun added({source}) {{}}");
        let parse =
            vlie_parse_queries::parse_text("added.kt", &text, Language::Kotlin, ParseMode::Full);
        let root = parse.cst();
        let function = root
            .children()
            .find(|node| node.kind() == SyntaxKind::KT_FUN_DECL)
            .ok_or(Refusal::SyntaxError)?;
        let list = function
            .children()
            .find(|node| node.kind() == SyntaxKind::KT_PARAM_LIST)
            .ok_or(Refusal::SyntaxError)?;
        let mut parameters = list
            .children()
            .filter(|node| node.kind() == SyntaxKind::KT_PARAM);
        let parameter = parameters.next().ok_or(Refusal::SyntaxError)?;
        let modifiers = modifiers(&parameter);
        if !parse.errors.is_empty()
            || parameters.next().is_some()
            || parameter.text().to_string().trim() != source.trim()
            || modifiers.contains(Modifiers::VARARG)
            // A constructor's property, which no function declares.
            || parameter
                .children_with_tokens()
                .any(|child| matches!(child.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
        {
            return Err(Refusal::SyntaxError);
        }
        let header = crate::navigation::header_name(&parameter).ok_or(Refusal::SyntaxError)?;
        let name = vlie_parse_queries::identifier_name(header.text());
        if declaration
            .item
            .params
            .iter()
            .any(|p| p.name.as_str() == name)
        {
            return Err(Refusal::DuplicateParameter);
        }
        if declaration.may_shadow(index, name) {
            return Err(Refusal::Shadowing);
        }
        let written = parameter
            .children()
            .find(|node| WRITTEN_TYPES.contains(&node.kind()))
            .ok_or(Refusal::SyntaxError)?;
        let expected = vlie_item_tree::kotlin_type_ref(&written);
        let value = vlie_item_tree::decl_syntax::default_value_node(&parameter, Language::Kotlin)
            .ok_or(Refusal::MissingDefault)?;
        if !resolves(declaration, &written) {
            return Err(Refusal::UnrepresentableType);
        }
        let unset = declaration.item.params[index..]
            .iter()
            .map(|parameter| parameter.name.as_str())
            .chain([name]);
        if unset
            .into_iter()
            .any(|unset| tokens(&value).any(|token| may_read(&token, unset)))
        {
            return Err(Refusal::DefaultDependency);
        }
        let func = function_loc(declaration).ok_or(Refusal::SyntaxError)?;
        let added = Added {
            index,
            name,
            written: &written,
            value: &value,
            modifiers,
        };
        default_check::check(declaration, func, &added)?;
        let name = name.into();
        let parameters = declaration.parameters[..index]
            .iter()
            .cloned()
            .chain([parameter]);
        Ok(Self {
            source: source.trim().to_owned(),
            index,
            name,
            java_value: java_constant(declaration, parameters, &value, &expected),
            expected,
        })
    }
}

/// The modifiers of a Kotlin parameter that decide what its argument may be.
fn modifiers(parameter: &SyntaxNode) -> Modifiers {
    parameter
        .children()
        .filter(|node| node.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|node| tokens(&node).collect::<Vec<_>>())
        .fold(Modifiers::EMPTY, |all, token| {
            all | match token.text() {
                "vararg" => Modifiers::VARARG,
                "noinline" => Modifiers::NOINLINE,
                "crossinline" => Modifiers::CROSSINLINE,
                _ => Modifiers::EMPTY,
            }
        })
}

/// Whether every class, type alias and type parameter that the Kotlin type
/// `written` names is in scope at `declaration`.
fn resolves(declaration: &Declaration<'_>, written: &SyntaxNode) -> bool {
    let db = declaration.db;
    let imports = vlie_name_resolution::file_import_map(db, declaration.file);
    written
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::KT_USER_TYPE)
        .all(|node| {
            let mut named = vlie_item_tree::kotlin_type_ref(&node).unannotated().clone();
            let TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } = &mut named
            else {
                return false;
            };
            if qualifier.is_empty()
                && declaration
                    .item
                    .type_params
                    .iter()
                    .any(|parameter| parameter.name == *name)
            {
                return true;
            }
            // Each argument is a type of its own in the walk.
            type_args.fill(TypeRef::Wildcard { bound: None });
            let owner = declaration.member.owner;
            !vlie_inference_bodies::resolve_type_ref_with_owner(db, &imports, &named, Some(owner))
                .has_error(db)
        })
}

/// The Java literal of an existing omitted Kotlin parameter.
pub fn existing_java_default(declaration: &Declaration<'_>, index: usize) -> Option<String> {
    let value = vlie_item_tree::decl_syntax::default_value_node(
        &declaration.parameters[index],
        declaration.file.language(declaration.db),
    )?;
    java_constant(
        declaration,
        declaration.parameters[..=index].iter().cloned(),
        &value,
        &declaration.item.params[index].type_ref,
    )
}

/// The address of the declared function, whose body its defaults belong to.
fn function_loc<'db>(declaration: &Declaration<'db>) -> Option<FunctionLoc<'db>> {
    let db = declaration.db;
    let owner = declaration.member.owner;
    let tree = vlie_item_tree::queries::item_tree(db, declaration.file);
    let (loc, index) =
        if crate::navigation::type_decl(db, declaration.view, owner).is_kotlin_file_facade(db) {
            (ItemLoc::top_level(declaration.member.index), 0)
        } else {
            (
                vlie_declaration_index::locate_class_path(tree, &owner.fqn(db).class_path)?,
                declaration.member.index,
            )
        };
    let file = declaration.file.file_id(db);
    Some(FunctionLoc::of_member(db, file, loc, index))
}

fn java_constant(
    declaration: &Declaration<'_>,
    parameters: impl IntoIterator<Item = SyntaxNode>,
    value: &SyntaxNode,
    expected: &TypeRef,
) -> Option<String> {
    if value.kind() == SyntaxKind::KT_LITERAL_EXPR && value.text().to_string().trim() == "null" {
        return Some("null".to_owned());
    }
    let db = declaration.db;
    let func = function_loc(declaration)?;
    let body = vlie_hir_queries::lower_kotlin_default(db, func, parameters)?;
    let value = vlie_name_resolution::constant::kotlin_default_value(db, func, &body, expected)?;
    match value {
        Constant::Boolean(value) => Some(value.to_string()),
        Constant::Byte(value) => Some(format!("(byte) {value}")),
        Constant::Short(value) => Some(format!("(short) {value}")),
        Constant::Char(value) => Some(quoted([value], '\'')),
        Constant::Int(value) => Some(value.to_string()),
        Constant::Long(value) => Some(format!("{value}L")),
        Constant::Float(value) => Some(floating(f64::from(value), value, "f")),
        Constant::Double(value) => Some(floating(value, value, "d")),
        Constant::String(value) => Some(quoted(value.text()?.to_units(), '"')),
        Constant::Unsigned(_) => None,
    }
}

/// Java escapes preserve the UTF-16 units of Kotlin strings and characters.
fn quoted(units: impl IntoIterator<Item = u16>, quote: char) -> String {
    let mut text = String::new();
    text.push(quote);
    // The caller supplies an ASCII single or double quote.
    let quote_unit = quote as u16;
    for unit in units {
        match unit {
            0x08 => text.push_str("\\b"),
            0x09 => text.push_str("\\t"),
            0x0a => text.push_str("\\n"),
            0x0c => text.push_str("\\f"),
            0x0d => text.push_str("\\r"),
            0x5c => text.push_str("\\\\"),
            unit if unit == quote_unit => {
                text.push('\\');
                text.push(quote);
            }
            // The matched range fits in one ASCII byte.
            0x20..=0x7e => text.push(char::from(unit as u8)),
            _ => {
                let _ = write!(text, "\\u{unit:04x}");
            }
        }
    }
    text.push(quote);
    text
}

fn floating(value: f64, finite: impl Display, suffix: &str) -> String {
    if value.is_nan() {
        format!("(0.0{suffix} / 0.0{suffix})")
    } else if value.is_infinite() {
        let sign = if value.is_sign_negative() { "-" } else { "" };
        format!("({sign}1.0{suffix} / 0.0{suffix})")
    } else {
        format!("{finite}{suffix}")
    }
}
