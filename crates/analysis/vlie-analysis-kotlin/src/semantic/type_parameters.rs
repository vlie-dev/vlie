// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical ownership of Kotlin type parameters.

use smol_str::SmolStr;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

/// The names of a declaration's own type parameters in declaration order.
pub(crate) fn own_type_param_names(decl: &SyntaxNode) -> impl Iterator<Item = SmolStr> + use<> {
    decl.children()
        .filter(|child| child.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|param| param.kind() == SyntaxKind::KT_TYPE_PARAM)
        .filter_map(|param| {
            let name = param
                .children()
                .find(|child| child.kind() == SyntaxKind::KT_NAME)?;
            name.children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| token.kind() == SyntaxKind::IDENT)
                .map(|token| SmolStr::new(vlie_parse_queries::identifier_name(token.text())))
        })
}

/// All type-parameter names visible at this position, nearest owner first.
/// Class modifiers precede their own type parameter scope; callable
/// type parameters are already visible in the callable's annotations.
pub(crate) fn type_param_names_in_scope(node: &SyntaxNode) -> impl Iterator<Item = SmolStr> {
    vlie_analysis_semantic_context::semantic::type_param_owners(node)
        .filter(|(decl, via)| {
            !matches!(
                decl.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            ) || !via
                .as_ref()
                .is_some_and(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
        })
        .flat_map(|(decl, _)| own_type_param_names(&decl))
}
