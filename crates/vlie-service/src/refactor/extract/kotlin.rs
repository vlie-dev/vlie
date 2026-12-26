// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_common::SyntaxKind;
use vlie_parser::{
    AstNode,
    ast::kotlin::{KtExpr, make},
};
use vlie_salsa::{Db, SourceFile};
use vlie_types::{PrimitiveType, Type, TypeKind};

use crate::refactor::types::{Scope, Slot, TypeSyntax, type_node};

use super::{Declaration, Selection, expression_site};

/// Whether the name can bind a Kotlin local property.
pub(super) fn valid_name(name: &str) -> bool {
    name.parse::<make::Identifier>().is_ok()
}

/// Build a Kotlin local with the selected expression as its initializer.
pub(super) fn declaration(
    db: &dyn Db,
    file: SourceFile,
    selection: &Selection,
    ty: Type<'_>,
    name: &str,
) -> Option<Declaration> {
    let identifier = name.parse().ok()?;
    let expr = KtExpr::cast(selection.node.clone())?;
    // Kotlin's expected type can decide the type of a numeric constant or
    // generic call. Preserve it when moving the expression into its own
    // initializer.
    let numeric_type = match ty.kind(db) {
        TypeKind::Primitive(PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Long) => {
            true
        }
        TypeKind::Applied { base, .. } => {
            let name = base.fqn(db);
            name.package == "kotlin"
                && name.class_path.len() == 1
                && matches!(
                    name.class_path[0].as_str(),
                    "Byte" | "Short" | "Long" | "UByte" | "UShort" | "ULong"
                )
        }
        _ => false,
    };
    let numeric_context = numeric_type
        && matches!(
            selection.node.kind(),
            SyntaxKind::KT_LITERAL_EXPR
                | SyntaxKind::KT_BINARY_EXPR
                | SyntaxKind::KT_UNARY_EXPR
                | SyntaxKind::KT_PAREN_EXPR
        );
    let generic_call = expression_site(db, file, selection).is_some_and(|(func, expr)| {
        vlie_infer::inference(db, func)
            .method_type_args(expr)
            .is_some()
    });
    let (type_, imports) = if numeric_context || generic_call {
        let written = type_node(
            db,
            file,
            Scope {
                at: selection.statement.text_range().start(),
                slot: Slot::Other,
            },
            ty,
        )
        .ok()?;
        let TypeSyntax::Kotlin(type_) = written.syntax else {
            return None;
        };
        (Some(type_), written.imports)
    } else {
        (None, Vec::new())
    };
    let node = make::property(make::Binding::Val, &identifier, type_.as_ref(), Some(&expr));
    Some(Declaration {
        text: node.syntax().text().to_string(),
        name: make::name_expr(&identifier).syntax().text().to_string(),
        imports,
    })
}
