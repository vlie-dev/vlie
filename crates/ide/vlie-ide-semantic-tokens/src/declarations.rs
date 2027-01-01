// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic tokens of the declarations an outline lists (SPC-0320).

use rowan::TextRange;
use rustc_hash::FxHashMap;
use vlie_core::Language;
use vlie_parse_queries::positioning::token_at_offset;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::{SemanticToken, TokenType, classes, locals, modifier};
use vlie_ide_symbol_queries::structure::SymbolKind;

/// Classify what `range` of the tree `root` names as the outline declares it:
/// one token, or each name of a module's dotted name, whose dots, comments
/// and line breaks are no part of a name.
pub(super) fn declare(
    tokens: &mut FxHashMap<TextRange, SemanticToken>,
    root: &SyntaxNode,
    range: TextRange,
    symbol: SymbolKind,
    deprecated: bool,
) {
    let (kind, mut modifiers) = symbol_class(symbol);
    modifiers |= modifier::DECLARATION;
    if deprecated {
        modifiers |= modifier::DEPRECATED;
    }
    if is_definition(root, range) {
        modifiers |= modifier::DEFINITION;
    }
    let first = token_at_offset(root, range.start()).right_biased();
    let names = std::iter::successors(first, SyntaxToken::next_token)
        .take_while(|token| token.text_range().start() < range.end())
        .filter(|token| token.text_range() == range || token.kind() == SyntaxKind::IDENT);
    for range in names.map(|token| token.text_range()) {
        tokens.insert(
            range,
            SemanticToken {
                range,
                kind,
                modifiers,
            },
        );
    }
}

/// Adds to the token of each declared name at `names` of `file` what its
/// declaration says of it, as each use of the name does: `static`,
/// `readonly`, `abstract`, `async` and the rest.
pub(super) fn modifiers(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    names: impl Iterator<Item = TextRange>,
    tokens: &mut FxHashMap<TextRange, SemanticToken>,
) {
    let view = vlie_ide_symbol_queries::navigation::symbol_view(db, file);
    let declared = vlie_ide_symbol_queries::navigation::declared_names(db, file);
    for range in names {
        let bits = match declared.get(&range) {
            Some(symbol) => classes::def_class(db, view, symbol, root).map(|(_, bits)| bits),
            None => (file.language(db) == Language::KotlinScript)
                .then(|| token_at_offset(root, range.start()).right_biased())
                .flatten()
                .map(|token| script_bits(&token)),
        };
        if let Some(bits) = bits
            && let Some(found) = tokens.get_mut(&range)
        {
            found.modifiers |= bits;
        }
    }
}

/// What a top-level declaration of a script, which has no class to hold it,
/// writes of itself.
fn script_bits(name: &SyntaxToken) -> u32 {
    let Some(declaration) = name.parent_ancestors().find(|node| {
        matches!(
            node.kind(),
            SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
        )
    }) else {
        return 0;
    };
    let mut bits = locals::function_bits(&declaration);
    if declaration.kind() == SyntaxKind::KT_PROPERTY_DECL {
        let val = declaration
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_VAL_KW);
        bits |= if val {
            modifier::READONLY
        } else {
            modifier::MUTABLE
        };
    }
    bits
}

/// The class of a declaration from the outline.
fn symbol_class(kind: SymbolKind) -> (TokenType, u32) {
    match kind {
        SymbolKind::Class | SymbolKind::Record => (TokenType::Class, 0),
        SymbolKind::Interface => (TokenType::Interface, 0),
        SymbolKind::Enum => (TokenType::Enum, 0),
        SymbolKind::Annotation => (TokenType::Decorator, 0),
        SymbolKind::Object => (TokenType::Class, modifier::STATIC),
        SymbolKind::Method | SymbolKind::Constructor => (TokenType::Method, 0),
        SymbolKind::Field | SymbolKind::Property => (TokenType::Property, 0),
        SymbolKind::EnumConstant => (TokenType::EnumMember, modifier::READONLY | modifier::STATIC),
        SymbolKind::Function => (TokenType::Function, 0),
        SymbolKind::TypeAlias => (TokenType::Type, 0),
        SymbolKind::Module => (TokenType::Namespace, 0),
    }
}

/// Whether the declaration whose name is at `name` is its definition too: a
/// function with its body, and a property that has a value or storage of its
/// own. An abstract, interface, `native`, `external` or `expect` one without
/// is a declaration only.
fn is_definition(root: &SyntaxNode, name: TextRange) -> bool {
    let Some(token) = token_at_offset(root, name.start()).right_biased() else {
        return true;
    };
    if token.parent_ancestors().any(|node| {
        matches!(
            node.kind(),
            SyntaxKind::KT_CLASS_DECL
                | SyntaxKind::KT_OBJECT_DECL
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_PROPERTY_DECL
        ) && has_modifier(&node, "expect")
    }) {
        return false;
    }
    let declaration = token
        .parent_ancestors()
        .find(|node| !matches!(node.kind(), SyntaxKind::NAME | SyntaxKind::KT_NAME));
    let Some(declaration) = declaration else {
        return true;
    };
    match declaration.kind() {
        SyntaxKind::METHOD_DECL => declaration
            .children()
            .any(|c| matches!(c.kind(), SyntaxKind::BLOCK | SyntaxKind::BLOCK_STUB)),
        SyntaxKind::KT_FUN_DECL => declaration.children_with_tokens().any(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_BLOCK | SyntaxKind::BLOCK_STUB | SyntaxKind::EQ
            )
        }),
        SyntaxKind::KT_PROPERTY_DECL => {
            let value = declaration
                .children_with_tokens()
                .any(|c| matches!(c.kind(), SyntaxKind::EQ | SyntaxKind::KT_PROPERTY_DELEGATE))
                || declaration
                    .children()
                    .filter(|c| matches!(c.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER))
                    .any(|accessor| {
                        accessor.children_with_tokens().any(|c| {
                            matches!(
                                c.kind(),
                                SyntaxKind::KT_BLOCK | SyntaxKind::BLOCK_STUB | SyntaxKind::EQ
                            )
                        })
                    });
            value
                || !(has_modifier(&declaration, "abstract")
                    || has_modifier(&declaration, "external")
                    || in_interface(&declaration))
        }
        _ => true,
    }
}

/// Whether the modifier list of `declaration` writes `keyword` itself: an
/// annotation's arguments may name anything.
pub(super) fn has_modifier(declaration: &SyntaxNode, keyword: &str) -> bool {
    declaration
        .children()
        .filter(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|list| list.children_with_tokens())
        .filter_map(rowan::NodeOrToken::into_token)
        .any(|token| token.text() == keyword)
}

/// Whether `declaration` is a member of an interface.
fn in_interface(declaration: &SyntaxNode) -> bool {
    declaration
        .parent()
        .and_then(|body| body.parent())
        .is_some_and(|class| {
            class
                .children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .any(|token| token.text() == "interface")
        })
}
