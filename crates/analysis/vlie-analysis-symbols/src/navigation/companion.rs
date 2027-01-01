// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin companion objects declared without a name.

use rowan::TextSize;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::declarations::{header_name, source_type, type_name};
use super::lookup::token_that;

/// The Kotlin companion object declared without a name whose `companion` or
/// `object` keyword holds `offset`. Those keywords are all that stands for
/// its name.
pub fn unnamed_companion_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    if file.language(db) == vlie_core::Language::Java {
        return None;
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = token_that(&root, offset, |token| {
        matches!(token.text(), "companion" | "object")
    })?;
    let declaration = token
        .parent_ancestors()
        .find(|node| node.kind() == SyntaxKind::KT_OBJECT_DECL)?;
    let unnamed = header_name(&declaration).is_none()
        && type_name(&declaration).is_some()
        && !token
            .parent_ancestors()
            .take_while(|node| *node != declaration)
            .any(|node| node.kind() == SyntaxKind::KT_CLASS_BODY);
    unnamed
        .then(|| source_type(db, file, &declaration))
        .flatten()
}
