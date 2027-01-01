// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recognizes intrinsic operator forms from the attributed operand shapes.

use vlie_hir_queries::{Expr, ExprId, UnaryOp};
use vlie_name_resolution::ConventionName;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The convention the Kotlin binary operator `op` calls, and whether its
/// left operand receives the call: `a + b` calls `a.plus(b)`, `a in b`
/// calls `b.contains(a)`. `None` for an operator with no convention call
/// whose result reaches the expression's type; a comparison reads only the
/// sign of `compareTo`, which kotlinc types without reading its return type.
use vlie_inference_context::utils::number;

pub use vlie_inference_context::utils::Receives;

/// Whether an indexed write is a plain assignment (`a[i] = v`) or a
/// write-back (`a[i] += v`, `a[i]++`) whose target was already typed as `get`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WriteKind {
    /// A plain `a[i] = v` assignment whose `set` owns the target's reports.
    Plain,
    /// A compound assignment or increment whose `get` already reported on the
    /// target, so `set` completes nested arguments without repeating reports.
    WriteBack,
}

/// The type of the Kotlin prefix `+` or `-` on the built-in operand `ty`:
/// `Int` for a `Byte` or a `Short`, as `kotlin.Byte.unaryMinus` declares,
/// and the operand's own type otherwise.
pub fn built_in_sign<'db>(ctx: &InferenceContext<'db>, ty: InferTy<'db>) -> InferTy<'db> {
    match number(ctx.db, &ty) {
        Some(PrimitiveType::Byte | PrimitiveType::Short) => {
            InferTy::Resolved(ctx.value_type(PrimitiveType::Int))
        }
        _ => ty,
    }
}

/// Raw FIR folds a sign on an unsuffixed integer literal into the literal
/// itself. Nested signs also fold while the operand remains such a literal.
pub fn folded_integer_sign<'db>(ctx: &InferenceContext<'db>, mut receiver: ExprId<'db>) -> bool {
    loop {
        match &ctx.bwsm.body.exprs[receiver] {
            Expr::Literal(literal) => {
                return matches!(literal.kind, vlie_hir_queries::LiteralKind::Int(_));
            }
            Expr::UnaryOp {
                expr: inner,
                op: UnaryOp::Plus | UnaryOp::Neg,
            } => receiver = *inner,
            _ => return false,
        }
    }
}

/// Whether `ty` is an unsigned integer class.
pub fn is_unsigned<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(ty) if vlie_type_views::kotlin_view::unsigned_name(db, *ty).is_some())
}

/// The convention that `expr_id`, a call as lowering writes a range and an
/// index expression with several indices, calls as an operator. `None` for a
/// call the source writes as one.
pub fn lowered_convention<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Option<ConventionName> {
    let Expr::Call { method_name, .. } = &ctx.bwsm.body.exprs[expr_id] else {
        return None;
    };
    let syntax = (*ctx.bwsm.source_map.expr_source(expr_id)?).as_ref()?;
    matches!(
        syntax.kind(),
        SyntaxKind::KT_RANGE_EXPR | SyntaxKind::KT_INDEX_EXPR
    )
    .then(|| ConventionName::from_name(method_name))
    .flatten()
}

/// Record intrinsic signature.
pub fn record_intrinsic_signature<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    params: Box<[Type<'db>]>,
    result: Type<'db>,
) {
    let signature = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: None,
            params,
            ret: result,
            suspend: false,
        },
        vlie_type_model::Nullability::Unknown,
    );
    ctx.intrinsic_signatures.insert(expr, signature);
}

/// The convention the Kotlin prefix operator `op` calls on its operand.
pub fn unary_convention(op: UnaryOp) -> Option<ConventionName> {
    match op {
        UnaryOp::Plus => Some(ConventionName::UnaryPlus),
        UnaryOp::Neg => Some(ConventionName::UnaryMinus),
        UnaryOp::Not => Some(ConventionName::Not),
        UnaryOp::BitNot => None,
    }
}
