// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension_property` in `vlie-inference-receiver-lookup`.

use vlie_name_resolution::ResolvedName;
use vlie_type_model::Type;

/// The accepted properties of the nearest level of the tower that has one.
pub struct Level<'db> {
    /// The properties, in lookup order and never none.
    pub names: Vec<ResolvedName<'db>>,
    /// The implicit dispatch receiver that supplies them.
    pub dispatch: Option<Type<'db>>,
}
