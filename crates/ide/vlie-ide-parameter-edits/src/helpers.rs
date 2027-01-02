// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure expression and type-classification helpers shared by signature
//! refactorings and local extraction.

use vlie_hir_queries::{ExprId, FunctionLoc};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

/// Whether `ty` is a non-null primitive (or Kotlin unboxed primitive) type.
pub(crate) fn primitive(db: &dyn Db, ty: Type<'_>) -> bool {
    if ty.nullability(db) != Nullability::NotNull {
        return false;
    }
    match ty.kind(db) {
        TypeKind::Primitive(_) | TypeKind::IntegerLiteral(_) => true,
        TypeKind::Applied { base, .. } => {
            let name = base.fqn(db);
            name.package == "kotlin"
                && name.class_path.len() == 1
                && matches!(
                    name.class_path[0].as_str(),
                    "Boolean" | "Byte" | "Short" | "Int" | "Long" | "Float" | "Double" | "Char"
                )
        }
        _ => false,
    }
}

/// Locate the lowered HIR expression corresponding to CST expression `node`
/// (stripping enclosing parentheses).
pub fn expression_site<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Option<(FunctionLoc<'db>, ExprId<'db>)> {
    let mut node = node.clone();
    while matches!(
        node.kind(),
        SyntaxKind::PAREN_EXPR | SyntaxKind::KT_PAREN_EXPR
    ) {
        node = node.first_child()?;
    }
    let mut owners = vlie_ide_symbol_queries::cursor_scope::bodies_at(db, file, &node);
    if owners.is_empty() {
        owners = vlie_ide_symbol_queries::navigation::file_bodies(db, file);
    }
    owners.into_iter().find_map(|func| {
        let body = vlie_hir_queries::function_body(db, func);
        let base = vlie_hir_queries::body_base_offset(db, func);
        Some((func, body.source_map.expr_for_node(&node, base)?))
    })
}
