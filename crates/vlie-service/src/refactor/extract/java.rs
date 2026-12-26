// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_common::JavaVersion;
use vlie_parser::{
    AstNode,
    ast::java::{Expr, make},
};
use vlie_salsa::{Db, SourceFile};
use vlie_types::Type;

use super::{Declaration, Selection};
use crate::refactor::types::{Scope, Slot, TypeSyntax, Unrepresentable, type_node};

/// Whether the name can bind a local at this release.
pub(super) fn valid_name(db: &dyn Db, file: SourceFile, name: &str) -> bool {
    let release = vlie_salsa::resolve_target_versions(db, file.file_id(db)).java;
    make::Identifier::new(name, release, make::NameContext::Ordinary).is_ok()
}

/// Build a Java local from the selected expression and its inferred type.
pub(super) fn declaration(
    db: &dyn Db,
    file: SourceFile,
    selection: &Selection,
    ty: Type<'_>,
    name: &str,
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
        ) if db.extract_local_options().use_var && release >= JavaVersion(10) => (
            vlie_parser::ast::java::Type::VarType(make::var_type()),
            Vec::new(),
        ),
        Err(_) => return None,
    };
    let expr = Expr::cast(selection.node.clone())?;
    let modifiers = [make::Modifier::Final];
    let modifiers = if db.extract_local_options().declare_final {
        &modifiers[..]
    } else {
        &[]
    };
    let node = make::local_variable(modifiers, &ty, &name_node, &expr);
    Some(Declaration {
        text: node.syntax().text().to_string(),
        name: name.to_owned(),
        imports,
    })
}
