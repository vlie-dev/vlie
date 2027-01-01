// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::JavaVersion;
use vlie_parse_queries::{
    AstNode, SyntaxNode,
    ast::java::{Expr, make},
};
use vlie_salsa::{Db, SourceFile};
use vlie_type_model::{Type, TypeKind};

use super::{Declaration, Selection};
use crate::refactor::types::{Scope, Slot, TypeSyntax, Unrepresentable, type_node};

mod constants;
pub(super) use constants::Constants;
use constants::Narrowing;
#[cfg(feature = "test-utils")]
pub use constants::SEARCHES;

/// Whether the name can bind a local at this release.
pub(super) fn valid_name(db: &dyn Db, file: SourceFile, name: &str) -> bool {
    let release = vlie_salsa::resolve_target_versions(db, file.file_id(db)).java;
    make::Identifier::new(name, release, make::NameContext::Ordinary).is_ok()
}

/// The type of a variable that takes the value of `node`, where `ty` is the
/// type the expression has alone.
pub(super) fn narrowed_type<'db>(
    db: &'db dyn Db,
    constants: &Constants<'db>,
    node: &SyntaxNode,
    ty: Type<'db>,
) -> Type<'db> {
    match constants.narrowing(node) {
        Some(Narrowing::To(narrow)) => {
            Type::new(db, TypeKind::Primitive(narrow), ty.nullability(db))
        }
        _ => ty,
    }
}

/// Whether the variable that takes the value of `node` has to be a constant.
pub(super) fn stays_constant(constants: &Constants<'_>, node: &SyntaxNode) -> bool {
    matches!(constants.narrowing(node), Some(Narrowing::Constant))
}

/// Build a Java local from the selected expression and its inferred type.
pub(super) fn declaration(
    db: &dyn Db,
    file: SourceFile,
    selection: &Selection,
    ty: Type<'_>,
    name: &str,
    declare_final: bool,
    use_var: bool,
) -> Option<Declaration> {
    let release = vlie_salsa::resolve_target_versions(db, file.file_id(db)).java;
    let name_node = make::Identifier::new(name, release, make::NameContext::Ordinary).ok()?;
    let scope = Scope {
        at: selection.statement.text_range().start(),
        slot: Slot::Other,
    };
    let (ty, imports) = match type_node(db, file, scope, ty) {
        Ok(written) => {
            let TypeSyntax::Java(ty) = written.syntax else {
                return None;
            };
            (ty, written.imports)
        }
        Err(
            Unrepresentable::Anonymous
            | Unrepresentable::Intersection
            | Unrepresentable::Inaccessible
            | Unrepresentable::Shadowed
            | Unrepresentable::OutOfScope
            | Unrepresentable::InvalidName,
        ) if use_var && release >= JavaVersion(10) => (
            vlie_parse_queries::ast::java::Type::VarType(make::var_type()),
            Vec::new(),
        ),
        Err(_) => return None,
    };
    let expr = Expr::cast(selection.node.clone())?;
    let modifiers = [make::Modifier::Final];
    let modifiers = if declare_final { &modifiers[..] } else { &[] };
    let node = make::local_variable(modifiers, &ty, &name_node, &expr);
    Some(Declaration {
        text: node.syntax().text().to_string(),
        name: name.to_owned(),
        imports,
    })
}
