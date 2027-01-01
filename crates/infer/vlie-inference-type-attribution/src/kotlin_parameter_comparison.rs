// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compares Kotlin parameter types for candidate signature matching.

use vlie_name_resolution::ResolvedName;
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.
use vlie_inference_receiver_lookup::kotlin_member_signatures::java_parameter_is_boxed;
use vlie_inference_receiver_lookup::kotlin_member_signatures::number_or_box;

/// Whether the parameter at `index` of the method `a` and that of `b`, given
/// with their erased types, are one parameter of an override. The nullness
/// either writes makes no other method, and `IntRange.contains(Int)`
/// overrides the `contains(java.lang.Integer)` its type argument gives
/// `ClosedRange`. The JVM tells a primitive from its box, which Kotlin reads
/// as one class: so do two Java methods, and Kotlin's `Int` and `Int?`.
pub fn is_same_parameter<'db>(
    ctx: &InferenceContext<'db>,
    index: usize,
    (a_method, a): (&ResolvedName<'db>, Type<'db>),
    (b_method, b): (&ResolvedName<'db>, Type<'db>),
) -> bool {
    let db = ctx.db;
    let unwrap_flexible = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Flexible { lower, .. } => *lower,
        _ => ty,
    };
    let a = unwrap_flexible(a);
    let b = unwrap_flexible(b);
    match (number_or_box(db, a), number_or_box(db, b)) {
        (Some(a_number), Some(b_number)) => {
            let boxes = |method| java_parameter_is_boxed(ctx, method, index);
            a_number == b_number
                && match (boxes(a_method), boxes(b_method)) {
                    (Some(a_boxed), Some(b_boxed)) => a_boxed == b_boxed,
                    _ => !matches!(
                        (a.nullability(db), b.nullability(db)),
                        (Nullability::NotNull, Nullability::Nullable)
                            | (Nullability::Nullable, Nullability::NotNull)
                    ),
                }
        }
        (None, None) => match (a.kind(db), b.kind(db)) {
            (TypeKind::Applied { base: a, .. }, TypeKind::Applied { base: b, .. }) => {
                vlie_declaration_types::same_mapped_type(db, ctx.view.target_platform(db), *a, *b)
            }
            _ => a.with_nullability_stripped(db) == b.with_nullability_stripped(db),
        },
        _ => false,
    }
}
