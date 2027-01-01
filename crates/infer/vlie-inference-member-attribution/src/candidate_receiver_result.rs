// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Computes the receiver type retained in a selected candidate result.

use vlie_salsa::TypeId;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The receiver of a call through an expression or a type, as the class
/// whose member is looked up sees it.
use vlie_inference_context::state::Receiver;
use vlie_inference_receiver_lookup::candidate_signatures::owner_arguments;

/// The result type of a method of `owner` declared `declared`, called
/// through `receiver`: the class's type variables take the receiver's
/// arguments, a wildcard one projected upward, so `EnumSet<?>.iterator()` is
/// an `Iterator<Enum<?>>`. A bare self-bounded type variable whose argument
/// is `?` stands for the receiver itself, so AssertJ's `SELF`-returning
/// methods keep a chain on the receiver's own class.
pub fn receiver_result<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    declared: Type<'db>,
    receiver: Receiver<'db>,
) -> Type<'db> {
    let Some(args) = owner_arguments(ctx, owner, receiver.ty) else {
        return declared;
    };
    if let TypeKind::TypeParam {
        owner: ret_owner,
        index,
    } = declared.kind(ctx.db)
        && *ret_owner == owner
        && matches!(args.get(usize::from(*index)), Some(TypeArg::Star))
        && vlie_inference_context::utils::is_self_bounded_type_param(ctx, owner, *index)
    {
        return Type::new(
            ctx.db,
            receiver.whole.kind(ctx.db).clone(),
            Nullability::NotNull,
        );
    }
    let solved = crate::member_access_and_type_resolution::type_args_as_solved(ctx, owner, &args);
    let projected = crate::member_access_and_type_resolution::project_wildcard_args(
        ctx, owner, declared, &args,
    );
    vlie_inference_context::utils::substitute_type_params(ctx, owner, projected, &solved)
}
