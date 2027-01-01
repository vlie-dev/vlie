// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and regression tests for [`super::TypeDecl`] and [`super::DeclProvider`].

mod bytecode;
mod member_lookup;
mod source;

use std::sync::Arc;

use vlie_salsa::Db;

use crate::decl_queries::{type_decl, workspace_type_index};

use super::TypeDecl;

/// Looks up the `TypeDecl` for the top-level class named `name` in
/// `package` via the workspace type index.
pub(super) fn decl_for_in(db: &dyn Db, package: &str, name: &str) -> Arc<TypeDecl> {
    let index = workspace_type_index(db);
    let hits = index.types_in_package(package);
    let (_, type_id) = hits
        .iter()
        .find(|(n, _)| n.as_str() == name)
        .unwrap_or_else(|| panic!("type '{name}' not found in package '{package}'"));
    type_decl(db, *type_id)
}
