// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR pattern enum.

use crate::expr::Path;
use crate::{BindingId, ExprId, PatId};
use vlie_def::TypeRef;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pat<'db> {
    Missing,
    Wild,
    Bind {
        binding: BindingId<'db>,
        subpat: Option<PatId<'db>>,
    },
    Literal(ExprId<'db>),
    TypeTest {
        type_ref: TypeRef,
        binding: Option<BindingId<'db>>,
        /// The test holds for a value that isn't of the type, a Kotlin
        /// `when` entry's `!is T`.
        negated: bool,
    },
    Destructure {
        type_ref: Option<TypeRef>,
        fields: Box<[PatId<'db>]>,
    },
    Or(Box<[PatId<'db>]>),
    Path(Path),
}
