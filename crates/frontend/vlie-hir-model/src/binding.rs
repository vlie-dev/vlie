// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR binding, label, and clause types.

use smol_str::SmolStr;

use crate::{BindingId, ExprId, PatId};
use vlie_item_tree::TypeRef;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding<'db> {
    pub name: SmolStr,
    pub is_mutable: bool,
    pub annotations: Box<[AnnotationRef<'db>]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub name: SmolStr,
}

/// One arm of a `switch` or `when`: a Java rule, a Java colon-form group with
/// its labels, or a Kotlin `when` branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchArm<'db> {
    pub pat: PatId<'db>,
    pub guard: Option<ExprId<'db>>,
    /// The arm's own statements. A colon-form group holds only the
    /// statements written after its labels, never those of a group it falls
    /// into.
    pub body: ExprId<'db>,
    /// Control that completes `body` normally continues into the next arm's
    /// body, as it does from one colon-form group into the next (JLS
    /// 14.11.3). False for a rule, a Kotlin branch and the last group.
    pub falls_through: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatchClause<'db> {
    pub binding: BindingId<'db>,
    pub exception_types: Box<[TypeRef]>,
    pub body: ExprId<'db>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationRef<'db> {
    pub name: SmolStr,
    pub qualifier: Option<Box<[SmolStr]>>,
    pub arguments: Box<[ExprId<'db>]>,
}
