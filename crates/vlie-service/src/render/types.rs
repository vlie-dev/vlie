// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared type spelling and substitution for declarations and inserts.

use rustc_hash::FxHashMap;
use vlie_def::{PrimitiveType, TypeRef, WildcardBound};
use vlie_parser::lexer::{is_kotlin_identifier_part, is_kotlin_identifier_start};
use vlie_types::Nullability;

use super::receiver_text;

/// A type that stands for a type parameter, as written.
pub(crate) struct TypeArgument {
    pub(crate) text: String,
    /// A function or intersection type, which takes parentheses before a `?`.
    pub(crate) compound: bool,
}

impl TypeArgument {
    pub(crate) fn written(ty: &TypeRef, kotlin: bool) -> TypeArgument {
        TypeArgument {
            text: type_ref_text(ty, kotlin),
            compound: matches!(
                ty.unannotated(),
                TypeRef::Function {
                    nullable: vlie_types::Nullability::NotNull,
                    ..
                }
            ),
        }
    }
}

/// The type arguments that stand for type parameters, by the parameter's
/// name.
pub(crate) type TypeArguments = FxHashMap<String, TypeArgument>;

/// A declared type written with short names and without platform markers.
pub(crate) fn source_type_text(ty: &TypeRef, kotlin: bool) -> String {
    formatted_type(ty, kotlin, &TypeArguments::default(), None, false)
}

/// A declared type with short names and platform nullability.
pub(crate) fn type_ref_text(ty: &TypeRef, kotlin: bool) -> String {
    instantiated_text(ty, kotlin, &TypeArguments::default())
}

/// [`type_ref_text`], with each type parameter `arguments` names written as
/// its argument.
pub(crate) fn instantiated_text(ty: &TypeRef, kotlin: bool, arguments: &TypeArguments) -> String {
    formatted_type(ty, kotlin, arguments, None, true)
}

/// The type of a JVM signature in a generated library document, with enough
/// qualification to resolve names without source imports.
pub(crate) fn document_type(ty: &vlie_stubs::TypeRef, kotlin: bool) -> String {
    formatted_type(
        &vlie_def::stub_type_ref_to_def_type_ref(ty),
        kotlin,
        &TypeArguments::default(),
        Some(""),
        false,
    )
}

pub(super) fn formatted_type(
    ty: &TypeRef,
    kotlin: bool,
    arguments: &TypeArguments,
    document_package: Option<&str>,
    platform: bool,
) -> String {
    let text = |ty: &TypeRef| formatted_type(ty, kotlin, arguments, document_package, platform);
    let suffix = |nullable| {
        if nullable == Nullability::Unknown && !platform {
            ""
        } else {
            nullability_suffix(nullable)
        }
    };
    let argument = |name: &str, nullable: vlie_types::Nullability| {
        arguments.get(name).map(|argument| {
            let out = &argument.text;
            if !kotlin || nullable == Nullability::NotNull || out.ends_with('?') {
                return out.clone();
            }
            let marker = suffix(nullable);
            if marker.is_empty() || out.ends_with(marker) {
                return out.clone();
            }
            let base = out.trim_end_matches('!');
            if argument.compound && !out.ends_with('!') {
                format!("({base}){marker}")
            } else {
                format!("{base}{marker}")
            }
        })
    };
    match ty {
        TypeRef::Named {
            name,
            type_args,
            nullable,
            qualifier,
            qualifier_args,
        } => {
            // A qualified name is a class, whatever its last segment.
            if type_args.is_empty()
                && qualifier.is_empty()
                && let Some(argument) = argument(name.as_str(), *nullable)
            {
                return argument;
            }
            let mut out = if kotlin && qualifier.iter().map(|p| p.as_str()).eq(["java", "lang"]) {
                match name.as_str() {
                    "Object" => "Any",
                    "Integer" => "Int",
                    "Character" => "Char",
                    other => other,
                }
                .to_owned()
            } else {
                name.to_string()
            };
            if let Some(package) = document_package
                && !qualifier.is_empty()
            {
                let qualified_name = qualifier
                    .iter()
                    .map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join(".");
                let imported = qualified_name == package
                    || qualified_name == "java.lang"
                    || kotlin
                        && vlie_common::TargetPlatform::Jvm
                            .kotlin_imports()
                            .contains(&qualified_name.as_str());
                if !imported {
                    let mut prefix = String::new();
                    for (i, segment) in qualifier.iter().enumerate() {
                        prefix.push_str(segment.as_str());
                        if let Some(args) = qualifier_args.get(i).filter(|args| !args.is_empty()) {
                            prefix.push('<');
                            prefix.push_str(&args.iter().map(&text).collect::<Vec<_>>().join(", "));
                            prefix.push('>');
                        }
                        prefix.push('.');
                    }
                    out.insert_str(0, &prefix);
                }
            }
            if !type_args.is_empty() {
                let args: Vec<String> = type_args.iter().map(&text).collect();
                out.push('<');
                out.push_str(&args.join(", "));
                out.push('>');
            }
            if kotlin {
                out.push_str(suffix(*nullable));
            }
            out
        }
        TypeRef::TypeVariable { name, nullable } => {
            if let Some(argument) = argument(name.as_str(), *nullable) {
                return argument;
            }
            let mut out = name.to_string();
            if kotlin {
                out.push_str(suffix(*nullable));
            }
            out
        }
        TypeRef::Array { element, nullable } => {
            if kotlin {
                let suffix = suffix(*nullable);
                if let TypeRef::Primitive(p) = element.unannotated() {
                    format!("{}Array{suffix}", primitive_text(*p, true))
                } else {
                    format!("Array<{}>{suffix}", text(element))
                }
            } else {
                format!("{}[]", text(element))
            }
        }
        TypeRef::Primitive(p) => primitive_text(*p, kotlin).to_owned(),
        TypeRef::Function {
            receiver,
            params,
            ret,
            nullable,
            suspend,
            ..
        } => {
            let params: Vec<String> = params.iter().map(&text).collect();
            let receiver = receiver
                .as_ref()
                .map(|r| receiver_text(r, &text(r)))
                .unwrap_or_default();
            let modifier = if *suspend { "suspend " } else { "" };
            let out = format!(
                "{modifier}{receiver}({}) -> {}",
                params.join(", "),
                text(ret)
            );
            // `(A) -> B?` returns a nullable type; the function takes parentheses.
            if kotlin && *nullable != Nullability::NotNull {
                format!("({out}){}", suffix(*nullable))
            } else {
                out
            }
        }
        TypeRef::Wildcard { bound } => match (bound, kotlin) {
            (None, true) => "*".to_owned(),
            (None, false) => "?".to_owned(),
            (Some((WildcardBound::Extends, t)), true) => {
                format!("out {}", text(t))
            }
            (Some((WildcardBound::Extends, t)), false) => {
                format!("? extends {}", text(t))
            }
            (Some((_, t)), true) => format!("in {}", text(t)),
            (Some((_, t)), false) => format!("? super {}", text(t)),
        },
        TypeRef::Annotated { inner, .. } => text(inner),
        TypeRef::DefinitelyNonNull(inner) => format!("{} & Any", text(inner)),
        TypeRef::Intersection(parts) => parts.iter().map(&text).collect::<Vec<_>>().join(" & "),
        TypeRef::Error => "?".to_owned(),
    }
}

fn primitive_text(p: PrimitiveType, kotlin: bool) -> &'static str {
    match (p, kotlin) {
        (PrimitiveType::Boolean, false) => "boolean",
        (PrimitiveType::Byte, false) => "byte",
        (PrimitiveType::Short, false) => "short",
        (PrimitiveType::Int, false) => "int",
        (PrimitiveType::Long, false) => "long",
        (PrimitiveType::Float, false) => "float",
        (PrimitiveType::Double, false) => "double",
        (PrimitiveType::Char, false) => "char",
        (PrimitiveType::Void, false) => "void",
        (PrimitiveType::Boolean, true) => "Boolean",
        (PrimitiveType::Byte, true) => "Byte",
        (PrimitiveType::Short, true) => "Short",
        (PrimitiveType::Int, true) => "Int",
        (PrimitiveType::Long, true) => "Long",
        (PrimitiveType::Float, true) => "Float",
        (PrimitiveType::Double, true) => "Double",
        (PrimitiveType::Char, true) => "Char",
        (PrimitiveType::Void, true) => "Unit",
    }
}

/// `name` as Kotlin writes it: in backticks where it is a hard keyword or
/// holds a character an identifier cannot.
pub(crate) fn kotlin_identifier(name: &str) -> String {
    const HARD: &[&str] = &[
        "as",
        "break",
        "class",
        "continue",
        "do",
        "else",
        "false",
        "for",
        "fun",
        "if",
        "in",
        "interface",
        "is",
        "null",
        "object",
        "package",
        "return",
        "super",
        "this",
        "throw",
        "true",
        "try",
        "typealias",
        "typeof",
        "val",
        "var",
        "when",
        "while",
    ];
    let plain = name.starts_with(is_kotlin_identifier_start)
        && name.chars().all(is_kotlin_identifier_part);
    if HARD.contains(&name) || !plain {
        format!("`{name}`")
    } else {
        name.to_owned()
    }
}

fn nullability_suffix(nullable: Nullability) -> &'static str {
    match nullable {
        Nullability::Nullable => "?",
        Nullability::Unknown => "!",
        Nullability::NotNull => "",
    }
}

#[cfg(test)]
mod tests {
    use super::kotlin_identifier;

    #[test]
    fn a_name_kotlin_cannot_write_plainly_is_in_backticks() {
        for plain in ["name", "_1", "naïve", "a٤", "value"] {
            assert_eq!(kotlin_identifier(plain), plain);
        }
        for quoted in ["1st", "٤a", "is", "two words", "a$b", "a\u{301}", ""] {
            assert_eq!(kotlin_identifier(quoted), format!("`{quoted}`"));
        }
    }
}
