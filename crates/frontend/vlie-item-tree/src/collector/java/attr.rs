// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java modifier and annotation extraction.

use rowan::{NodeOrToken, TextRange, TextSize};
use vlie_core::Language;
use vlie_parse_queries::AstNode;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::ast::java::{ArgList, NameRef};
use vlie_syntax_kind::SyntaxKind;

use crate::collector::{Annotation, AnnotationArgument, Modifiers, Name, Visibility, child_node};
use crate::decl_syntax::annotation_nodes;

/// The visibility and modifiers of the declaration `node`, with
/// [`Modifiers::DEPRECATED_BY_DOC`] where a doc comment before its first
/// token carries `@deprecated`.
pub(super) fn java_modifiers(node: &SyntaxNode) -> (Visibility, Modifiers) {
    let doc = if vlie_parse_queries::doc_comment::deprecated_by_doc_comment(node) {
        Modifiers::DEPRECATED_BY_DOC
    } else {
        Modifiers::EMPTY
    };
    let Some(ml) = child_node(node, SyntaxKind::MODIFIER_LIST) else {
        return (Visibility::PackagePrivate, doc);
    };

    let mut vis = Visibility::PackagePrivate;
    let mut mods = doc;

    // `non-sealed` arrives as three tokens, `non`, `-` and `sealed`, so a
    // `sealed` right after `non -` is the other modifier. With a space in it
    // the word is a syntax error, which javac reads no modifier from.
    let mut after_non_minus = None;
    let mut after_non = None;
    for child in ml.children_with_tokens() {
        if let NodeOrToken::Token(t) = child {
            if t.kind().is_trivia() {
                continue;
            }
            let non_sealed =
                after_non_minus.filter(|_| t.kind() == SyntaxKind::IDENT && t.text() == "sealed");
            after_non_minus = after_non.filter(|_| t.kind() == SyntaxKind::MINUS);
            after_non = (t.kind() == SyntaxKind::IDENT && t.text() == "non")
                .then(|| t.text_range().start());
            if let Some(start) = non_sealed {
                let written = TextRange::new(start, t.text_range().end());
                if written.len() == TextSize::of("non-sealed") {
                    mods |= Modifiers::NON_SEALED;
                }
                continue;
            }
            match t.kind() {
                SyntaxKind::PUBLIC_KW => vis = Visibility::Public,
                SyntaxKind::PROTECTED_KW => vis = Visibility::Protected,
                SyntaxKind::PRIVATE_KW => vis = Visibility::Private,
                SyntaxKind::ABSTRACT_KW => mods |= Modifiers::ABSTRACT,
                SyntaxKind::FINAL_KW => mods |= Modifiers::FINAL,
                SyntaxKind::STATIC_KW => mods |= Modifiers::STATIC,
                SyntaxKind::NATIVE_KW => mods |= Modifiers::NATIVE,
                SyntaxKind::SYNCHRONIZED_KW => mods |= Modifiers::SYNCHRONIZED,
                SyntaxKind::TRANSIENT_KW => mods |= Modifiers::TRANSIENT,
                SyntaxKind::VOLATILE_KW => mods |= Modifiers::VOLATILE,
                SyntaxKind::STRICTFP_KW => mods |= Modifiers::STRICTFP,
                SyntaxKind::DEFAULT_KW => mods |= Modifiers::DEFAULT,
                // `sealed` / `non-sealed` are contextual keywords lexed as
                // identifiers in a Java modifier list.
                SyntaxKind::IDENT if t.text() == "sealed" => mods |= Modifiers::SEALED,
                SyntaxKind::IDENT if t.text() == "non-sealed" => mods |= Modifiers::NON_SEALED,
                _ => {}
            }
        }
    }
    (vis, mods)
}

/// The annotations of the declaration `node`, read from the nodes
/// [`annotation_nodes`] finds.
pub(super) fn java_annotations(node: &SyntaxNode) -> Box<[Annotation]> {
    annotation_nodes(node, Language::Java)
        .iter()
        .filter_map(java_annotation)
        .collect()
}

pub(crate) fn java_annotation(node: &SyntaxNode) -> Option<Annotation> {
    // Annotation name segments are wrapped in NAME_REF nodes (`@a.b.Foo`); fall back
    // to bare IDENT tokens for any un-wrapped segment.
    let mut segments: Vec<Name> = Vec::new();
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                if let Some(t) = NameRef::cast(n).and_then(|nr| nr.ident_token()) {
                    segments.push(Name::new(vlie_parse_queries::identifier_token_name(&t)));
                }
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                segments.push(Name::new(vlie_parse_queries::identifier_token_name(&t)));
            }
            _ => {}
        }
    }
    if segments.is_empty() {
        return None;
    }
    let name = segments.pop()?;
    let qualifier = if segments.is_empty() {
        None
    } else {
        Some(segments.into_boxed_slice())
    };
    let arguments = node
        .children()
        .find_map(ArgList::cast)
        .map(|args| {
            args.syntax()
                .children()
                .map(|arg| argument(None, &arg))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        })
        .unwrap_or_else(|| element_value_pairs(node));
    Some(Annotation {
        name,
        qualifier,
        arguments,
        use_site: None,
    })
}

/// The `name = value` pairs of an annotation, `@Deprecated(forRemoval =
/// true)`, which the parser writes as `ANNOTATION_ELEM` children rather than
/// an argument list.
fn element_value_pairs(node: &SyntaxNode) -> Box<[AnnotationArgument]> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION_ELEM)
        .map(|pair| {
            let name = pair
                .children()
                .find_map(NameRef::cast)
                .and_then(|nr| nr.ident_token())
                .map(|t| Name::new(vlie_parse_queries::identifier_token_name(&t)));
            // The parser writes an array initializer's elements as the
            // element's own children, between `{` and `}`.
            let is_array = pair
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .any(|t| t.kind() == SyntaxKind::L_BRACE);
            let values: Vec<SyntaxNode> = pair
                .children()
                .filter(|c| c.kind() != SyntaxKind::NAME_REF)
                .collect();
            if is_array {
                let elements: Box<[AnnotationArgument]> =
                    values.iter().map(|v| argument(None, v)).collect();
                return AnnotationArgument {
                    name,
                    class_literal: None,
                    enum_constant: None,
                    number: None,
                    boolean: None,
                    string_value: None,
                    elements: Some(elements),
                    annotation: None,
                };
            }
            match values.first() {
                Some(value) => argument(name, value),
                None => AnnotationArgument {
                    name,
                    class_literal: None,
                    enum_constant: None,
                    number: None,
                    boolean: None,
                    string_value: None,
                    elements: None,
                    annotation: None,
                },
            }
        })
        .collect()
}

/// The argument `name = value`, or a positional or array element `value`,
/// with what its value writes captured.
fn argument(name: Option<Name>, value: &SyntaxNode) -> AnnotationArgument {
    let literal = LiteralValue::of(value);
    AnnotationArgument {
        name,
        class_literal: literal.class_literal,
        enum_constant: literal.enum_constant,
        number: crate::collector::constants::number(value),
        boolean: literal.boolean,
        string_value: literal.string,
        elements: None,
        annotation: (value.kind() == SyntaxKind::ANNOTATION)
            .then(|| java_annotation(value).map(Box::new))
            .flatten(),
    }
}

/// What an annotation element's value writes, where it is a literal a
/// reader can take without evaluating it: `true`, a string literal with no
/// escape, a name whose last identifier is an enum constant's, as
/// `AccessLevel.PROTECTED` (ADR-0686), or a class literal `a.b.Foo.class`
/// (ADR-0687).
#[derive(Default)]
struct LiteralValue {
    boolean: Option<bool>,
    string: Option<smol_str::SmolStr>,
    enum_constant: Option<Name>,
    class_literal: Option<Box<[Name]>>,
}

impl LiteralValue {
    fn of(value: &SyntaxNode) -> LiteralValue {
        match value.kind() {
            SyntaxKind::CLASS_LITERAL_EXPR => {
                let segments: Box<[Name]> = value
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| Name::new(vlie_parse_queries::identifier_token_name(&t)))
                    .collect();
                // `String[].class` names an array type, which no name holds.
                let is_array = value
                    .descendants_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::L_BRACKET);
                LiteralValue {
                    class_literal: (!segments.is_empty() && !is_array).then_some(segments),
                    ..LiteralValue::default()
                }
            }
            SyntaxKind::LITERAL_EXPR => {
                let Some(token) = value
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| !t.kind().is_trivia())
                else {
                    return LiteralValue::default();
                };
                match token.kind() {
                    SyntaxKind::BOOL_LITERAL => LiteralValue {
                        boolean: Some(token.text() == "true"),
                        ..LiteralValue::default()
                    },
                    SyntaxKind::STRING_LITERAL => {
                        let text = token.text();
                        let inner = text.strip_prefix('"').and_then(|t| t.strip_suffix('"'));
                        LiteralValue {
                            string: inner
                                .and_then(|s| crate::collector::constants::unescape(s, true)),
                            ..LiteralValue::default()
                        }
                    }
                    _ => LiteralValue::default(),
                }
            }
            SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => LiteralValue {
                enum_constant: value
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| t.kind() == SyntaxKind::IDENT)
                    .last()
                    .map(|t| Name::new(vlie_parse_queries::identifier_token_name(&t))),
                ..LiteralValue::default()
            },
            _ => LiteralValue::default(),
        }
    }
}
