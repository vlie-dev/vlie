// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin annotation extraction.

use rowan::{NodeOrToken, WalkEvent};
use smol_str::SmolStr;
use vlie_core::JvmString;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::kotlin::KtValueArgList;
use vlie_parse_queries::lexer::kotlin_literal::{
    kotlin_template_is_raw, kotlin_template_part_value,
};
use vlie_syntax_kind::SyntaxKind;

use crate::collector::{Annotation, AnnotationArgument, Name, child_node, constants, types};

/// The use-site target of a `KT_ANNOTATION`: the identifier written before
/// its colon, such as `get` in `@get:JvmName("title")`.
pub(crate) fn use_site_target(annotation: &SyntaxNode) -> Option<Name> {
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

/// The annotations a `KT_ANNOTATION` writes, several for `@[A B]`, each with
/// the use-site target it has.
pub(crate) fn kt_annotation_entries(annotation: &SyntaxNode) -> Vec<Annotation> {
    let use_site = use_site_target(annotation);
    let mut entries: Vec<Annotation> = annotation
        .children()
        .filter(|n| n.kind() == SyntaxKind::KT_ANNOTATION_ENTRY)
        .filter_map(|n| kt_annotation_entry(&n))
        .collect();
    if entries.is_empty() {
        entries = flat_annotation_entries(annotation);
    }
    for entry in &mut entries {
        entry.use_site = use_site.clone();
    }
    entries
}

/// The annotations of a type's `KT_ANNOTATION`, which holds the names and the
/// argument lists directly. A name that no dot joins to the one before it
/// starts the next annotation.
fn flat_annotation_entries(annotation: &SyntaxNode) -> Vec<Annotation> {
    let mut entries = Vec::new();
    let mut path: Vec<Name> = Vec::new();
    let mut after_dot = false;
    for child in annotation.children_with_tokens() {
        match child {
            NodeOrToken::Token(t) => match t.kind() {
                SyntaxKind::IDENT => {
                    if !std::mem::take(&mut after_dot) {
                        entries.extend(annotation_of(std::mem::take(&mut path), None));
                    }
                    path.push(Name::new(vlie_parse_queries::identifier_name(t.text())));
                }
                SyntaxKind::COLON => path.clear(),
                SyntaxKind::DOT => after_dot = true,
                _ => {}
            },
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_VALUE_ARG_LIST => {
                entries.extend(annotation_of(std::mem::take(&mut path), Some(n)));
            }
            NodeOrToken::Node(_) => {}
        }
    }
    entries.extend(annotation_of(path, None));
    entries
}

/// The annotation a `KT_ANNOTATION_ENTRY` writes, or the one a call is when it
/// stands as an annotation's argument, `B(1)` in `@A(B(1))`.
pub fn kt_annotation_entry(node: &SyntaxNode) -> Option<Annotation> {
    let path = if node.kind() == SyntaxKind::KT_CALL_EXPR {
        dotted_name(&node.first_child()?)?
    } else {
        node.children()
            .filter(|c| c.kind() == SyntaxKind::KT_NAME_REF)
            .filter_map(|name_ref| types::ident_text(&name_ref))
            .map(Name::new)
            .collect()
    };
    annotation_of(path, child_node(node, SyntaxKind::KT_VALUE_ARG_LIST))
}

/// The annotation of the class `path` names, with the arguments of the
/// `KT_VALUE_ARG_LIST` `arguments`. `None` for an empty path.
fn annotation_of(mut path: Vec<Name>, arguments: Option<SyntaxNode>) -> Option<Annotation> {
    let name = path.pop()?;
    Some(Annotation {
        name,
        qualifier: (!path.is_empty()).then(|| path.into_boxed_slice()),
        arguments: arguments
            .and_then(KtValueArgList::cast)
            .map(|args| args.value_args().map(|a| kt_argument(a.syntax())).collect())
            .unwrap_or_default(),
        use_site: None,
    })
}

fn kt_argument(arg: &SyntaxNode) -> AnnotationArgument {
    let name = kt_value_arg_name(arg);
    // `*` passes on the elements of the array after it.
    let value = std::iter::successors(Some(arg.clone()), |node| match node.kind() {
        SyntaxKind::KT_VALUE_ARG => node.children().last(),
        SyntaxKind::KT_SPREAD_EXPR => node.first_child(),
        _ => None,
    })
    .last()
    .unwrap_or_else(|| arg.clone());
    let boolean = (value.kind() == SyntaxKind::KT_LITERAL_EXPR)
        .then(|| value.text().to_string().trim().parse::<bool>().ok())
        .flatten();
    let mut annotation = (value.kind() == SyntaxKind::KT_CALL_EXPR)
        .then(|| kt_annotation_entry(&value).map(Box::new))
        .flatten();
    let elements = if value.kind() == SyntaxKind::KT_COLLECTION_LITERAL_EXPR {
        Some(value.children().map(|n| kt_argument(&n)).collect())
    } else if annotation.as_ref().is_some_and(|a| {
        matches!(
            a.name.as_str(),
            "arrayOf"
                | "emptyArray"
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
    }) {
        annotation.take().map(|a| a.arguments)
    } else {
        None
    };
    AnnotationArgument {
        name,
        boolean,
        elements,
        annotation,
        number: constants::number(&value),
        class_literal: kt_class_literal_target(&value),
        enum_constant: dotted_name(&value).and_then(|mut path| path.pop()),
        string_value: kt_string_value(&value),
    }
}

/// The text of the string literal `value`. `None` for a template, whose text
/// depends on what it inserts, and for a lone surrogate, which no text holds.
fn kt_string_value(value: &SyntaxNode) -> Option<SmolStr> {
    if value.kind() != SyntaxKind::KT_STRING_TEMPLATE_EXPR {
        return None;
    }
    let mut raw = false;
    let mut units = Vec::new();
    for token in value
        .descendants_with_tokens()
        .filter_map(|c| c.into_token())
    {
        match token.kind() {
            kind if kind.is_trivia() => {}
            SyntaxKind::INTERPOLATION_PREFIX | SyntaxKind::STRING_TEMPLATE_END => {}
            SyntaxKind::STRING_TEMPLATE_START => raw = kotlin_template_is_raw(token.text()),
            SyntaxKind::STRING_TEMPLATE_PART => {
                units.extend(kotlin_template_part_value(token.text(), raw).to_units());
            }
            _ => return None,
        }
    }
    JvmString::from_units(&units).as_str().map(SmolStr::new)
}

/// The label of the named argument `arg`, the `KT_NAME_REF` before its `=`.
fn kt_value_arg_name(arg: &SyntaxNode) -> Option<Name> {
    let mut children = arg.children_with_tokens().filter(|c| !c.kind().is_trivia());
    let label = children.next()?.into_node()?;
    (label.kind() == SyntaxKind::KT_NAME_REF && children.next()?.kind() == SyntaxKind::EQ)
        .then(|| types::ident_text(&label).map(Name::new))
        .flatten()
}

/// The written name of the class whose literal the expression `value` is, with
/// the qualifier's segments first: `a.b.Foo` for `a.b.Foo::class` and `Array`
/// for `Array<String>::class`. `None` for any other expression.
fn kt_class_literal_target(value: &SyntaxNode) -> Option<Box<[Name]>> {
    let is_class_literal = value.kind() == SyntaxKind::KT_CALLABLE_REF
        && value
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_CLASS_KW);
    if !is_class_literal {
        return None;
    }
    dotted_name(&value.first_child()?).map(Vec::into_boxed_slice)
}

/// The segments of the name or dotted name that the expression `value` is,
/// without the type arguments written in it. `None` for any other expression,
/// so that a reader never takes part of one for a name.
fn dotted_name(value: &SyntaxNode) -> Option<Vec<Name>> {
    let mut path = Vec::new();
    let mut walk = value.preorder_with_tokens();
    while let Some(event) = walk.next() {
        match event {
            WalkEvent::Enter(NodeOrToken::Node(n)) if n.kind() == SyntaxKind::KT_TYPE_ARG_LIST => {
                walk.skip_subtree();
            }
            WalkEvent::Enter(NodeOrToken::Token(t)) => match t.kind() {
                SyntaxKind::IDENT => {
                    path.push(Name::new(vlie_parse_queries::identifier_name(t.text())));
                }
                SyntaxKind::DOT => {}
                kind if kind.is_trivia() => {}
                _ => return None,
            },
            _ => {}
        }
    }
    (!path.is_empty()).then_some(path)
}

pub(crate) fn kt_annotations(node: &SyntaxNode) -> Box<[Annotation]> {
    crate::decl_syntax::kotlin_declaration_modifier_lists(node)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
        .flat_map(|ann| kt_annotation_entries(&ann))
        .collect::<Vec<_>>()
        .into_boxed_slice()
}
