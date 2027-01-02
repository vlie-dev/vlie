// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's untyped integer constants: which expressions are one, and the
//! integer literal type each brings to a call's argument or an initializer.

use rustc_hash::FxHashSet;
use vlie_hir_queries::{BinaryOp, Expr, ExprId, LiteralKind, UnaryOp};
use vlie_salsa::WellKnownType;
use vlie_type_model::{InferTy, IntegerConstant, Nullability, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::{InferenceContext, LambdaValueExits};
use vlie_type_relations::subtype_checker::integer_literal::common_constant;

/// The functions of `kotlin.Int` that, called on an untyped constant with
/// untyped constants, give another one.
const CONSTANT_FUNCTIONS: [&str; 14] = [
    "plus",
    "minus",
    "times",
    "div",
    "rem",
    "and",
    "or",
    "xor",
    "shl",
    "shr",
    "ushr",
    "unaryPlus",
    "unaryMinus",
    "inv",
];

/// The type of the Kotlin integer literal `value`: untyped while an `Int`
/// holds it, and `Long` past that.
pub fn literal_type<'db>(ctx: &InferenceContext<'db>, value: i64) -> InferTy<'db> {
    if vlie_inference_context::utils::is_java(ctx) || i32::try_from(value).is_ok() {
        InferTy::IntLiteral
    } else {
        InferTy::Resolved(ctx.value_type(PrimitiveType::Long))
    }
}

/// The type of `-operand` where `operand` is the literal `2147483648`, whose
/// negation an `Int` holds though the literal is a `Long`.
pub fn negated_minimum<'db>(
    ctx: &InferenceContext<'db>,
    operand: ExprId<'db>,
) -> Option<InferTy<'db>> {
    matches!(
        &ctx.bwsm.body.exprs[operand],
        Expr::Literal(l) if matches!(l.kind, LiteralKind::Int(v) if v == -i64::from(i32::MIN))
    )
    .then_some(InferTy::IntLiteral)
}

/// Whether the call of `name` on `receiver` with `args` is an operator on
/// untyped constants, whose result is one too.
pub fn is_constant_call<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Option<ExprId<'db>>,
    name: &str,
    args: &[ExprId<'db>],
) -> bool {
    let untyped = |e: ExprId<'db>| matches!(ctx.expr_ty(e), InferTy::IntLiteral);
    !vlie_inference_context::utils::is_java(ctx)
        && CONSTANT_FUNCTIONS.contains(&name)
        && receiver.is_some_and(untyped)
        && args.len() <= 1
        && args.iter().all(|a| untyped(*a))
}

/// The integer literal type of `constant`.
fn literal<'db>(ctx: &InferenceContext<'db>, constant: IntegerConstant) -> InferTy<'db> {
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::IntegerLiteral(constant),
        Nullability::NotNull,
    ))
}

/// What the Kotlin expression `expr` brings to the parameter or variable it
/// is given to: its integer literal type where it is an untyped constant, or
/// a branching expression that gives only those, and its own type otherwise.
pub fn given_type<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> InferTy<'db> {
    let ty = ctx.expr_ty(expr);
    if vlie_inference_context::utils::is_java(ctx) {
        return ty;
    }
    let constant = match &ty {
        InferTy::IntLiteral => Some(IntegerConstant {
            value: constant(ctx, expr),
            unsigned: false,
        }),
        InferTy::Resolved(t)
            if t.nullability(ctx.db) != Nullability::Nullable
                && t.is_bare(ctx.db, WellKnownType::KotlinUInt) =>
        {
            unsigned_constant(ctx, expr)
        }
        _ => None,
    };
    constant.map_or(ty, |constant| literal(ctx, constant))
}

/// A callback first attributed with common overload inputs has no expected
/// result. Keep its untyped constant exits available when testing each
/// candidate's numeric result type. Other typed expression exits must
/// already fit the target, and no explicitly typed `fun` is converted.
pub fn contextual_lambda_type<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    formal: Type<'db>,
    actual: Type<'db>,
) -> Option<Type<'db>> {
    let exits = ctx.lambda_value_exits.get(&lambda)?;
    contextual_lambda_adaptation(ctx, lambda, formal, actual, exits).map(|adaptation| adaptation.ty)
}

struct LambdaAdaptation<'db> {
    ty: Type<'db>,
    target: Type<'db>,
    literal_exits: Vec<ExprId<'db>>,
    branch_types: Vec<(ExprId<'db>, Type<'db>)>,
}

/// The adapted callback and the expression updates its selection commits.
fn contextual_lambda_adaptation<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    formal: Type<'db>,
    actual: Type<'db>,
    exits: &LambdaValueExits<'db>,
) -> Option<LambdaAdaptation<'db>> {
    use vlie_type_relations::subtype_checker::integer_literal::is_integer_type;

    let target = crate::qualified_call_candidates::callback_return_type(ctx, formal)?;
    let TypeKind::Function {
        receiver,
        params,
        ret,
        suspend,
    } = actual.kind(ctx.db)
    else {
        return None;
    };
    // Nullable numeric callback results can still contain an untyped
    // integer exit. Classify their underlying numeric type, then check each
    // exit against the full target, including its nullability.
    let numeric = |ty: Type<'db>| {
        let bare = ty.with_top_nullability(ctx.db, Nullability::NotNull);
        is_integer_type(ctx.db, bare, false) || is_integer_type(ctx.db, bare, true)
    };
    if exits.frame_target.is_some()
        || *ret == target
        || ctx.bwsm.is_function_expression(lambda)
        || !numeric(target)
        || !(numeric(*ret) || matches!(ret.kind(ctx.db), TypeKind::IntegerLiteral(_)))
    {
        return None;
    }
    let mut literal_exits = Vec::new();
    let mut branch_types = Vec::new();
    let mut checker = vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view);
    let mut work: Vec<_> = exits.returns.iter().chain(&exits.tails).copied().collect();
    let mut visited = FxHashSet::default();
    while let Some(exit) = work.pop() {
        if !visited.insert(exit) {
            continue;
        }
        let ty =
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, &given_type(ctx, exit));
        let is_literal = matches!(ty.kind(ctx.db), TypeKind::IntegerLiteral(_));
        if is_literal {
            literal_exits.push(exit);
        }
        // Normal exit facts include the joined branch and its leaves. The
        // join can have the default integer type even when each leaf fits
        // the candidate. Check the leaves and publish the joined type only
        // after every exit has accepted the target.
        let before = work.len();
        if crate::branches::push_results(ctx, exit, true, &mut work) && work.len() > before {
            if !is_literal && numeric(ty) {
                branch_types.push((
                    exit,
                    target.with_top_nullability(ctx.db, ty.nullability(ctx.db)),
                ));
            }
            continue;
        }
        if !checker.is_subtype(ty, target) {
            return None;
        }
    }
    if literal_exits.is_empty() {
        return None;
    }
    let result = target.with_top_nullability(ctx.db, ret.nullability(ctx.db));
    let adapted = Type::new(
        ctx.db,
        TypeKind::Function {
            receiver: *receiver,
            params: params.clone(),
            ret: result,
            suspend: *suspend,
        },
        actual.nullability(ctx.db),
    );
    Some(LambdaAdaptation {
        ty: adapted,
        target,
        literal_exits,
        branch_types,
    })
}

/// Publish the selected numeric callback's result and literal contexts,
/// including the enclosing block type. Candidate probes never mutate these
/// facts; the selected invocation alone supplies the final result target.
pub(crate) fn finish_contextual_lambda<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    formal: Type<'db>,
) {
    let InferTy::Resolved(actual) = ctx.expr_ty(lambda) else {
        return;
    };
    let Some(exits) = ctx.lambda_value_exits.get(&lambda) else {
        return;
    };
    let Some(adaptation) = contextual_lambda_adaptation(ctx, lambda, formal, actual, exits) else {
        return;
    };
    let literal_target = adaptation
        .target
        .with_top_nullability(ctx.db, Nullability::NotNull);
    for (branch, ty) in adaptation.branch_types {
        ctx.in_progress.record_expr(branch, InferTy::Resolved(ty));
    }
    for exit in adaptation.literal_exits {
        ctx.in_progress
            .contextual_integer_types
            .insert(exit, literal_target);
        ctx.in_progress
            .record_expr(exit, InferTy::Resolved(literal_target));
    }
    if let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] {
        let mut tail = body;
        let mut blocks = Vec::new();
        while let Expr::Block {
            tail: Some(next), ..
        } = ctx.bwsm.body.exprs[tail]
        {
            blocks.push(tail);
            tail = next;
        }
        // A block has the value of its normal tail. The callable's result
        // also joins explicit returns, which can differ in nullability or
        // leave the normal tail itself diverging.
        let tail_ty = ctx.expr_ty(tail);
        for block in blocks {
            ctx.in_progress.record_expr(block, tail_ty.clone());
        }
    }
    ctx.lambda_targets.insert(lambda, adaptation.target);
    ctx.in_progress
        .record_expr(lambda, InferTy::Resolved(adaptation.ty));
}

/// Preserve the concrete numeric context for editor transformations that
/// move a constant out of it. The walk still uses the untyped constant for
/// overload selection and the standalone expression type remains unchanged.
pub fn record_contextual_type<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) {
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let Some(ty) = ctx.in_progress.expr_tys.get(expr) else {
        return;
    };
    if !ctx.in_progress.contextual_integer_types.is_empty() {
        ctx.in_progress.contextual_integer_types.remove(&expr);
    }
    if !matches!(ty, InferTy::IntLiteral)
        && !matches!(ty, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::IntegerLiteral(_)) || t.is_bare(ctx.db, WellKnownType::KotlinUInt))
    {
        return;
    }
    let vlie_inference_context::context::Expected::Type(InferTy::Resolved(target)) = ctx.expected()
    else {
        return;
    };
    let target = target.with_top_nullability(ctx.db, Nullability::NotNull);
    if !vlie_type_relations::subtype_checker::integer_literal::is_integer_type(
        ctx.db, target, false,
    ) && !vlie_type_relations::subtype_checker::integer_literal::is_integer_type(
        ctx.db, target, true,
    ) {
        return;
    }
    let InferTy::Resolved(given) = given_type(ctx, expr) else {
        return;
    };
    let TypeKind::IntegerLiteral(constant) = given.kind(ctx.db) else {
        return;
    };
    if target
        != vlie_type_relations::subtype_checker::integer_literal::default_type(
            ctx.db, ctx.view, *constant,
        )
        && vlie_type_relations::SubtypeChecker::new(ctx.db, ctx.view).is_subtype(given, target)
    {
        ctx.in_progress
            .contextual_integer_types
            .insert(expr, target);
    }
}

/// The type the operand `ty` of a Kotlin branching expression has beside
/// another: an integer literal type for an untyped constant.
pub fn operand_type<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> Option<Type<'db>> {
    let ty = match ty {
        InferTy::IntLiteral => &literal(
            ctx,
            IntegerConstant {
                value: None,
                unsigned: false,
            },
        ),
        ty => ty,
    };
    match ty {
        InferTy::Resolved(t) => Some(*t),
        _ => None,
    }
}

/// The untyped constant the expression `expr` of type `UInt` is: a literal
/// with the suffix `u`, a branching expression that gives only those, or an
/// operator on them, whose result has no value. `None` where `expr` reads
/// anything that has a type of its own.
pub(crate) fn unsigned_constant<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<IntegerConstant> {
    let (constant, nullable) = unsigned_evidence(ctx, expr)?;
    (!nullable).then_some(constant)
}

/// A nullable unsigned constant branch keeps its default width unless the
/// enclosing numeric context accepts both its constants and its null value.
/// A typed value among its branches leaves the ordinary type join in charge.
pub fn unsigned_nullable_branch_type<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    joined: Type<'db>,
) -> Option<Type<'db>> {
    use vlie_type_relations::subtype_checker::integer_literal::{
        accepts_constant, default_type, is_integer_type,
    };

    if joined.nullability(ctx.db) != Nullability::Nullable
        || joined.is_bare(ctx.db, WellKnownType::KotlinUInt)
        || !is_integer_type(
            ctx.db,
            joined.with_top_nullability(ctx.db, Nullability::NotNull),
            true,
        )
    {
        return None;
    }
    let InferTy::Resolved(target) = ctx.current_expected()? else {
        return None;
    };
    let bare_target = target.with_top_nullability(ctx.db, Nullability::NotNull);
    if !is_integer_type(ctx.db, bare_target, true) {
        return None;
    }
    let (constant, nullable) = unsigned_evidence(ctx, expr)?;
    if !nullable {
        return None;
    }
    let width = if Nullability::Nullable.is_subtype_of(target.nullability(ctx.db))
        && accepts_constant(ctx.db, bare_target, constant)
    {
        *target
    } else {
        default_type(ctx.db, ctx.view, constant)
    };
    Some(width.or_null(ctx.db))
}

fn unsigned_evidence<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<(IntegerConstant, bool)> {
    let mut found: Option<IntegerConstant> = None;
    let mut nullable = false;
    let mut work = vec![(expr, true)];
    let mut children = Vec::new();
    while let Some((e, valued)) = work.pop() {
        if let InferTy::Resolved(ty) = ctx.expr_ty(e) {
            if ty.is_nothing(ctx.db) {
                continue;
            }
            if ty.is_nullable_nothing(ctx.db) {
                if !valued {
                    return None;
                }
                nullable = true;
                continue;
            }
        }
        match &ctx.bwsm.body.exprs[e] {
            Expr::Literal(l) if let LiteralKind::UInt(value) = l.kind => {
                let value = i64::from(u32::try_from(value).ok()?);
                let constant = IntegerConstant {
                    value: valued.then_some(value),
                    unsigned: true,
                };
                found = match found {
                    None => Some(constant),
                    Some(other) => common_constant(other, constant),
                };
            }
            Expr::BinaryOp {
                lhs,
                rhs,
                op: BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod,
            } => work.extend([(*lhs, false), (*rhs, false)]),
            Expr::Call {
                receiver: Some(receiver),
                method_name,
                args,
                ..
            } => {
                match (method_name.as_str(), &**args) {
                    ("inv", []) => {}
                    ("plus" | "minus" | "times" | "div" | "rem" | "and" | "or" | "xor", [arg]) => {
                        work.push((*arg, false));
                    }
                    ("shl" | "shr", [arg]) if matches!(ctx.expr_ty(*arg), InferTy::IntLiteral) => {}
                    _ => return None,
                }
                work.push((*receiver, false));
            }
            _ => {
                // Visit each intermediate result before its children: a
                // bottom-typed try or block contributes no value, even if
                // its descendants have recorded numeric types.
                if !crate::branches::push_results(ctx, e, true, &mut children) {
                    return None;
                }
                work.extend(children.drain(..).map(|child| (child, valued)));
            }
        }
    }
    Some((found?, nullable))
}

/// The value of the untyped constant `expr`: a literal with its signs, or
/// the one that stands for every result of a branching expression. `None`
/// for the result of an operator, which has no value of its own here.
pub fn constant<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<i64> {
    let body = &ctx.bwsm.body;
    let mut found: Option<IntegerConstant> = None;
    let mut work = vec![(expr, 1_i64)];
    while let Some((e, sign)) = work.pop() {
        match &body.exprs[e] {
            Expr::Literal(literal) if let LiteralKind::Int(value) = literal.kind => {
                let value = i32::try_from(value.checked_mul(sign)?).ok()?;
                let constant = IntegerConstant {
                    value: Some(i64::from(value)),
                    unsigned: false,
                };
                found = match found {
                    None => Some(constant),
                    Some(other) => common_constant(other, constant),
                };
            }
            Expr::UnaryOp { op, expr } => match op {
                UnaryOp::Neg => work.push((*expr, -sign)),
                UnaryOp::Plus => work.push((*expr, sign)),
                UnaryOp::Not | UnaryOp::BitNot => return None,
            },
            Expr::Annotated { expr, .. } => work.push((*expr, sign)),
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => work.extend([(*then_branch, sign), (*else_branch, sign)]),
            Expr::Block {
                tail: Some(tail), ..
            } => work.push((*tail, sign)),
            Expr::Match { arms, .. } => work.extend(arms.iter().map(|arm| (arm.body, sign))),
            Expr::Try { body, catches, .. } => {
                work.push((*body, sign));
                work.extend(catches.iter().map(|c| (c.body, sign)));
            }
            Expr::Elvis { expr, fallback } => work.extend([(*expr, sign), (*fallback, sign)]),
            // A branch that ends in a jump gives no value.
            _ if !matches!(ctx.expr_ty(e), InferTy::IntLiteral) => {}
            _ => return None,
        }
    }
    found?.value
}
