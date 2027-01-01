// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java declaration-level semantic checks: generics, redeclaration, context,
//! inheritance, class kinds, construction, checked exceptions, and
//! serialization.

#[cfg(test)]
use vlie_test_support as _;

pub mod checked;
pub mod class_kind;
pub mod construction;
pub mod context;
pub mod exceptions;
pub mod generics;
pub mod redeclaration;
pub mod resolution;
pub mod serial;

use vlie_analysis_modules::module_graph;
use vlie_analysis_semantic_context::semantic;

/// Whether `node` is the implicit class the parser builds for a compact
/// source file (JLS 7.3): a top-level class with no `class` keyword. A class
/// whose name failed to parse, such as `class 123 {}`, has the keyword and
/// no name, and is an ordinary class.
pub fn is_implicit_class(node: &vlie_parse_queries::SyntaxNode) -> bool {
    use vlie_syntax_kind::SyntaxKind;
    node.kind() == SyntaxKind::CLASS_DECL
        && node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::SOURCE_FILE)
        && !node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::CLASS_KW)
}

/// Whether the file's target Java release parses `sealed` classes and
/// `permits` clauses (`JavaFeature::SealedClasses.parsed_in`).
pub fn permits_clause_parsed(cx: &semantic::SemanticContext<'_>) -> bool {
    vlie_core::JavaFeature::SealedClasses.parsed_in(&vlie_salsa::resolve_target_versions(
        cx.db(),
        cx.file().file_id(cx.db()),
    ))
}

/// Whether `node` lies inside a `permits` clause that the file's Java
/// release does not parse.
pub fn in_unread_permits_clause(
    node: &vlie_parse_queries::SyntaxNode,
    cx: &semantic::SemanticContext<'_>,
) -> bool {
    !permits_clause_parsed(cx)
        && node
            .ancestors()
            .any(|a| a.kind() == vlie_syntax_kind::SyntaxKind::PERMITS_LIST)
}

pub mod unused_imports;
