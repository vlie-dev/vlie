// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Defaulted parameters and Java-compatible constant expressions.

use std::fmt::{Display, Write};

use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_def::{ItemLoc, TypeRef};
use vlie_hir::FunctionLoc;
use vlie_parser::{ParseMode, SyntaxNode};
use vlie_types::constant::Constant;

use super::{Declaration, Refusal};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct AddedParameter {
    pub(super) source: String,
    pub(super) index: usize,
    pub(super) name: SmolStr,
    pub(super) expected: TypeRef,
    pub(super) java_value: Option<String>,
}

impl AddedParameter {
    pub(super) fn parse(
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
        let parse = vlie_parser::parse_text("added.kt", &text, Language::Kotlin, ParseMode::Full);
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
        if !parse.errors.is_empty()
            || parameters.next().is_some()
            || parameter.text().to_string().trim() != source.trim()
            || parameter
                .children()
                .filter(|node| node.kind() == SyntaxKind::KT_MODIFIER_LIST)
                .flat_map(|node| node.descendants_with_tokens())
                .filter_map(rowan::NodeOrToken::into_token)
                .any(|token| token.text() == "vararg")
        {
            return Err(Refusal::SyntaxError);
        }
        let name = crate::navigation::header_name(&parameter).ok_or(Refusal::SyntaxError)?;
        if declaration
            .item
            .params
            .iter()
            .any(|p| p.name.as_str() == vlie_parser::identifier_name(name.text()))
        {
            return Err(Refusal::DuplicateParameter);
        }
        if declaration.may_shadow(index, vlie_parser::identifier_name(name.text())) {
            return Err(Refusal::Shadowing);
        }
        let expected = parameter
            .children()
            .find(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_NULLABLE_TYPE
                        | SyntaxKind::KT_FUNCTION_TYPE
                        | SyntaxKind::KT_PAREN_TYPE
                        | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
                )
            })
            .map(|node| vlie_def::kotlin_type_ref(&node))
            .ok_or(Refusal::SyntaxError)?;
        let value = vlie_def::decl_syntax::default_value_node(&parameter, Language::Kotlin)
            .ok_or(Refusal::MissingDefault)?;
        let parameters = declaration.parameters[..index]
            .iter()
            .cloned()
            .chain([parameter]);
        Ok(Self {
            source: source.trim().to_owned(),
            index,
            name: vlie_parser::identifier_name(name.text()).into(),
            java_value: java_constant(declaration, parameters, &value, &expected),
            expected,
        })
    }
}

/// The Java literal of an existing omitted Kotlin parameter.
pub(super) fn existing_java_default(declaration: &Declaration<'_>, index: usize) -> Option<String> {
    let value = vlie_def::decl_syntax::default_value_node(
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
    let owner = declaration.member.owner;
    let tree = vlie_def::queries::item_tree(db, declaration.file);
    let (loc, index) =
        if crate::navigation::type_decl(db, declaration.view, owner).is_kotlin_file_facade(db) {
            (ItemLoc::top_level(declaration.member.index), 0)
        } else {
            (
                vlie_def::locate_class_path(tree, &owner.fqn(db).class_path)?,
                declaration.member.index,
            )
        };
    let func = FunctionLoc::of_member(db, declaration.file.file_id(db), loc, index);
    let body = vlie_hir::lower_kotlin_default(db, func, parameters)?;
    let value = vlie_resolve::constant::kotlin_default_value(db, func, &body, expected)?;
    match value {
        Constant::Boolean(value) => Some(value.to_string()),
        Constant::Byte(value) => Some(format!("(byte) {value}")),
        Constant::Short(value) => Some(format!("(short) {value}")),
        Constant::Char(value) => Some(quoted([value], '\'')),
        Constant::Int(value) => Some(value.to_string()),
        Constant::Long(value) => Some(format!("{value}L")),
        Constant::Float(value) => Some(floating(f64::from(value), value, "f")),
        Constant::Double(value) => Some(floating(value, value, "d")),
        Constant::String(value) => Some(quoted(value.to_units(), '"')),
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
