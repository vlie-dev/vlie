// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac's off-by-default lint warnings that read a body's types, as one
//! post-pass over the typed body:
//!
//! - `StaticAccessThroughInstance` (J07007): a static field or method reached
//!   through an expression rather than its type (JLS 15.11.1, 15.12.4.1),
//!   javac's `static` category.
//! - `StaticMemberOfUnnamedClassThroughInstance` (J07016): a static method
//!   of an anonymous or local class called through an expression, the same
//!   category.
//! - `StaticInterfaceMethodThroughInstance` (J07017): an interface's static
//!   method called through an expression, an error whatever the lints say
//!   (JLS 15.12.3).
//! - `RedundantCast` (J29002): a cast to the type its operand already has
//!   (JLS 15.16), javac's `cast` category.
//! - `CompoundAssignmentNarrowing` (J08012): a compound assignment whose
//!   right operand's type doesn't convert to the left's by assignment, so the
//!   implicit cast loses precision (JLS 15.26.2), javac's `lossy-conversions`
//!   category.
//! - `UncheckedAssignment` (J09011): a raw value assigned to a parameterized
//!   type, an unchecked conversion (JLS 5.1.9), javac's `unchecked` category.
//! - `UncheckedCast` (J09012): a cast to a parameterized type the run time
//!   can't check, from a raw type or a supertype (JLS 5.5), the same category.
//! - `UncheckedCallOnRawType` (J09013): a method called through a raw
//!   receiver whose parameters name the class's type variables (JLS 4.8),
//!   the same category.
//! - `UncheckedGenericArrayCreation` (J09016): a variable-arity invocation
//!   whose varargs array has a non-reifiable element type (JLS 15.12.4.2),
//!   the same category.
//! - `UncheckedMethodInvocation` (J09017): an invocation applicable only by
//!   an unchecked conversion of an argument (JLS 15.12.2.6), the same
//!   category.
//! - `UncheckedAssignToField` (J09021): an assignment to a field of a raw
//!   type whose type names a type variable of its class (JLS 4.8), the same
//!   category.

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;

use vlie_inference_context::context::InferenceContext;

/// Whether a member access's receiver names a type or a package rather than
/// a value.
pub fn denotes_type<'db>(ctx: &InferenceContext<'db>, receiver: ExprId<'db>) -> bool {
    ctx.in_progress.is_type_name(receiver)
        || matches!(
            ctx.in_progress.path_resolutions.get(receiver),
            Some(ResolvedName::Type(_) | ResolvedName::Package(_))
        )
}
