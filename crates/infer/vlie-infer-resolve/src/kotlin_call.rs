// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Slice of `kotlin_call` in `vlie-infer-resolve`.

use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{Type, TypeArg, TypeKind};

use vlie_infer_ctx::context::InferenceContext;

use vlie_infer_ctx::state::Candidate;

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.

/// Whether a Kotlin call through a receiver may recover through a declaration
/// that does not take its arguments after the applicable candidates run out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ArityFallback {
    /// Use the nearest declaration for recovery.
    Allowed,
    /// Continue the applicable-candidate search without recovery.
    Refused,
    /// As [`Self::Refused`], and pass over declarations of low priority, for
    /// which a farther level is asked first.
    OrdinaryOnly,
}

/// One class a receiver has members of.
pub struct MemberRoot<'a, 'db> {
    pub tid: TypeId<'db>,
    pub args: &'a [TypeArg<'db>],
    /// The receiver as the call reads it.
    pub written: Option<Type<'db>>,
    /// The class's supertypes, breadth first.
    pub supers: smallvec::SmallVec<[Type<'db>; 8]>,
}

/// One method of a Kotlin call through a receiver, as a member of the
/// receiver's type, with the enclosing type the supertype clause that
/// reaches its declaring class gives, which a result naming an enclosing
/// class's type parameter reads.
pub struct ReceiverMember<'db> {
    pub candidate: Candidate<'db>,
    pub outer: Option<Type<'db>>,
}

/// The value parameters of a Kotlin library function, excluding its receiver.
pub fn classpath_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Vec<vlie_def::KotlinValueParam>> {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return None;
    };
    ctx.type_decl(owner)
        .member_kotlin_value_params(ctx.db, member_index)
}

/// Explicit type arguments restrict Kotlin function candidates before
/// argument attribution as well as during overload selection.
pub fn explicit_type_arg_count_fits(candidate: &Candidate<'_>, count: usize) -> bool {
    count == 0
        || candidate
            .type_params
            .as_ref()
            .is_some_and(|own| own.names.len() == count)
}

/// Whether the call selects a member through a supertype scope.
pub fn is_super_call<'db>(ctx: &InferenceContext<'db>, expr: vlie_hir::ExprId<'db>) -> bool {
    matches!(&ctx.bwsm.body.exprs[expr], vlie_hir::Expr::Call { receiver: Some(receiver), .. }
        if matches!(ctx.bwsm.body.exprs[*receiver], vlie_hir::Expr::Super { .. }))
}

/// Whether the Java method `method` declares its parameter at `index` with a
/// class or a type variable, and not with a primitive. `None` for a method
/// that isn't Java's.
pub fn java_parameter_is_boxed<'db>(
    ctx: &InferenceContext<'db>,
    method: &ResolvedName<'db>,
    index: usize,
) -> Option<bool> {
    let ResolvedName::Member {
        owner,
        member_index,
    } = *method
    else {
        return None;
    };
    if !vlie_infer_ctx::utils::owner_is_java(ctx, owner) {
        return None;
    }
    let signature = vlie_ty_members::member_parameters::declared_signature(
        ctx.db,
        ctx.view,
        owner,
        member_index,
    )?;
    let declared = signature.params.get(index)?;
    Some(!matches!(declared, vlie_def::TypeRef::Primitive(_)))
}

/// The primitive whose values `ty` holds, boxed or not.
pub fn number_or_box<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
) -> Option<vlie_types::PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(primitive) => Some(*primitive),
        TypeKind::Applied { base, .. } => {
            vlie_ty_base::kotlin_view::kotlin_primitive_class(db, *base)
                .or_else(|| vlie_ty_subtype::castability::boxed_primitive_of(db, *base))
        }
        _ => None,
    }
}

/// The parameterized supertype of `sub` whose base is `class`, if any.
pub fn supertype_of<'db>(
    ctx: &InferenceContext<'db>,
    sub: Type<'db>,
    class: TypeId<'db>,
) -> Option<Type<'db>> {
    vlie_ty_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, sub)
        .iter()
        .copied()
        .find(|ty| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == class))
}
