// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR statement enum.

use vlie_item_tree::TypeRef;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stmt<'db> {
    Let {
        pat: crate::PatId<'db>,
        type_ref: Option<TypeRef>,
        initializer: Option<crate::ExprId<'db>>,
        /// The `by <expr>` delegate expression (Kotlin `val x by lazy { … }`), kept
        /// distinct from `initializer` because a delegate's type is not the
        /// binding's type — the binding is typed from the delegate's resolved
        /// `getValue` return type instead.
        delegate: Option<crate::ExprId<'db>>,
        is_mutable: bool,
    },
    Expr(crate::ExprId<'db>),
}
