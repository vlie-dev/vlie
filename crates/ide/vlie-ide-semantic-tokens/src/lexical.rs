// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the syntax tree alone says a token is (SPC-0320).

use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use super::{TokenType, modifier};

/// The bits of a parameter, local or type parameter, whose declaration is
/// always its definition.
const DEFINED: u32 = modifier::DECLARATION | modifier::DEFINITION;

/// The class the syntax tree alone gives `token`.
pub(super) fn class(token: &SyntaxToken) -> Option<(TokenType, u32)> {
    let kind = token.kind();
    match kind {
        SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT => Some((TokenType::Comment, 0)),
        SyntaxKind::DOC_COMMENT => Some((TokenType::Comment, modifier::DOCUMENTATION)),
        SyntaxKind::INT_LITERAL
        | SyntaxKind::LONG_LITERAL
        | SyntaxKind::UINT_LITERAL
        | SyntaxKind::ULONG_LITERAL
        | SyntaxKind::FLOAT_LITERAL
        | SyntaxKind::DOUBLE_LITERAL
        | SyntaxKind::BIG_INT_LITERAL
        | SyntaxKind::BIG_DEC_LITERAL => Some((TokenType::Number, 0)),
        SyntaxKind::BOOL_LITERAL | SyntaxKind::NULL_LITERAL => Some((TokenType::Keyword, 0)),
        SyntaxKind::STRING_LITERAL
        | SyntaxKind::CHAR_LITERAL
        | SyntaxKind::STRING_TEMPLATE_START
        | SyntaxKind::STRING_TEMPLATE_PART
        | SyntaxKind::STRING_TEMPLATE_END => Some((TokenType::String, 0)),
        _ if kind.is_literal() => Some((TokenType::String, 0)),
        _ if kind.is_keyword() => Some((TokenType::Keyword, 0)),
        SyntaxKind::IDENT => identifier(token),
        _ if token.text() == "@"
            && token.parent().is_some_and(|parent| {
                matches!(
                    parent.kind(),
                    SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION
                )
            }) =>
        {
            Some((TokenType::Decorator, 0))
        }
        // The `@` of a Kotlin label, `loop@` or `break@loop`.
        _ if token.text() == "@"
            && token.parent().is_some_and(|p| {
                matches!(p.kind(), SyntaxKind::KT_LABEL | SyntaxKind::KT_LABELED_EXPR)
            }) =>
        {
            Some((TokenType::Label, 0))
        }
        _ => None,
    }
}

/// The class an identifier's place in the tree gives it before any
/// resolution.
fn identifier(token: &SyntaxToken) -> Option<(TokenType, u32)> {
    // A name sits in a `NAME` or `NAME_REF` node; what it names is the node
    // above that.
    let mut owner = token.parent()?;
    if matches!(
        owner.kind(),
        SyntaxKind::NAME | SyntaxKind::NAME_REF | SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF
    ) {
        owner = owner.parent()?;
    }
    match owner.kind() {
        SyntaxKind::LABELED_STMT
        | SyntaxKind::BREAK_STMT
        | SyntaxKind::CONTINUE_STMT
        | SyntaxKind::KT_LABEL
        | SyntaxKind::KT_LABELED_EXPR => Some((TokenType::Label, 0)),
        // A Kotlin modifier such as `suspend` or `data` is an identifier in
        // the modifier list.
        SyntaxKind::KT_MODIFIER_LIST => Some((TokenType::Keyword, 0)),
        SyntaxKind::TYPE_PARAM | SyntaxKind::KT_TYPE_PARAM => {
            Some((TokenType::TypeParameter, DEFINED))
        }
        // A `for` loop's variable is a read-only local, not a parameter.
        SyntaxKind::KT_PARAM
            if owner
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::KT_FOR_STMT) =>
        {
            Some((TokenType::Variable, DEFINED | modifier::READONLY))
        }
        SyntaxKind::KT_CLASS_PARAM => {
            let property = owner.children_with_tokens().find(|token| {
                matches!(token.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW)
            });
            match property.map(|token| token.kind()) {
                Some(SyntaxKind::KT_VAL_KW) => {
                    Some((TokenType::Property, DEFINED | modifier::READONLY))
                }
                Some(SyntaxKind::KT_VAR_KW) => {
                    Some((TokenType::Property, DEFINED | modifier::MUTABLE))
                }
                _ => Some((TokenType::Parameter, DEFINED | modifier::READONLY)),
            }
        }
        SyntaxKind::PARAM | SyntaxKind::KT_PARAM | SyntaxKind::KT_LAMBDA_PARAM => {
            Some((TokenType::Parameter, DEFINED))
        }
        // A Kotlin local, alone or destructured, is a variable, and a `val`
        // one is read-only (SPC-0320).
        SyntaxKind::KT_PROPERTY_DECL if is_local(&owner) => {
            Some((TokenType::Variable, DEFINED | val_bit(&owner)))
        }
        SyntaxKind::KT_DESTRUCTURING_COMPONENT => {
            // A local destructuring declaration, `val (a, b)` or
            // `var (a, b)`, holds the list directly and says whether its
            // names are read-only; in a `for` loop or a lambda they always
            // are.
            let readonly = match owner
                .ancestors()
                .skip(1)
                .find(|n| n.kind() != SyntaxKind::KT_DESTRUCTURING_DECL)
            {
                Some(declaration) if declaration.kind() == SyntaxKind::KT_PROPERTY_DECL => {
                    val_bit(&declaration)
                }
                _ => modifier::READONLY,
            };
            Some((TokenType::Variable, DEFINED | readonly))
        }
        SyntaxKind::DECLARATOR => Some((TokenType::Variable, DEFINED)),
        // The class's outline entry stands for its constructors in a
        // workspace file, so nothing after this pass classifies the name.
        SyntaxKind::CONSTRUCTOR_DECL => Some((TokenType::Method, DEFINED | deprecated_bit(&owner))),
        SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY | SyntaxKind::KT_ANNOTATION => {
            Some((TokenType::Decorator, 0))
        }
        _ if token.parent_ancestors().any(|n| {
            matches!(
                n.kind(),
                SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE
            )
        }) =>
        {
            Some((TokenType::Namespace, 0))
        }
        _ if names_type_parameter(token) => Some((TokenType::TypeParameter, 0)),
        _ => None,
    }
}

/// The `deprecated` bit for a Java declaration annotated `@Deprecated`.
fn deprecated_bit(declaration: &SyntaxNode) -> u32 {
    let deprecated = declaration
        .children()
        .filter(|child| child.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|modifiers| modifiers.children())
        .filter(|child| child.kind() == SyntaxKind::ANNOTATION)
        .filter_map(|annotation| {
            vlie_ide_symbol_queries::navigation::annotation_name(&annotation).pop()
        })
        .any(|name| vlie_ide_symbol_queries::navigation::names(&name, "Deprecated"));
    if deprecated { modifier::DEPRECATED } else { 0 }
}

/// Whether a Kotlin property declaration is a local: one inside a block or
/// the subject of a `when`, not a class body or the file.
fn is_local(declaration: &SyntaxNode) -> bool {
    declaration
        .ancestors()
        .skip(1)
        .find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::KT_BLOCK
                    | SyntaxKind::KT_CLASS_BODY
                    | SyntaxKind::KT_LAMBDA_EXPR
                    | SyntaxKind::KT_WHEN_EXPR
            )
        })
        .is_some_and(|n| n.kind() != SyntaxKind::KT_CLASS_BODY)
}

/// The `readonly` bit for a declaration written with `val`.
fn val_bit(declaration: &SyntaxNode) -> u32 {
    // The declaration's own keyword comes before anything it nests.
    let is_val = declaration
        .descendants_with_tokens()
        .find(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
        .is_some_and(|t| t.kind() == SyntaxKind::KT_VAL_KW);
    if is_val { modifier::READONLY } else { 0 }
}

/// Whether `token` is a one-segment type reference naming a type parameter
/// of a declaration around it.
fn names_type_parameter(token: &SyntaxToken) -> bool {
    let Some(reference) = token
        .parent_ancestors()
        .find(|n| matches!(n.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE))
    else {
        return false;
    };
    let single = vlie_ide_symbol_queries::navigation::name_segments(&reference).len() == 1;
    single
        // A body declares no type parameter, and reading its children for
        // each reference inside costs the square of a long class.
        && reference.ancestors().filter(|n| !is_body(n)).any(|declaration| {
            declaration
                .children()
                .filter(|n| {
                    matches!(
                        n.kind(),
                        SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_PARAM_LIST
                    )
                })
                .flat_map(|list| list.children())
                .filter_map(|param| vlie_ide_symbol_queries::navigation::header_name(&param))
                .any(|name| vlie_ide_symbol_queries::navigation::same_name(&name, token))
        })
}

/// Whether `node` lists members or statements, as many as the source has.
fn is_body(node: &SyntaxNode) -> bool {
    matches!(
        node.kind(),
        SyntaxKind::SOURCE_FILE
            | SyntaxKind::KT_SOURCE_FILE
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::KT_CLASS_BODY
            | SyntaxKind::BLOCK
            | SyntaxKind::KT_BLOCK
    )
}
