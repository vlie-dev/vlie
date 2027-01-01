// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the hierarchy tests share.

use vlie_salsa::{Db, TypeId};

/// The top-level class `package.name`.
pub fn ty<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id(db, package, name)
        .unwrap_or_else(|| panic!("missing test declaration {package}.{name}"))
}
