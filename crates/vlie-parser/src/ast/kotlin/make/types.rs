// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::iter;

use vlie_common::SyntaxKind::*;

use crate::ast::kotlin::{
    KtDefinitelyNonNullType, KtFunctionType, KtNullableType, KtType, KtTypeProjection, KtUserType,
};
use crate::parser::kotlin::declarations::is_modifier_keyword;
use crate::parser::{AstNode, SyntaxNode};

use super::{Builder, Identifier, build};

/// One segment of a user type, with its own optional type arguments.
#[derive(Copy, Clone, Debug)]
pub struct TypeSegment<'a> {
    /// The segment's identifier.
    pub name: &'a Identifier,
    /// Its arguments in source order. An empty slice omits the angle brackets.
    pub arguments: &'a [KtTypeProjection],
}

/// A use-site type argument in a generic type.
#[derive(Copy, Clone, Debug)]
pub enum Projection<'a> {
    /// A plain type with no variance marker.
    Invariant(&'a KtType),
    /// A contravariant argument.
    In(&'a KtType),
    /// A covariant argument.
    Out(&'a KtType),
    /// The star projection.
    Star,
}

/// Builds a type argument with the parser's variance wrapper.
#[must_use]
pub fn type_projection(projection: Projection<'_>) -> KtTypeProjection {
    KtTypeProjection {
        syntax: build(KT_TYPE_PROJECTION, |out| {
            let (variance, type_) = match projection {
                Projection::Invariant(type_) => (None, type_),
                Projection::In(type_) => (Some((KT_IN_KW, "in")), type_),
                Projection::Out(type_) => (Some((IDENT, "out")), type_),
                Projection::Star => {
                    out.token(STAR, "*");
                    return;
                }
            };
            if let Some((kind, text)) = variance {
                out.node(KT_MODIFIER_LIST, |out| out.token(kind, text));
                out.space();
            }
            out.child(type_);
        }),
    }
}

/// Builds an unqualified user type with no type arguments.
#[must_use]
pub fn simple_type(name: &Identifier) -> KtUserType {
    user_type(
        TypeSegment {
            name,
            arguments: &[],
        },
        &[],
    )
}

/// Builds a user type with one or more qualified segments.
#[must_use]
pub fn user_type(first: TypeSegment<'_>, rest: &[TypeSegment<'_>]) -> KtUserType {
    KtUserType {
        syntax: build(KT_USER_TYPE, |out| {
            for (index, segment) in iter::once(first).chain(rest.iter().copied()).enumerate() {
                if index != 0 {
                    out.token(DOT, ".");
                }
                out.node(KT_NAME_REF, |out| {
                    let name = &segment.name.0;
                    // At the start of a type these contextual names can be consumed
                    // as a function-type or projection modifier.
                    if index == 0 && (is_modifier_keyword(name) || name == "context") {
                        out.token(IDENT, &format!("`{name}`"));
                    } else {
                        out.ident(segment.name);
                    }
                });
                if !segment.arguments.is_empty() {
                    out.node(KT_TYPE_ARG_LIST, |out| {
                        out.token(LT, "<");
                        out.comma_list(segment.arguments);
                        out.token(GT, ">");
                    });
                }
            }
        }),
    }
}

/// Builds a nullable type, grouping a function type or intersection before `?`.
#[must_use]
pub fn nullable_type(type_: &KtType) -> KtNullableType {
    KtNullableType {
        syntax: build(KT_NULLABLE_TYPE, |out| {
            receiver(out, type_);
            out.token(QUESTION, "?");
        }),
    }
}

/// Builds a definitely non-null type, `T & Any`, from a type variable and
/// the type that excludes `null`.
#[must_use]
pub fn definitely_non_null_type(variable: &KtType, any: &KtType) -> KtDefinitelyNonNullType {
    KtDefinitelyNonNullType {
        syntax: build(KT_DEFINITELY_NON_NULL_TYPE, |out| {
            out.child(variable);
            out.space();
            out.token(AMP, "&");
            out.space();
            out.child(any);
        }),
    }
}

/// One named or unnamed parameter of a function type.
#[derive(Copy, Clone, Debug)]
pub struct FunctionTypeParameter<'a> {
    /// A name when the parameter is written as `name: Type`.
    pub name: Option<&'a Identifier>,
    /// The parameter's type.
    pub type_: &'a KtType,
}

/// The syntax of a function type.
#[derive(Copy, Clone, Debug)]
pub struct FunctionType<'a> {
    /// Include the `suspend` modifier.
    pub suspend: bool,
    /// The extension receiver if present.
    pub receiver: Option<&'a KtType>,
    /// Parameters in source order.
    pub parameters: &'a [FunctionTypeParameter<'a>],
    /// The type after the arrow.
    pub result: &'a KtType,
}

/// Builds a function type with an optional receiver and `suspend` modifier.
#[must_use]
pub fn function_type(signature: FunctionType<'_>) -> KtFunctionType {
    KtFunctionType {
        syntax: build(KT_FUNCTION_TYPE, |out| {
            if signature.suspend {
                out.token(IDENT, "suspend");
                out.space();
            }
            if let Some(type_) = signature.receiver {
                receiver(out, type_);
                out.token(DOT, ".");
            }
            out.node(KT_PARAM_LIST, |out| {
                out.token(L_PAREN, "(");
                out.separated(signature.parameters, (COMMA, ","), |out, param| {
                    out.node(KT_PARAM, |out| {
                        if let Some(name) = param.name {
                            out.name(KT_NAME, name);
                            out.annotation(param.type_);
                        } else {
                            out.child(param.type_);
                        }
                    });
                });
                out.token(R_PAREN, ")");
            });
            out.space();
            out.token(ARROW, "->");
            out.space();
            out.child(signature.result);
        }),
    }
}

fn receiver(out: &mut Builder, type_: &KtType) {
    match type_ {
        KtType::KtFunctionType(_) | KtType::KtDefinitelyNonNullType(_) => {
            out.node(KT_PAREN_TYPE, |out| {
                out.token(L_PAREN, "(");
                let node = type_.syntax();
                // Within parentheses Kotlin's CST stores the leading suspend
                // modifier of a function type on the surrounding paren type.
                let direct_tokens = || {
                    node.children_with_tokens()
                        .map_while(rowan::NodeOrToken::into_token)
                };
                let suspend = direct_tokens()
                    .find(|token| !token.kind().is_trivia())
                    .filter(|token| token.kind() == IDENT && token.text() == "suspend");
                let skip_through = suspend.map(|modifier| modifier.text_range().end());
                if let Some(end) = skip_through {
                    out.node(KT_MODIFIER_LIST, |out| {
                        for token in direct_tokens()
                            .skip_while(|token| matches!(token.kind(), WHITESPACE | NEWLINE))
                            .take_while(|token| token.text_range().end() <= end)
                        {
                            out.token(token.kind(), token.text());
                        }
                    });
                }
                out.copy(node, |_| false, skip_through);
                out.token(R_PAREN, ")");
            });
        }
        _ => out.child(type_),
    }
}

pub(super) fn declaration_receiver(out: &mut Builder, type_: &KtType) {
    out.node(KT_RECEIVER_TYPE, |out| {
        // The extension-declaration grammar stores bare identifier tokens on a
        // user type receiver. Generic arguments still have their normal shapes.
        if let Some(user) = receiver_user_type(type_.syntax()) {
            out.copy(
                type_.syntax(),
                |node| node.kind() == KT_NAME_REF && node.parent().as_ref() == Some(&user),
                None,
            );
        } else {
            receiver(out, type_);
        }
    });
    out.token(DOT, ".");
}

fn receiver_user_type(node: &SyntaxNode) -> Option<SyntaxNode> {
    let mut node = node.clone();
    while node.kind() == KT_NULLABLE_TYPE {
        node = node.first_child()?;
    }
    (node.kind() == KT_USER_TYPE).then_some(node)
}
