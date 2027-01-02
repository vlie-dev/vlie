// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin annotation extraction.

use rowan::NodeOrToken;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::kotlin::{KtAnnotation, KtValueArgList};
use vlie_syntax_kind::SyntaxKind;

use crate::collector::{Annotation, AnnotationArgument, Name, types};

pub(super) fn is_file_target(annotation: &SyntaxNode) -> bool {
    let mut found_file = false;
    for child in annotation.children_with_tokens() {
        match child {
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::IDENT if t.text() == "file" => found_file = true,
                SyntaxKind::COLON if found_file => return true,
                SyntaxKind::AT => {}
                _ => {}
            },
            NodeOrToken::Node(_) => {}
        }
    }
    false
}

/// The use-site target of a `KT_ANNOTATION`: the identifier written before
/// its colon, such as `get` in `@get:JvmName("title")`.
pub fn use_site_target(annotation: &SyntaxNode) -> Option<Name> {
    let mut target = None;
    for child in annotation.children_with_tokens() {
        match child {
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::AT => {}
                SyntaxKind::IDENT if target.is_none() => {
                    target = Some(Name::new(vlie_parse_queries::identifier_name(t.text())));
                }
                SyntaxKind::COLON => return target,
                kind if kind.is_trivia() => {}
                _ => return None,
            },
            NodeOrToken::Node(_) => return None,
        }
    }
    None
}

pub(crate) fn kt_annotation_entries(annotation: &SyntaxNode) -> Vec<Annotation> {
    let use_site = use_site_target(annotation);
    let mut entries = kt_annotation_entries_untargeted(annotation);
    for entry in &mut entries {
        entry.use_site = use_site.clone();
    }
    entries
}

fn kt_annotation_entries_untargeted(annotation: &SyntaxNode) -> Vec<Annotation> {
    // Preferred shape: explicit KT_ANNOTATION_ENTRY children (one per annotation).
    if let Some(typed) = KtAnnotation::cast(annotation.clone()) {
        let entries: Vec<Annotation> = typed
            .annotation_entries()
            .filter_map(|n| kt_annotation_entry(n.syntax()))
            .collect();
        if !entries.is_empty() {
            return entries;
        }
    }

    // Flat shape: the KT_ANNOTATION node itself carries one annotation's KT_NAME_REF
    // name segments (qualified joined by DOT) and argument list.
    if let Some(entry) = kt_annotation_entry(annotation) {
        return vec![entry];
    }

    let mut tokens: Vec<Name> = Vec::new();
    let mut paren_depth = 0u32;
    let mut after_at = false;
    let mut saw_colon = false;

    for child in annotation.children_with_tokens() {
        if let NodeOrToken::Token(t) = child {
            match t.kind() {
                SyntaxKind::AT => {
                    after_at = true;
                }
                SyntaxKind::COLON => {
                    saw_colon = true;
                }
                SyntaxKind::L_PAREN => {
                    paren_depth += 1;
                }
                SyntaxKind::R_PAREN => {
                    paren_depth = paren_depth.saturating_sub(1);
                }
                SyntaxKind::IDENT => {
                    let text = t.text();
                    if after_at && !saw_colon && text == "file" {
                        continue;
                    }
                    if paren_depth == 0 && saw_colon {
                        tokens.push(Name::new(text));
                    }
                }
                SyntaxKind::DOT => {}
                _ => {}
            }
        }
    }

    let Some(name) = tokens.pop() else {
        return Vec::new();
    };
    let qualifier = if tokens.is_empty() {
        None
    } else {
        Some(tokens.into_boxed_slice())
    };

    vec![Annotation {
        name,
        qualifier,
        arguments: Box::new([]),
        use_site: None,
    }]
}

/// The annotation a `KT_ANNOTATION_ENTRY` or an equivalent node writes.
pub fn kt_annotation_entry(node: &SyntaxNode) -> Option<Annotation> {
    let (qualifier, name) = if let Some(type_ref) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
    {
        kt_user_type_name(&type_ref)?
    } else if node.kind() == SyntaxKind::KT_CALL_EXPR {
        let callee = node.first_child()?;
        if !matches!(
            callee.kind(),
            SyntaxKind::KT_NAME_EXPR | SyntaxKind::KT_DOT_EXPR
        ) {
            return None;
        }
        let mut path: Vec<_> = callee
            .descendants_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|t| t.kind() == SyntaxKind::IDENT)
            .map(|t| Name::new(vlie_parse_queries::identifier_name(t.text())))
            .collect();
        let name = path.pop()?;
        (path, name)
    } else if node.children().any(|c| c.kind() == SyntaxKind::KT_NAME_REF) {
        // Qualified annotation name: collect every KT_NAME_REF segment; the last is the
        // simple name, the rest form the qualifier.
        let mut segments: Vec<Name> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            .filter_map(|name_ref| {
                name_ref
                    .children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| Name::new(vlie_parse_queries::identifier_name(t.text())))
            })
            .collect();
        let name = segments.pop()?;
        (segments, name)
    } else {
        // Type annotations have flat identifier tokens, while declarations
        // normally wrap each segment in a name-reference node.
        let mut segments = Vec::new();
        for token in node.children_with_tokens().filter_map(|c| c.into_token()) {
            match token.kind() {
                SyntaxKind::IDENT => {
                    segments.push(Name::new(vlie_parse_queries::identifier_name(token.text())));
                }
                SyntaxKind::COLON => segments.clear(),
                SyntaxKind::L_BRACKET => return None,
                _ => {}
            }
        }
        let name = segments.pop()?;
        (segments, name)
    };
    let arguments = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
        .and_then(KtValueArgList::cast)
        .map(|args| {
            args.value_args()
                .map(|arg| kt_argument(arg.syntax()))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .unwrap_or_default();
    let qualifier_box = if qualifier.is_empty() {
        None
    } else {
        Some(qualifier.into_boxed_slice())
    };
    Some(Annotation {
        name,
        qualifier: qualifier_box,
        arguments,
        use_site: None,
    })
}

/// The facts of a `KT_VALUE_ARG`, or of an element of an array literal. An
/// argument that spreads an array gives a `vararg` parameter its elements, so
/// its value is that array.
fn kt_argument(arg: &SyntaxNode) -> AnnotationArgument {
    let name = kt_value_arg_name(arg);
    let value = if arg.kind() == SyntaxKind::KT_VALUE_ARG {
        arg.children()
            .skip(usize::from(name.is_some()))
            .last()
            .and_then(|value| match value.kind() {
                SyntaxKind::KT_SPREAD_EXPR => value.first_child(),
                _ => Some(value),
            })
    } else {
        Some(arg.clone())
    };
    let Some(value) = value.and_then(unparenthesized) else {
        return AnnotationArgument {
            name,
            class_literal: None,
            enum_constant: None,
            boolean: None,
            number: None,
            string_value: None,
            elements: None,
            annotation: None,
        };
    };
    let boolean = (value.kind() == SyntaxKind::KT_LITERAL_EXPR)
        .then(|| value.text().to_string().trim().parse::<bool>().ok())
        .flatten();
    let mut annotation = (value.kind() == SyntaxKind::KT_CALL_EXPR)
        .then(|| kt_annotation_entry(&value).map(Box::new))
        .flatten();
    let elements = if value.kind() == SyntaxKind::KT_COLLECTION_LITERAL_EXPR {
        Some(value.children().map(|n| kt_argument(&n)).collect())
    } else if annotation
        .as_ref()
        .is_some_and(|a| is_kotlin_array_factory_name(a.name.as_str()))
    {
        annotation.take().map(|a| a.arguments)
    } else {
        None
    };
    AnnotationArgument {
        name,
        boolean,
        elements,
        annotation,
        number: crate::collector::constants::number(&value),
        class_literal: kt_class_literal_target(&value),
        enum_constant: kt_enum_constant_target(&value),
        string_value: kt_string_value(&value),
    }
}

/// The simple names of the Kotlin standard library's annotation array factories.
/// A consumer attributing a call must additionally resolve its declaration.
pub fn is_kotlin_array_factory_name(name: &str) -> bool {
    matches!(
        name,
        "arrayOf"
            | "booleanArrayOf"
            | "byteArrayOf"
            | "charArrayOf"
            | "shortArrayOf"
            | "intArrayOf"
            | "longArrayOf"
            | "floatArrayOf"
            | "doubleArrayOf"
            | "ubyteArrayOf"
            | "ushortArrayOf"
            | "uintArrayOf"
            | "ulongArrayOf"
    )
}

/// `value` without the parentheses around it, `None` when they hold nothing.
fn unparenthesized(mut value: SyntaxNode) -> Option<SyntaxNode> {
    while value.kind() == SyntaxKind::KT_PAREN_EXPR {
        value = value.first_child()?;
    }
    Some(value)
}

fn kt_string_value(value: &SyntaxNode) -> Option<smol_str::SmolStr> {
    if value.kind() != SyntaxKind::KT_STRING_TEMPLATE_EXPR {
        return None;
    }
    let mut raw = false;
    let mut text = String::new();
    for token in value
        .descendants_with_tokens()
        .filter_map(|c| c.into_token())
    {
        match token.kind() {
            kind if kind.is_trivia() => {}
            SyntaxKind::STRING_TEMPLATE_START => raw = token.text() == "\"\"\"",
            SyntaxKind::STRING_TEMPLATE_PART => text.push_str(token.text()),
            SyntaxKind::STRING_TEMPLATE_END => {}
            _ => return None,
        }
    }
    if raw {
        Some(text.into())
    } else {
        crate::collector::constants::unescape(&text, false)
    }
}

pub(super) fn kt_value_arg_name(arg: &SyntaxNode) -> Option<Name> {
    // The argument label is wrapped in KT_NAME_REF, followed by `=`. Find that
    // wrapper as the first child node and read the IDENT it contains.
    let mut children = arg.children_with_tokens().filter(|c| !c.kind().is_trivia());
    let first = children.next()?;
    let NodeOrToken::Node(label) = first else {
        return None;
    };
    if label.kind() != SyntaxKind::KT_NAME_REF {
        return None;
    }
    // Confirm the `=` follows the label (named-argument syntax, not a bare expr).
    let has_eq =
        matches!(children.next(), Some(NodeOrToken::Token(t)) if t.kind() == SyntaxKind::EQ);
    if !has_eq {
        return None;
    }
    let ident = label
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)?;
    Some(Name::new(vlie_parse_queries::identifier_name(ident.text())))
}

/// If `value` is a class-literal expression (`Foo::class`, `a.b.Foo::class`),
/// the referenced type's written name segments (qualifier segments first,
/// simple name last). The expression is a `KT_CALLABLE_REF` carrying a `class`
/// keyword (`KT_CLASS_KW`); the receiver's `KT_NAME_REF` segments, in source
/// order, are the class path. `None` for any other value.
fn kt_class_literal_target(value: &SyntaxNode) -> Option<Box<[Name]>> {
    if value.kind() != SyntaxKind::KT_CALLABLE_REF {
        return None;
    }
    let has_class_kw = value
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == SyntaxKind::KT_CLASS_KW);
    if !has_class_kw {
        return None;
    }
    let segments: Vec<Name> = value
        .descendants()
        .filter(|d| d.kind() == SyntaxKind::KT_NAME_REF)
        .filter_map(|name_ref| {
            name_ref
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| Name::new(vlie_parse_queries::identifier_name(t.text())))
        })
        .collect();
    if segments.is_empty() {
        return None;
    }
    Some(segments.into_boxed_slice())
}

/// If `value` is a bare or dotted reference expression that is not a class
/// literal (e.g. `RequiresOptIn.Level.ERROR`, `Level.ERROR`, `ERROR`), its
/// full identifier path. `None` for any other shape: only a
/// token stream made solely of identifiers and dots can be a bare reference
/// expression, so the field is never a wrong guess.
fn kt_enum_constant_target(value: &SyntaxNode) -> Option<Box<[Name]>> {
    let mut path = Vec::new();
    for token in (value.descendants_with_tokens()).filter_map(|c| c.into_token()) {
        match token.kind() {
            SyntaxKind::IDENT => {
                path.push(Name::new(vlie_parse_queries::identifier_name(token.text())));
            }
            SyntaxKind::DOT => {}
            kind if kind.is_trivia() => {}
            _ => return None,
        }
    }
    (!path.is_empty()).then(|| path.into_boxed_slice())
}

pub(super) fn kt_user_type_name(node: &SyntaxNode) -> Option<(Vec<Name>, Name)> {
    let mut segments: Vec<Name> = Vec::new();
    collect_kt_user_type_segments(node, &mut segments);
    let name = segments.pop()?;
    Some((segments, name))
}

pub(super) fn collect_kt_user_type_segments(node: &SyntaxNode, out: &mut Vec<Name>) {
    for child in node.children() {
        match child.kind() {
            SyntaxKind::KT_USER_TYPE => collect_kt_user_type_segments(&child, out),
            SyntaxKind::KT_NAME_REF => {
                if let Some(t) = types::ident_text(&child) {
                    out.push(Name::new(t));
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn kt_annotations(node: &SyntaxNode) -> Box<[Annotation]> {
    crate::decl_syntax::kotlin_declaration_modifier_lists(node)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
        .flat_map(|ann| kt_annotation_entries(&ann))
        .collect::<Vec<_>>()
        .into_boxed_slice()
}
