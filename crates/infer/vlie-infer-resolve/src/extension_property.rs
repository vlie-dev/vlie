// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `extension_property` in `vlie-infer-resolve`.

use vlie_resolve::ResolvedName;
use vlie_types::Type;



/// A selected extension property and its type through both receivers.

/// The accepted properties of the nearest level of the tower that has one.
pub struct Level<'db> {
    /// The properties, in lookup order and never none.
    pub names: Vec<ResolvedName<'db>>,
    /// The implicit dispatch receiver that supplies them.
    pub dispatch: Option<Type<'db>>,
}

