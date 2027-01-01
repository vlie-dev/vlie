// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A generic class a Kotlin type test or cast names without type arguments,
//! `e is Left`, which takes them from the type of the tested value: with
//! `interface Left<A> : Either<A, Nothing>` and an `Either<Int, String>`, the
//! test is one for a `Left<Int>` (SPC-0560).

use vlie_type_model::{InferTy, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The type `written` in a test or cast of a value of type `operand` with
/// the type arguments `operand` gives it, or `written` itself when it needs
/// none. An argument the operand's type doesn't fix is `*`.
pub fn complete<'db>(
    ctx: &InferenceContext<'db>,
    operand: &InferTy<'db>,
    written: Type<'db>,
) -> Type<'db> {
    let (InferTy::Resolved(operand), TypeKind::Applied { base, args, outer }) =
        (operand, written.kind(ctx.db))
    else {
        return written;
    };
    let count = vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).len();
    if vlie_inference_context::utils::is_java(ctx) || !args.is_empty() || count == 0 {
        return written;
    }
    let mut completed = vec![TypeArg::Star; count];
    let generic =
        vlie_inference_type_attribution::member_type_projection::identity_class_type(ctx, *base);
    let supertypes =
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, generic);
    let complete_from = |class: Type<'db>, completed: &mut [TypeArg<'db>]| {
        let TypeKind::Applied {
            base: known,
            args: known_args,
            ..
        } = class.kind(ctx.db)
        else {
            return;
        };
        let Some(inherited) = std::iter::once(&generic)
            .chain(supertypes.iter())
            .find_map(|ty| match ty.kind(ctx.db) {
                TypeKind::Applied { base, args, .. } if base == known => Some(args),
                _ => None,
            })
        else {
            return;
        };
        for (parameter, argument) in inherited.iter().zip(known_args.iter()) {
            if let TypeArg::Invariant(parameter) = parameter
                && let TypeKind::TypeParam { owner, index } = parameter.kind(ctx.db)
                && owner == base
                && let Some(slot) = completed.get_mut(usize::from(*index))
                && matches!(slot, TypeArg::Star)
            {
                *slot = argument.clone();
            }
        }
    };
    let classes = vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, *operand);
    for &class in &classes {
        complete_from(class, &mut completed);
    }
    // Sibling sealed subtypes can prove the same type argument through
    // their common generic supertype, including on an impossible branch.
    if completed.iter().any(|arg| matches!(arg, TypeArg::Star)) {
        for class in classes {
            for &ancestor in
                vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class)
                    .iter()
            {
                complete_from(ancestor, &mut completed);
            }
        }
    }
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: completed.into(),
            outer: *outer,
        },
        written.nullability(ctx.db),
    )
}
