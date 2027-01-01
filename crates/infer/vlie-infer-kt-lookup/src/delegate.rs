// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `delegate` in `vlie-infer-kt-lookup`.

use vlie_types::{Nullability, Type, TypeKind};

use vlie_infer_ctx::context::InferenceContext;
use vlie_ty_hierarchy::kotlin_nullability::holds_null;
use vlie_ty_subtype::SubtypeChecker;

use vlie_infer_ctx::state::{Candidate, OwnTypeParams};

/// Outcome of resolving one delegate-operator convention by name over a
/// receiver type. Also reused by [`super::convention`] for the `for`-loop
/// (`iterator`/`hasNext`/`next`) and destructuring (`componentN`) conventions,
/// which share the exact same receiver-scoped resolution shape.

/// The type parameters `own` of an extension on `formal` as a receiver of
/// type `receiver` alone solves them.
pub fn receiver_constraint<'db>(
    ctx: &InferenceContext<'db>,
    formal: Type<'db>,
    own: &OwnTypeParams<'db>,
    receiver: Type<'db>,
) -> crate::solve::Solution<'db> {
    crate::solve::solve(
        ctx,
        &crate::solve::Problem {
            call: None,
            owner: own.owner,
            declared_bounds: own.bounds.clone(),
            pairs: vec![(formal, receiver)],
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: vlie_infer_solver::CompletionMode::Kotlin(
                vlie_infer_solver::KotlinCompletionMode::Full,
            ),
            exceptions: Default::default(),
        },
    )
}

/// What a receiver of type `receiver` gives the type parameters of the
/// extension function `extension`, whose first parameter is its receiver.
/// `None` when it takes no such receiver.
pub fn receiver_solution<'db>(
    ctx: &InferenceContext<'db>,
    extension: &Candidate<'db>,
    receiver: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let formal = *extension.params.first()?;
    let solved = solve_receiver(ctx, formal, extension.type_params.as_ref(), receiver)?;
    Some(solved.into_iter().map(|(ty, _)| ty).collect())
}

/// What a receiver of type `receiver` gives each of the type parameters
/// `own` of an extension on `formal`, and whether the receiver says anything
/// about it. `None` when the extension takes no such receiver. A receiver of
/// a Java platform type `T!` is flexible, so it is taken where `T` is.
pub fn solve_receiver<'db>(
    ctx: &InferenceContext<'db>,
    formal: Type<'db>,
    own: Option<&OwnTypeParams<'db>>,
    receiver: Type<'db>,
) -> Option<Vec<(Type<'db>, bool)>> {
    // A type parameter's own bounds say whether it holds null, below.
    if receiver.nullability(ctx.db) == Nullability::Nullable
        && formal.nullability(ctx.db) == Nullability::NotNull
        && !matches!(formal.kind(ctx.db), TypeKind::TypeParam { .. })
    {
        return None;
    }
    let conforms = || {
        SubtypeChecker::with_rigid(
            ctx.db,
            ctx.view,
            vlie_infer_java_func::resolve::rigid_type_param_owners(ctx).clone(),
        )
        .with_flexible_platform()
        .is_subtype(receiver, formal)
    };
    let Some(own @ OwnTypeParams { owner, bounds, .. }) = own else {
        return conforms().then(Vec::new);
    };
    // Kotlin specification, "Overload resolution -> Call with an explicit
    // receiver": an extension applies only where the receiver's type is a
    // subtype of its receiver type. The solver bounds type variables only,
    // so a receiver type that names none of them, as `Box<Boolean>` in
    // `fun <R> Box<Boolean>.map()`, is checked here.
    if !formal.mentions_type_param_of(ctx.db, *owner) && !conforms() {
        return None;
    }
    let solution = receiver_constraint(ctx, formal, own, receiver);
    if solution.inconsistent {
        return None;
    }
    let solved = solution.types_or_error(ctx.db);
    let null = |ty: Type<'db>| {
        ty.nullability(ctx.db) == Nullability::Nullable || holds_null(ctx.db, ctx.view, ty)
    };
    // The solver leaves out null: `<T : Any>` can't be a `String?`.
    // Substitute the extension's solved type arguments into each declared bound
    // so sibling bounds like `<V, V1 : V>` on `Map<String, Any?>.getValue`
    // evaluate against `V`'s solved type (`Any?`) rather than an opaque
    // synthetic method type parameter.
    let fits = solved.iter().zip(bounds).all(|(&solved_ty, bounds)| {
        !null(solved_ty)
            || bounds.iter().all(|&b| {
                let b = vlie_infer_ctx::utils::substitute_type_params(ctx, *owner, b, &solved);
                b.has_error(ctx.db) || null(b)
            })
    });
    fits.then(|| solved.into_iter().zip(solution.informed).collect())
}
