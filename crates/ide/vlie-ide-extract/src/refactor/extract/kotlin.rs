// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_parse_queries::{
    AstNode, SyntaxNode,
    ast::kotlin::{KtExpr, make},
};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{PrimitiveType, Type, TypeKind};

use crate::refactor::change_signature::effects::results;
use crate::refactor::types::{Scope, Slot, TypeSyntax, type_node};

use super::{Declaration, Selection, expression_site};

/// Whether the name can bind a Kotlin local property.
pub(super) fn valid_name(name: &str) -> bool {
    name.parse::<make::Identifier>().is_ok()
}

/// Whether the name is a plain Kotlin identifier that needs no backtick
/// escaping (used when deriving an automatic variable name).
pub(super) fn plain_name(name: &str) -> bool {
    make::is_plain_name(name)
}

/// The type the place of `node` gives it, where `ty` is the one it has alone:
/// a branch such as `1` is a `Long` where a `Long` is expected, and an `Int`
/// otherwise, and so is an operand of `1 + 2`.
pub(super) fn widened_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
    ty: Type<'db>,
) -> Type<'db> {
    let is_int = match ty.kind(db) {
        TypeKind::Primitive(PrimitiveType::Int) | TypeKind::IntegerLiteral(_) => true,
        TypeKind::Applied { base, .. } => {
            let name = base.fqn(db);
            name.package == "kotlin" && name.class_path.len() == 1 && name.class_path[0] == "Int"
        }
        _ => false,
    };
    if !is_int {
        return ty;
    }
    results(node)
        .iter()
        .find_map(|result| {
            let (func, expr) = expression_site(db, file, result)?;
            vlie_inference_bodies::inference(db, func).contextual_integer_type(expr)
        })
        .or_else(|| arithmetic_type(db, file, node))
        // Another branch can still be null.
        .map_or(ty, |place| {
            place.with_top_nullability(db, ty.nullability(db))
        })
}

/// The type that arithmetic on untyped constants has at its place, where `node`
/// is an operand of it.
fn arithmetic_type<'db>(db: &'db dyn Db, file: SourceFile, node: &SyntaxNode) -> Option<Type<'db>> {
    node.ancestors()
        .skip(1)
        .take_while(|outer| {
            matches!(
                outer.kind(),
                SyntaxKind::KT_BINARY_EXPR | SyntaxKind::KT_PAREN_EXPR
            )
        })
        .filter(|outer| outer.kind() == SyntaxKind::KT_BINARY_EXPR)
        .find_map(|outer| {
            let (func, expr) = expression_site(db, file, &outer)?;
            vlie_inference_bodies::inference(db, func).contextual_integer_type(expr)
        })
}

/// Whether `node` is a call whose type arguments Kotlin infers, which its
/// place can decide.
fn infers_type_arguments(db: &dyn Db, file: SourceFile, node: &SyntaxNode) -> bool {
    expression_site(db, file, node).is_some_and(|(func, expr)| {
        // `a?.f()` wraps the call it makes.
        let call = match vlie_hir_queries::function_body(db, func).body.exprs[expr] {
            vlie_hir_queries::Expr::SafeCall { call, .. } => call,
            _ => expr,
        };
        vlie_inference_bodies::inference(db, func)
            .method_type_args(call)
            .is_some()
    })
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
    // Kotlin's expected type can decide the type of a numeric constant, a
    // generic call or a lambda, also of one in a branch. Preserve it when
    // moving the expression into its own initializer.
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
    let contextual = results(&selection.node)
        .iter()
        .any(|result| match result.kind() {
            SyntaxKind::KT_LITERAL_EXPR
            | SyntaxKind::KT_BINARY_EXPR
            | SyntaxKind::KT_UNARY_EXPR
                if numeric_type =>
            {
                true
            }
            SyntaxKind::KT_LAMBDA_EXPR
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_CALLABLE_REF => true,
            _ => infers_type_arguments(db, file, result),
        });
    let (type_, imports) = if contextual {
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
