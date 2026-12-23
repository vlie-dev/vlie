// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir::{BinaryOp, Expr, ExprId, MatchArm, Pat, PatId, Stmt, StmtId};
use vlie_types::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::refinements::{NarrowTarget, Narrowing, extract_narrowings};
use crate::subtype_checker::SubtypeChecker;

use super::drive::{PostStep, Step, push_post, sched_child, sched_child_with_expected};
use super::expr::{infer_expr, literal_int_value, narrow_int_literal_fits};

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
type Narrowings<'db> = Vec<(NarrowTarget<'db>, Narrowing<'db>)>;

fn narrowings_of<'db>(
    ctx: &InferenceContext<'db>,
    condition: ExprId<'db>,
) -> (Narrowings<'db>, Narrowings<'db>) {
    let checked = |e: ExprId<'db>| {
        ctx.in_progress
            .type_ref_resolutions
            .get(&vlie_hir::TypeRefSource::TypeCheck { expr: e })
            .copied()
    };
    extract_narrowings(ctx, condition, &checked)
}

/// The narrowings a Kotlin `when` entry's condition `pat` makes where it
/// holds and where it doesn't. Each condition is a test of `scrutinee`, or
/// stands alone in a `when` with no subject.
fn arm_narrowings<'db>(
    ctx: &InferenceContext<'db>,
    scrutinee: ExprId<'db>,
    pat: PatId<'db>,
) -> (Narrowings<'db>, Narrowings<'db>) {
    let body = &ctx.bwsm.body;
    let target = super::resolve_narrow_target(ctx, scrutinee);
    let about = |fact: Option<Narrowing<'db>>| -> Narrowings<'db> {
        target.clone().zip(fact).into_iter().collect()
    };
    let of_condition = |pat: PatId<'db>| match &body.pats[pat] {
        Pat::TypeTest {
            type_ref, negated, ..
        } => {
            let ty = super::resolve::resolve_type_ref_in_body_scope(
                ctx,
                type_ref,
                ctx.pat_position(pat),
            );
            let is = about(Some(Narrowing::IsType(ty)));
            let is_not = about(Some(Narrowing::IsNotType(ty)));
            if *negated { (is_not, is) } else { (is, is_not) }
        }
        Pat::Literal(condition) if is_synthetic(ctx, scrutinee) && target.is_none() => {
            narrowings_of(ctx, *condition)
        }
        Pat::Literal(value) => match &body.exprs[*value] {
            Expr::Literal(literal) if matches!(literal.kind, vlie_hir::LiteralKind::Null) => (
                about(Some(Narrowing::Null)),
                about(Some(Narrowing::NotNull)),
            ),
            Expr::Literal(_) => (about(Some(Narrowing::NotNull)), Vec::new()),
            Expr::WhenIn { .. } => (Vec::new(), Vec::new()),
            // A value that equals one of a non-null type is no `null`.
            _ => {
                let non_null = matches!(
                    ctx.expr_ty(*value),
                    InferTy::Resolved(ty)
                        if !ty.has_error(ctx.db) && ty.nullability(ctx.db) == Nullability::NotNull
                );
                (about(non_null.then_some(Narrowing::NotNull)), Vec::new())
            }
        },
        _ => (Vec::new(), Vec::new()),
    };
    let Pat::Or(conditions) = &body.pats[pat] else {
        return of_condition(pat);
    };
    // Any of several conditions can be the one that holds, which proves only
    // what each does, that the subject is no `null`. Where none holds, each
    // failed.
    let mut fails = Vec::new();
    let mut non_null = true;
    for &condition in conditions {
        let (holds, failed) = of_condition(condition);
        non_null &= holds.iter().any(|(_, fact)| match fact {
            Narrowing::NotNull => true,
            Narrowing::IsType(ty) => ty.nullability(ctx.db) == Nullability::NotNull,
            _ => false,
        });
        fails.extend(failed);
    }
    (about(non_null.then_some(Narrowing::NotNull)), fails)
}

// ── Binary operations ────────────────────────────────────────────────────

/// Whether `op` types its right operand under its left operand's narrowings.
///
/// `&&` / `||` short-circuit: the right operand is evaluated only when the
/// left has a known truth value, so the left's narrowings hold while typing
/// the right (`x is T && x.f()`, `x == null || x.f()`). The walk is staged so
/// the left is fully evaluated first, then its positive (`&&`) or negative
/// (`||`) narrowings apply for the right operand, then the two paths join.
/// This mirrors `schedule_if`'s condition handling and is what makes smart
/// casts flow into the second operand. The non-short-circuiting `&`/`|`
/// evaluate both operands unconditionally, so the left's narrowings hold for
/// the right there too — they take the same staged walk.
pub(super) fn narrows_rhs(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::And | BinaryOp::Or | BinaryOp::BitAnd | BinaryOp::BitOr
    )
}

/// A binary operation's step after `eval_one` scheduled it: with both
/// operands typed, combine them; for an operator that [`narrows_rhs`], with
/// the left typed, apply its narrowings and schedule the right.
pub(super) fn post_binary_op<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
    op: BinaryOp,
) {
    if narrows_rhs(op) {
        let lhs_ty = ctx.expr_ty(lhs);
        let (pos, neg) = narrowings_of(ctx, lhs);
        let narrowings = if matches!(op, BinaryOp::And | BinaryOp::BitAnd) {
            pos
        } else {
            neg
        };
        ctx.refinements.save_top();
        for (b, n) in &narrowings {
            ctx.refinements.narrow_target(b.clone(), n.clone());
        }
        push_post(
            stack,
            PostStep::NarrowingAfterRhs {
                expr: expr_id,
                rhs,
                op,
                lhs_ty,
            },
        );
        // An operator's operands are not poly contexts (JLS §15.12).
        super::drive::sched_operand(stack, rhs, is_java(ctx));
        return;
    }
    let lhs_ty = ctx.expr_ty(lhs);
    let rhs_ty = ctx.expr_ty(rhs);
    // K12005: arithmetic (`+ - * / %`) and comparison (`< > <= >=`) operators
    // desugar to a member call on the left operand, so a nullable left
    // operand is an unsafe operator call. `==`/`!=` (null-safe `equals`) and
    // the bitwise/`in` infix forms are excluded.
    if let Some(convention) = super::operator_call::left_receiver_convention(op) {
        check_unsafe_operator(ctx, expr_id, convention, lhs, &lhs_ty);
    }
    if !is_java(ctx)
        && let Some(ty) = kotlin_operator_call(ctx, expr_id, lhs, rhs, op)
    {
        ctx.in_progress.record_expr(expr_id, ty);
        return;
    }
    let ty = binary_op_combine(ctx, expr_id, lhs_ty, rhs_ty, op);
    ctx.in_progress.record_expr(expr_id, ty);
}

/// The type of the Kotlin binary operator `expr_id` as the convention call
/// it stands for, `None` when the operator keeps its own typing. `in` and
/// `!in` are `Boolean` whatever `contains` returns, because the operator
/// requires it to return `Boolean`.
fn kotlin_operator_call<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
    op: BinaryOp,
) -> Option<InferTy<'db>> {
    use super::operator_call::Receives;
    let (convention, receives) = super::operator_call::binary_convention(op)?;
    let (receiver, arg) = match receives {
        Receives::Left => (lhs, rhs),
        Receives::Right => (rhs, lhs),
    };
    let ty = super::operator_call::infer_operator_call(ctx, expr_id, receiver, convention, &[arg])?;
    Some(match receives {
        Receives::Left => ty,
        Receives::Right => InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean)),
    })
}

/// An operator that [`narrows_rhs`], once its right operand is typed: drop
/// the left operand's narrowings and combine.
pub(super) fn post_narrowing_rhs<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    rhs: ExprId<'db>,
    op: BinaryOp,
    lhs_ty: InferTy<'db>,
) {
    let rhs_ty = ctx.expr_ty(rhs);
    ctx.refinements.join_saved();
    let ty = binary_op_combine(ctx, expr_id, lhs_ty, rhs_ty, op);
    ctx.in_progress.record_expr(expr_id, ty);
}

/// Combine the two operand types of a binary operation into the result type,
/// emitting the incomparability finding for `==`/`!=` on the way.
pub(super) fn binary_op_combine<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs_ty: InferTy<'db>,
    rhs_ty: InferTy<'db>,
    op: BinaryOp,
) -> InferTy<'db> {
    if is_java(ctx)
        && let Some(ty) = java_binary_type(ctx, expr_id, &lhs_ty, &rhs_ty, op)
    {
        return ty;
    }
    match op {
        // JLS §15.23/§15.24: `&&` and `||` require boolean operands and are
        // always of type `boolean`, whatever the operands turned out to be.
        BinaryOp::And | BinaryOp::Or => {
            InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean))
        }
        BinaryOp::BitAnd | BinaryOp::BitOr => {
            // Single-`&`/`|` is the boolean-logical operator on boolean
            // operands (JLS §15.22.2) and the bitwise integer operator on
            // integral ones, where the result is their promoted numeric type
            // (§15.22.1) exactly as for `Add`/`Sub` below.
            //
            // Which of the two rules applies is a function of the operand
            // types, so an operand that did not resolve leaves the result
            // genuinely unknown: keep it `Error` rather than guessing
            // `boolean` (invariant 1 — a missing fact must not become a wrong
            // fact). Guessing typed lombok's
            // `ClassFileConstants.AccInterface | ClassFileConstants.AccEnum`
            // as `boolean` with `org.eclipse.jdt` off the classpath, and every
            // consumer of that expression then saw a confident wrong type.
            // A non-integral mix that *did* resolve still keeps `boolean`.
            if let Some(err) = error_operand(ctx.db, &lhs_ty, &rhs_ty) {
                err
            } else if is_integral_operand(ctx.db, &lhs_ty) && is_integral_operand(ctx.db, &rhs_ty) {
                java_numeric_type(ctx.db, lhs_ty, &rhs_ty)
            } else {
                InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean))
            }
        }
        BinaryOp::Eq | BinaryOp::Ne => {
            check_incomparable(ctx, expr_id, &lhs_ty, &rhs_ty);
            check_incompatible_enum_comparison(ctx, expr_id, &lhs_ty, &rhs_ty);
            InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean))
        }
        BinaryOp::Lt
        | BinaryOp::Gt
        | BinaryOp::Le
        | BinaryOp::Ge
        | BinaryOp::In
        | BinaryOp::NotIn => InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean)),
        BinaryOp::Add
            if matches!(ctx.fim().language, vlie_common::Language::Java)
                && (is_java_string(ctx.db, &lhs_ty) || is_java_string(ctx.db, &rhs_ty)) =>
        {
            // JLS §15.18.1: if *either* operand of `+` is a `String`, the
            // operator is string concatenation and the result is `String`.
            // `numeric_lub` below falls back to the left operand's type for
            // any non-primitive pair, which happened to be right for
            // `"x" + n` and wrong for `n + "x"` — the latter typed as `long`,
            // so `String s = n + ".9";` reported J08001.
            //
            // Take whichever operand *is* the `String` rather than minting a
            // fresh `java.lang.String`: the operand carries the nullability the
            // rest of inference already agreed on for it (a platform `String!`
            // read out of bytecode, say), and replacing that with a synthetic
            // non-null id silently changed every platform-coercion verdict
            // downstream of a concatenation.
            if is_java_string(ctx.db, &lhs_ty) {
                lhs_ty
            } else {
                rhs_ty
            }
        }
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
            if is_java(ctx) {
                java_numeric_type(ctx.db, lhs_ty, &rhs_ty)
            } else {
                super::operator_call::built_in_arithmetic(ctx.db, lhs_ty, rhs_ty, op)
            }
        }
        // JLS §15.22: `^` reads both operands; integral operands undergo
        // binary numeric promotion (§15.22.1) and boolean operands yield
        // `boolean` (§15.22.2).
        BinaryOp::Xor => {
            if let Some(err) = error_operand(ctx.db, &lhs_ty, &rhs_ty) {
                err
            } else if is_java(ctx)
                && is_integral_operand(ctx.db, &lhs_ty)
                && is_integral_operand(ctx.db, &rhs_ty)
            {
                java_numeric_type(ctx.db, lhs_ty, &rhs_ty)
            } else if is_java(ctx)
                && unboxed_primitive_infer(ctx.db, &lhs_ty) == Some(PrimitiveType::Boolean)
                && unboxed_primitive_infer(ctx.db, &rhs_ty) == Some(PrimitiveType::Boolean)
            {
                InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean))
            } else {
                lhs_ty
            }
        }
        // JLS §15.19: a shift's result type is the unary numeric promotion of
        // the *left* operand alone — the right operand's type never reaches it.
        BinaryOp::Shl | BinaryOp::Shr | BinaryOp::UShr => {
            if is_java(ctx) {
                java_unary_numeric_promotion(ctx.db, lhs_ty)
            } else {
                lhs_ty
            }
        }
    }
}

/// J08005: flag `==`/`!=` between two reference types that can never share a
/// value. Sound-but-conservative: fires only when **both** operands are
/// class-kind (not interfaces) and neither is a subtype of the other — under
/// Java's single inheritance no type can extend two unrelated classes, so no
/// value can be both. Interfaces are excluded (a class could implement two
/// unrelated interfaces), as are `Error`/inference-var operands. Result stays
/// `boolean`, so the comparison is fully recoverable.
fn check_incomparable<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs: &InferTy<'db>,
    rhs: &InferTy<'db>,
) {
    // Kotlin `==` desugars to `.equals`, which is defined on every type — only
    // Java's reference `==` has the incomparability rule.
    if !matches!(ctx.fim().language, vlie_common::Language::Java) {
        return;
    }
    let (InferTy::Resolved(a), InferTy::Resolved(b)) = (lhs, rhs) else {
        return;
    };
    let (a, b) = (*a, *b);
    if !is_unrelatable_class(ctx, a) || !is_unrelatable_class(ctx, b) {
        return;
    }
    // javac's `Attr.visitBinary` reports a reference `==` whose operands
    // don't cast to each other (JLS 15.21.3), so an operand's capture
    // compares as the wildcard it stands for.
    if crate::castability::castability(ctx.db, ctx.view, a, b)
        != crate::castability::Castability::Never
    {
        return;
    }
    let printer = ctx.type_printer();
    let (la, lb) = (printer.display_type(a), printer.display_type(b));
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::IncomparableTypes,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(&la), smol_str::SmolStr::new(&lb)],
        ));
}

/// J08007: flag a cast `(Target) operand` that has no casting conversion
/// (JLS 5.5), as the shared relation [`crate::castability`] decides it: two
/// unrelated classes, a final class and an interface it doesn't implement,
/// or two related class types whose type arguments are provably distinct,
/// read through a type variable's bound. The result still types as the
/// target, so downstream analysis proceeds.
pub(super) fn check_inconvertible_cast<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    operand: &InferTy<'db>,
    target: Type<'db>,
) {
    if !matches!(ctx.fim().language, vlie_common::Language::Java) {
        return;
    }
    // A numeric literal casts as its own primitive type, so `(boolean) 1`
    // has no conversion as `(boolean) i` has none.
    let src = match operand {
        InferTy::Resolved(src) => *src,
        InferTy::Var(_) => return,
        literal => match unboxed_primitive_infer(ctx.db, literal) {
            Some(primitive) => Type::new_primitive(ctx.db, primitive),
            None => return,
        },
    };
    if crate::castability::castability(ctx.db, ctx.view, src, target)
        != crate::castability::Castability::Never
    {
        return;
    }
    let printer = ctx.type_printer();
    let (ls, lt) = (printer.display_type(src), printer.display_type(target));
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::InconvertibleCast,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(&ls), smol_str::SmolStr::new(&lt)],
        ));
}

/// J08007 for a JEP 507 primitive `instanceof` or type pattern when either
/// side is primitive and no casting conversion exists between `operand` and
/// `target` (JLS 5.5, 14.30.3, 15.20.2).
pub(super) fn check_primitive_inconvertible<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    operand: &InferTy<'db>,
    target: Type<'db>,
) {
    if range.is_empty() {
        return;
    }
    let src = match operand {
        InferTy::Resolved(src) => *src,
        InferTy::Var(_) => return,
        literal => match unboxed_primitive_infer(ctx.db, literal) {
            Some(primitive) => Type::new_primitive(ctx.db, primitive),
            None => return,
        },
    };
    let involves_primitive = matches!(src.kind(ctx.db), TypeKind::Primitive(_))
        || matches!(target.kind(ctx.db), TypeKind::Primitive(_));
    if !involves_primitive {
        return;
    }
    if crate::castability::castability(ctx.db, ctx.view, src, target)
        != crate::castability::Castability::Never
    {
        return;
    }
    let printer = ctx.type_printer();
    let (ls, lt) = (printer.display_type(src), printer.display_type(target));
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::InconvertibleCast,
            range,
            [smol_str::SmolStr::new(&ls), smol_str::SmolStr::new(&lt)],
        ));
}

/// K14030: flag `==`/`!=` between two unrelated `enum class` types. Kotlin's
/// `==` desugars to `.equals`, which is defined on every type, so the general
/// [`check_incomparable`] rule does not apply here — this is a Kotlin-only
/// rule because each `enum class` is a genuinely closed, disjoint value
/// domain: no value can belong to two unrelated enum classes, even when both
/// implement a common interface (a shared interface does not put either enum
/// in the other's value domain, so the comparison stays unconditionally
/// `false`). Fires only when both operands are `Applied` types whose
/// declaration kind is `Enum` and neither is a subtype of the other.
fn check_incompatible_enum_comparison<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs: &InferTy<'db>,
    rhs: &InferTy<'db>,
) {
    if !matches!(ctx.fim().language, vlie_common::Language::Kotlin) {
        return;
    }
    let (InferTy::Resolved(a), InferTy::Resolved(b)) = (lhs, rhs) else {
        return;
    };
    let (a, b) = (*a, *b);
    if !is_enum_class(ctx, a) || !is_enum_class(ctx, b) {
        return;
    }
    let mut sc = SubtypeChecker::new(ctx.db, ctx.view);
    if sc.is_subtype(a, b) || sc.is_subtype(b, a) {
        return;
    }
    let printer = ctx.type_printer();
    let (la, lb) = (printer.display_type(a), printer.display_type(b));
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KIncompatibleEnumComparison,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(&la), smol_str::SmolStr::new(&lb)],
        ));
}

/// An `Applied` type whose declaration is an `enum class`.
fn is_enum_class<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return false;
    };
    matches!(ctx.type_decl(*base).kind(ctx.db), vlie_def::DeclKind::Enum)
}

/// A concrete class/enum/record type whose value set cannot overlap an unrelated
/// sibling's. Interfaces, annotations, and non-`Applied` kinds are excluded.
fn is_unrelatable_class<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
        return false;
    };
    matches!(
        ctx.type_decl(*base).kind(ctx.db),
        vlie_def::DeclKind::Class
            | vlie_def::DeclKind::Enum
            | vlie_def::DeclKind::Record
            | vlie_def::DeclKind::ValueClass
    )
}

/// The width order of a numeric literal's type, `int` < `long` < `float` <
/// `double`; `None` for any other type.
fn literal_rank(ty: &InferTy<'_>) -> Option<u8> {
    match ty {
        InferTy::IntLiteral => Some(0),
        InferTy::LongLiteral => Some(1),
        InferTy::FloatLiteral => Some(2),
        InferTy::DoubleLiteral => Some(3),
        _ => None,
    }
}

/// Primitive type denoted by `ty`, including numeric literals and Java boxed
/// wrappers (`java.lang.Integer` -> `Int`, `InferTy::IntLiteral` -> `Int`).
pub(super) fn unboxed_primitive_infer<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: &InferTy<'db>,
) -> Option<PrimitiveType> {
    match ty {
        InferTy::IntLiteral => Some(PrimitiveType::Int),
        InferTy::LongLiteral => Some(PrimitiveType::Long),
        InferTy::FloatLiteral => Some(PrimitiveType::Float),
        InferTy::DoubleLiteral => Some(PrimitiveType::Double),
        InferTy::Resolved(t) => unboxed_primitive(db, *t),
        InferTy::Var(_) => None,
    }
}

/// JLS 5.6.1 unary numeric promotion: `byte`/`short`/`char` (and their boxed
/// wrappers, plus `Integer`) promote to `int`; `Long` unboxes to `long`;
/// `Float`/`Double` unbox to themselves. Numeric literals keep their literal
/// tag so constant expressions remain narrowable.
fn java_unary_numeric_promotion<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: InferTy<'db>,
) -> InferTy<'db> {
    match &ty {
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => ty,
        InferTy::Resolved(t) => match unboxed_primitive(db, *t) {
            Some(
                PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Char
                | PrimitiveType::Int,
            ) => InferTy::Resolved(Type::new_primitive(db, PrimitiveType::Int)),
            Some(p @ (PrimitiveType::Long | PrimitiveType::Float | PrimitiveType::Double)) => {
                InferTy::Resolved(Type::new_primitive(db, p))
            }
            _ => ty,
        },
        InferTy::Var(_) => ty,
    }
}

/// The type of an arithmetic operation on two numeric literals, the wider
/// of their kinds: `64L * 1024` is a `long`, not an `int`, while `1 + 2`
/// stays a literal, so constant narrowing in `byte b = 1 + 2;` keeps
/// working. `None` when an operand is no literal.
pub(super) fn literal_arithmetic<'db>(a: &InferTy<'db>, b: &InferTy<'db>) -> Option<InferTy<'db>> {
    let (rank_a, rank_b) = (literal_rank(a)?, literal_rank(b)?);
    Some(if rank_a >= rank_b { a } else { b }.clone())
}

/// The type of a Java arithmetic operation on `a` and `b`: their promoted
/// type (JLS 5.6.2), or the left operand's when one isn't numeric.
fn java_numeric_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: InferTy<'db>,
    b: &InferTy<'db>,
) -> InferTy<'db> {
    if let Some(literal) = literal_arithmetic(&a, b) {
        return literal;
    }
    match (
        unboxed_primitive_infer(db, &a),
        unboxed_primitive_infer(db, b),
    ) {
        (Some(pa), Some(pb))
            if !matches!(pa, PrimitiveType::Boolean) && !matches!(pb, PrimitiveType::Boolean) =>
        {
            InferTy::Resolved(Type::new_primitive(
                db,
                crate::subtype_checker::primitives::binary_numeric_promotion(pa, pb),
            ))
        }
        _ => a,
    }
}

/// Whether the literal-typed initializer `init` fits the narrow `target`. In
/// Java the constant evaluator gives its value (JLS 15.29), so `1 + 2` and
/// `'a' + 1` count, and an initializer that isn't constant fits nothing to
/// report on; Kotlin bodies have no evaluator results, so a Kotlin literal
/// keeps the literal-only reading.
fn narrowing_literal_fits<'db>(
    ctx: &InferenceContext<'db>,
    init: ExprId<'db>,
    target: PrimitiveType,
) -> bool {
    if is_java(ctx) {
        return vlie_resolve::constant::constant_value(ctx.db, ctx.func, init)
            .is_none_or(|c| c.fits(target));
    }
    literal_int_value(ctx, init).is_none_or(|value| narrow_int_literal_fits(value, target))
}

/// How Java's operator table sees an operand type, after unboxing (JLS 5.1.8),
/// or `None` when the type didn't resolve or is a type variable, which may
/// unbox through its bound, so that no operator rule is applied to a guess.
pub(super) fn java_operand<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: &InferTy<'db>,
) -> Option<vlie_types::constant::Operand> {
    use vlie_types::constant::Operand;
    let t = match ty {
        InferTy::IntLiteral => return Some(Operand::Primitive(PrimitiveType::Int)),
        InferTy::LongLiteral => return Some(Operand::Primitive(PrimitiveType::Long)),
        InferTy::FloatLiteral => return Some(Operand::Primitive(PrimitiveType::Float)),
        InferTy::DoubleLiteral => return Some(Operand::Primitive(PrimitiveType::Double)),
        InferTy::Var(_) => return None,
        InferTy::Resolved(t) => *t,
    };
    if is_java_string(db, ty) {
        return Some(Operand::String);
    }
    if let Some(p) = as_primitive(t, db) {
        return Some(Operand::Primitive(p));
    }
    if let Some(p) = unboxed_primitive(db, t) {
        return Some(Operand::Boxed(p));
    }
    match t.kind(db) {
        TypeKind::Applied { .. } | TypeKind::Array(_) => Some(Operand::Reference),
        _ => None,
    }
}

/// Whether `ty` is a literal's own type, which keeps a constant narrowable in
/// an assignment context no check has read the constant evaluator for yet.
fn is_literal_ty(ty: &InferTy<'_>) -> bool {
    matches!(
        ty,
        InferTy::IntLiteral | InferTy::LongLiteral | InferTy::FloatLiteral | InferTy::DoubleLiteral
    )
}

pub(super) fn java_binary_operator(op: BinaryOp) -> Option<vlie_types::constant::BinaryOperator> {
    use vlie_types::constant::BinaryOperator as B;
    Some(match op {
        BinaryOp::Add => B::Add,
        BinaryOp::Sub => B::Sub,
        BinaryOp::Mul => B::Mul,
        BinaryOp::Div => B::Div,
        BinaryOp::Mod => B::Rem,
        BinaryOp::And => B::CondAnd,
        BinaryOp::Or => B::CondOr,
        BinaryOp::BitAnd => B::BitAnd,
        BinaryOp::BitOr => B::BitOr,
        BinaryOp::Xor => B::BitXor,
        BinaryOp::Shl => B::Shl,
        BinaryOp::Shr => B::Shr,
        BinaryOp::UShr => B::UShr,
        BinaryOp::Eq => B::Eq,
        BinaryOp::Ne => B::Ne,
        BinaryOp::Lt => B::Lt,
        BinaryOp::Gt => B::Gt,
        BinaryOp::Le => B::Le,
        BinaryOp::Ge => B::Ge,
        _ => return None,
    })
}

/// The range of the operator token of `outer`, which lies between the end of
/// `before` (or `outer`'s start) and the start of `after` (or `outer`'s end):
/// the gap trimmed of white space, which is where javac reports the operator.
/// Falls back to `outer`'s range when the gap holds a comment or no text.
pub(super) fn operator_range<'db>(
    ctx: &InferenceContext<'db>,
    outer: ExprId<'db>,
    before: Option<ExprId<'db>>,
    after: Option<ExprId<'db>>,
) -> rowan::TextRange {
    let whole = ctx.expr_diagnostic_range(outer);
    let start = before.map_or(whole.start(), |e| ctx.expr_range(e).end());
    let end = after.map_or(whole.end(), |e| ctx.expr_range(e).start());
    let Some(text) = ctx
        .db
        .lookup_file(ctx.func.file(ctx.db))
        .map(|sf| sf.content(ctx.db).clone())
    else {
        return whole;
    };
    let (s, e) = (usize::from(start), usize::from(end));
    let Some(gap) = text.get(s..e) else {
        return whole;
    };
    let token = gap.trim();
    if token.is_empty() || token.contains("//") || token.contains("/*") {
        return whole;
    }
    let lead = gap.len() - gap.trim_start().len();
    let from = start + rowan::TextSize::from(lead as u32);
    rowan::TextRange::at(from, rowan::TextSize::from(token.len() as u32))
}

/// J08008 at `range`, the operator: `symbol` has no rule for `operands`.
pub(super) fn report_operator_not_applicable<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    symbol: &str,
    operands: &[&InferTy<'db>],
) {
    let printer = ctx.type_printer();
    let shown: Vec<String> = operands
        .iter()
        .map(|t| match t {
            InferTy::Resolved(t) => format!("'{}'", printer.display_type(*t)),
            InferTy::IntLiteral => "'int'".to_string(),
            InferTy::LongLiteral => "'long'".to_string(),
            InferTy::FloatLiteral => "'float'".to_string(),
            InferTy::DoubleLiteral => "'double'".to_string(),
            InferTy::Var(_) => "'?'".to_string(),
        })
        .collect();
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::OperatorNotApplicable,
            range,
            [
                smol_str::SmolStr::new(symbol),
                smol_str::SmolStr::new(shown.join(" and ")),
            ],
        ));
}

pub(super) fn binary_symbol(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::Xor => "^",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::UShr => ">>>",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Gt => ">",
        BinaryOp::Le => "<=",
        BinaryOp::Ge => ">=",
        _ => "?",
    }
}

/// The type of a Java binary operation by the operator table (JLS 15.17 to
/// 15.24), reporting J08008 where no rule applies, or `None` to leave the
/// operation to the general rules: an operand that didn't resolve, a string
/// concatenation or a reference comparison, which those rules type, and two
/// literals, whose literal type keeps the constant narrowable.
fn java_binary_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs: &InferTy<'db>,
    rhs: &InferTy<'db>,
    op: BinaryOp,
) -> Option<InferTy<'db>> {
    use vlie_types::constant::OperatorResult as R;
    // A `void` method invocation has no value to operate on (JLS 15.1), so it
    // is no operand of any binary operator, string concatenation included.
    if let Expr::BinaryOp {
        lhs: lhs_expr,
        rhs: rhs_expr,
        ..
    } = &ctx.bwsm.body.exprs[expr_id]
    {
        let (lhs_expr, rhs_expr) = (*lhs_expr, *rhs_expr);
        let mut void_operand = false;
        for (operand, ty) in [(lhs_expr, lhs), (rhs_expr, rhs)] {
            if matches!(ty, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Unit)) {
                let range = ctx.expr_diagnostic_range(operand);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::new(
                        vlie_common::DiagnosticKind::JVoidNotAllowedHere,
                        range,
                    ));
                void_operand = true;
            }
        }
        if void_operand {
            return Some(InferTy::Resolved(Type::new_error(ctx.db)));
        }
    }
    let operator = java_binary_operator(op)?;
    let (l, r) = (java_operand(ctx.db, lhs)?, java_operand(ctx.db, rhs)?);
    match vlie_types::constant::binary_result(operator, l, r) {
        R::Primitive(_) if is_literal_ty(lhs) && is_literal_ty(rhs) => None,
        R::Primitive(p) => Some(InferTy::Resolved(Type::new_primitive(ctx.db, p))),
        R::String | R::ReferenceComparison => None,
        // A primitive compared with a value of the other kind (JLS 15.21),
        // which javac reports as `incomparable.types`.
        R::Incomparable => {
            let (InferTy::Resolved(a), InferTy::Resolved(b)) = (lhs, rhs) else {
                return None;
            };
            let printer = ctx.type_printer();
            let (la, lb) = (printer.display_type(*a), printer.display_type(*b));
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::IncomparableTypes,
                    ctx.expr_diagnostic_range(expr_id),
                    [smol_str::SmolStr::new(&la), smol_str::SmolStr::new(&lb)],
                ));
            Some(InferTy::Resolved(Type::new_primitive(
                ctx.db,
                PrimitiveType::Boolean,
            )))
        }
        R::NotApplicable => {
            let range = match &ctx.bwsm.body.exprs[expr_id] {
                Expr::BinaryOp { lhs, rhs, .. } => {
                    operator_range(ctx, expr_id, Some(*lhs), Some(*rhs))
                }
                _ => ctx.expr_diagnostic_range(expr_id),
            };
            report_operator_not_applicable(ctx, range, binary_symbol(op), &[lhs, rhs]);
            Some(InferTy::Resolved(Type::new_error(ctx.db)))
        }
    }
}

/// True when `ty` is exactly `java.lang.String` — the operand shape that makes
/// Java's `+` string concatenation rather than numeric addition (JLS §15.18.1).
fn is_java_string<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    let InferTy::Resolved(t) = ty else {
        return false;
    };
    let TypeKind::Applied { base, .. } = t.kind(db) else {
        return false;
    };
    base.is(db, vlie_salsa::WellKnownType::JavaLangString)
}

/// True when `ty` is an integral primitive (byte/short/char/int/long) or an
/// unresolved integer literal — the operand shapes for which Java's `&`/`|`
/// is the bitwise numeric form (JLS 15.22.1) rather than the boolean form.
/// The primitive `ty` denotes directly, or unboxes to — `int` for both `int`
/// and `java.lang.Integer` (JLS §5.1.8). `None` for anything else, including a
/// non-wrapper reference type and `Error`.
pub(super) fn unboxed_primitive<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
) -> Option<PrimitiveType> {
    if let Some(p) = as_primitive(ty, db) {
        return Some(p);
    }
    // A capture unboxes as its upper bound does (javac's `Types.unboxedType`).
    let TypeKind::Applied { base, .. } = ty.capture_upper_bound(db).kind(db) else {
        return None;
    };
    crate::castability::boxed_primitive_of(db, *base)
}

/// The first of the two operand types that failed to resolve, if either did.
///
/// An operator whose result type is a function of both operand types cannot
/// name a result once one of them is unknown; returning that `Error` keeps the
/// unknown-ness visible to every consumer instead of replacing it with a
/// plausible-looking guess.
fn error_operand<'db>(
    db: &'db dyn vlie_salsa::Db,
    lhs: &InferTy<'db>,
    rhs: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    [lhs, rhs]
        .into_iter()
        .find(|ty| matches!(ty, InferTy::Resolved(t) if matches!(t.kind(db), TypeKind::Error)))
        .cloned()
}

fn is_integral_operand<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
    match ty {
        InferTy::IntLiteral | InferTy::LongLiteral => true,
        InferTy::Resolved(t) => matches!(
            as_primitive(*t, db),
            Some(
                PrimitiveType::Byte
                    | PrimitiveType::Short
                    | PrimitiveType::Char
                    | PrimitiveType::Int
                    | PrimitiveType::Long
            )
        ),
        InferTy::Var(_) | InferTy::FloatLiteral | InferTy::DoubleLiteral => false,
    }
}

fn as_primitive<'db>(ty: Type<'db>, db: &'db dyn vlie_salsa::Db) -> Option<PrimitiveType> {
    match ty.kind(db) {
        TypeKind::Primitive(p) => Some(*p),
        _ => None,
    }
}

/// True when assigning `actual` into `expected` is a narrowing primitive
/// conversion — both are numeric primitives and `actual` cannot widen to
/// `expected` (JLS 5.1.2 / 5.1.3). Distinguishes J08002 (lossy narrowing)
/// from J08001 (unrelated types) once `is_assignable` has already rejected the
/// implicit conversion.
fn is_primitive_narrowing<'db>(
    db: &'db dyn vlie_salsa::Db,
    actual: Type<'db>,
    expected: Type<'db>,
) -> bool {
    let (Some(a), Some(e)) = (as_primitive(actual, db), as_primitive(expected, db)) else {
        return false;
    };
    if a == PrimitiveType::Boolean || e == PrimitiveType::Boolean {
        return false;
    }
    a != e && !crate::subtype_checker::primitives::can_widen_primitive(a, e)
}

/// Only non-null Never diverges. Kotlin and Java null literals also use Never.
pub(super) fn is_never<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> bool {
    matches!(ty, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Never)
        && t.nullability(ctx.db) == Nullability::NotNull)
}

/// Drop facts about targets a back edge or exceptional exit may have changed.
pub(super) fn clear_assigned_narrowings<'db>(ctx: &mut InferenceContext<'db>, body: ExprId<'db>) {
    for target in crate::refinements::collect_assigned_targets(ctx, body) {
        ctx.refinements.clear_target(&target);
    }
}

// ── Match expression ─────────────────────────────────────────────────────

/// A `match`/`when`/`switch`'s step once its scrutinee is typed: type its
/// arms. Arms are processed **sequentially** — each arm's pattern is bound
/// immediately before its guard and body are evaluated, exactly as the
/// recursive path did, because sibling arms may share a binding (two `case
/// String s` cases lower to one binding `s`), and a guard must see the binding
/// from its own arm, not a later one. The branch types fold into a least upper
/// bound.
pub(super) fn post_match_scrutinee<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    scrutinee: ExprId<'db>,
    arms: &[MatchArm<'db>],
) {
    if arms.is_empty() {
        // An empty when or switch falls through without taking any arm.
        ctx.in_progress
            .record_expr(expr_id, InferTy::Resolved(Type::new_unit(ctx.db)));
        return;
    }
    // Include the path on which no arm is selected in the common exit.
    ctx.refinements.save_top();
    let result_ty = ctx.table.fresh_var();
    schedule_match_arm(ctx, stack, expr_id, scrutinee, arms, 0, result_ty);
}

/// A `match`'s step once arm `arm` is typed: fold its type into `result` and
/// move on to the next arm.
pub(super) fn post_match_arm<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    arm: u32,
    result: InferTy<'db>,
    lub_from_first: bool,
) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    // A `MatchArmDone` step is scheduled only for a `match`.
    let Expr::Match {
        scrutinee, arms, ..
    } = &hir.body.exprs[expr_id]
    else {
        return;
    };
    let Some((idx, typed)) = usize::try_from(arm)
        .ok()
        .and_then(|idx| Some((idx, arms.get(idx)?)))
    else {
        return;
    };
    if typed.falls_through {
        ctx.refinements.join_saved();
    } else {
        ctx.refinements.finish_alternative();
        // A failed pattern condition or guard can write a target before the
        // next arm is tested.
        let mut pat_exprs = Vec::new();
        vlie_hir::each_pat_expr(&hir.body, typed.pat, |e| pat_exprs.push(e));
        for expr in pat_exprs {
            clear_assigned_narrowings(ctx, expr);
        }
        if let Some(guard) = typed.guard {
            clear_assigned_narrowings(ctx, guard);
        }
    }
    let arm_ty = ctx.expr_ty(typed.body);
    let result_ty = if lub_from_first {
        arm_ty
    } else {
        lub_infer(ctx, result, arm_ty)
    };
    schedule_match_arm(ctx, stack, expr_id, *scrutinee, arms, idx + 1, result_ty);
}

/// Bind arm `idx`'s pattern, schedule its guard and body, then (via a
/// [`PostStep::MatchArmDone`]) fold its type into `result_ty` and move on to
/// the next arm. When all arms are done, record the accumulated result.
/// Sequential, so each arm's binding is live only while that arm's
/// guard/body are evaluated.
fn schedule_match_arm<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    scrutinee: ExprId<'db>,
    arms: &[MatchArm<'db>],
    idx: usize,
    result_ty: InferTy<'db>,
) {
    // The step that types the arm carries its index as a `u32`, which keeps
    // `PostStep` small; an arm past that has no step, so the switch ends.
    let (Some(arm), Ok(arm_index)) = (arms.get(idx), u32::try_from(idx)) else {
        ctx.refinements.join_saved();
        ctx.in_progress.record_expr(expr_id, result_ty);
        return;
    };
    // The scrutinee's recorded type, read again for each arm: nothing an
    // arm does changes it.
    ctx.refinements.save_top();
    let scrutinee_ty = ctx.expr_ty(scrutinee);
    infer_pat(ctx, arm.pat, scrutinee_ty);
    if !is_java(ctx) {
        let (holds, fails) = arm_narrowings(ctx, scrutinee, arm.pat);
        for (target, fact) in holds {
            ctx.refinements.narrow_target(target, fact);
        }
        // A guard can turn down a value whose condition holds.
        if arm.guard.is_none() {
            for (target, fact) in fails {
                ctx.refinements.narrow_next_alternative(target, fact);
            }
        }
    }
    let body = arm.body;
    // A standalone Java switch expression whose results are its arms' own
    // expressions has their least upper bound as its type (JLS 15.28.1,
    // javac's `Attr.condType`), started from the first result: unifying a
    // fresh variable with each result in turn fails at the second whenever
    // two results differ, as each `List<? extends T>` result's own capture
    // does, and left the switch with no type. A switch with a target takes
    // the target, and one whose arms are blocks yields its results.
    let lub_from_first = idx == 0
        && is_java(ctx)
        && ctx.current_expected().is_none()
        && arms
            .iter()
            .all(|a| !matches!(ctx.bwsm.body.exprs[a.body], Expr::Block { .. }));
    push_post(
        stack,
        PostStep::MatchArmDone {
            expr: expr_id,
            arm: arm_index,
            result: result_ty,
            lub_from_first,
        },
    );
    // A switch expression's arms `yield` their value to the switch's own
    // target. An arm body is a block whose statements see no target
    // (`Expr::Block`), so that target travels on its own stack; the guard
    // runs before the push and is not affected.
    stack.push(super::drive::Step::PopYieldTarget);
    sched_child(stack, body);
    stack.push(super::drive::Step::PushYieldTarget(
        ctx.current_expected().cloned(),
    ));
    if let Some(g) = arm.guard {
        sched_child(stack, g);
    }
}

/// Whether `expr` was made by lowering with no source of its own, as the `!`
/// of a loop's `if (!cond) break` test is.
pub(super) fn is_synthetic(ctx: &InferenceContext<'_>, expr: ExprId<'_>) -> bool {
    ctx.bwsm
        .source_map
        .expr_map_back
        .get(expr)
        .is_none_or(|ptr| ptr.is_none())
}

/// A Java condition, of an `if`, a loop or a conditional expression, must be
/// a `boolean` or a `Boolean` (JLS 14.9, 14.12, 15.25); any other type is
/// `J08001`, javac's `inconvertible.types` to `boolean`. A loop's test is the
/// lowering's synthetic `!cond`, so its `cond` is what is checked.
pub(super) fn check_java_condition<'db>(ctx: &mut InferenceContext<'db>, condition: ExprId<'db>) {
    let tested = match &ctx.bwsm.body.exprs[condition] {
        Expr::UnaryOp {
            expr,
            op: vlie_hir::UnaryOp::Not,
        } if is_synthetic(ctx, condition) => *expr,
        _ => condition,
    };
    let ty = ctx.expr_ty(tested);
    let found = match &ty {
        InferTy::Resolved(t) => {
            if t.has_error(ctx.db)
                || matches!(
                    java_operand(ctx.db, &ty),
                    Some(vlie_types::constant::Operand::Primitive(
                        PrimitiveType::Boolean
                    )) | Some(vlie_types::constant::Operand::Boxed(PrimitiveType::Boolean))
                        | None
                )
            {
                return;
            }
            ctx.type_printer().display_type(*t)
        }
        InferTy::IntLiteral => "int".to_string(),
        InferTy::LongLiteral => "long".to_string(),
        InferTy::FloatLiteral => "float".to_string(),
        InferTy::DoubleLiteral => "double".to_string(),
        _ => return,
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::TypeMismatch,
            ctx.expr_diagnostic_range(tested),
            [
                smol_str::SmolStr::new(&found),
                smol_str::SmolStr::new("boolean"),
            ],
        ));
}

/// A Java array index is promoted to `int` (JLS 15.10.3): a `long`, `float`
/// or `double` index is `J08002`, javac's lossy conversion to `int`, and any
/// other type that doesn't promote to `int` is `J08001`.
pub(super) fn check_java_index<'db>(ctx: &mut InferenceContext<'db>, index: ExprId<'db>) {
    use vlie_types::constant::Operand as O;
    let ty = ctx.expr_ty(index);
    let (kind, found) = match &ty {
        InferTy::IntLiteral => return,
        InferTy::LongLiteral => (
            vlie_common::DiagnosticKind::LossyConversion,
            "long".to_string(),
        ),
        InferTy::FloatLiteral => (
            vlie_common::DiagnosticKind::LossyConversion,
            "float".to_string(),
        ),
        InferTy::DoubleLiteral => (
            vlie_common::DiagnosticKind::LossyConversion,
            "double".to_string(),
        ),
        InferTy::Resolved(t) => {
            if t.has_error(ctx.db) {
                return;
            }
            let kind = match java_operand(ctx.db, &ty) {
                Some(O::Primitive(p) | O::Boxed(p)) => match p {
                    PrimitiveType::Byte
                    | PrimitiveType::Short
                    | PrimitiveType::Char
                    | PrimitiveType::Int => return,
                    PrimitiveType::Long | PrimitiveType::Float | PrimitiveType::Double => {
                        vlie_common::DiagnosticKind::LossyConversion
                    }
                    PrimitiveType::Boolean => vlie_common::DiagnosticKind::TypeMismatch,
                },
                Some(_) => vlie_common::DiagnosticKind::TypeMismatch,
                None => return,
            };
            (kind, ctx.type_printer().display_type(*t))
        }
        _ => return,
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            ctx.expr_diagnostic_range(index),
            [
                smol_str::SmolStr::new(&found),
                smol_str::SmolStr::new("int"),
            ],
        ));
}

/// Schedule an `if`/`when`-with-subject expression, threading smart-cast
/// narrowings across the branches exactly as the recursive path did, but without
/// call recursion. Three stages: (A) after the condition, apply positive
/// narrowings and evaluate the then-branch; (B) after the then-branch, save
/// its narrowing layer, apply negative narrowings and evaluate the else-branch;
/// (C) after the else-branch, pick the surviving narrowings and take the least
/// upper bound of the two branch types.
pub(super) fn schedule_if<'db>(
    ctx: &InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    condition: ExprId<'db>,
) {
    push_post(stack, PostStep::Expr(expr_id));
    // In Java, a condition has target type `boolean` so target-typed generic
    // calls like `if (invocation.getArgument(4))` infer `Boolean` and unbox
    // (javac `Attr.visitIf`, JDK-8055984).
    if is_java(ctx) {
        let bool_ty = InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean));
        super::drive::sched_child_with_expected(stack, condition, Some(bool_ty));
    } else {
        super::drive::sched_child(stack, condition);
    }
}

/// Stage (A) of [`schedule_if`]: the condition is typed.
pub(super) fn post_if_condition<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    condition: ExprId<'db>,
    then_branch: ExprId<'db>,
    else_branch: Option<ExprId<'db>>,
) {
    if is_java(ctx) {
        check_java_condition(ctx, condition);
    }
    // Extract narrowings from the condition (structural — no inference).
    let (pos_narrowings, neg_narrowings) = narrowings_of(ctx, condition);
    ctx.refinements.save_top();
    for (b, n) in &pos_narrowings {
        ctx.refinements.narrow_target(b.clone(), n.clone());
    }
    push_post(
        stack,
        PostStep::IfAfterThen {
            expr: expr_id,
            then_branch,
            else_branch,
            neg_narrowings: neg_narrowings.into_boxed_slice(),
        },
    );
    sched_child(stack, then_branch);
}

/// Stage (B) of [`schedule_if`]: the then-branch is typed. `neg_narrowings`
/// are the ones the condition makes when it doesn't hold, read in stage (A).
pub(super) fn post_if_then<'db>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    then_branch: ExprId<'db>,
    else_branch: Option<ExprId<'db>>,
    neg_narrowings: &[(NarrowTarget<'db>, Narrowing<'db>)],
) {
    let then_ty = ctx.expr_ty(then_branch);
    let then_layer = ctx.refinements.snapshot_top();
    ctx.refinements.restore_saved();
    for (b, n) in neg_narrowings {
        ctx.refinements.narrow_target(b.clone(), n.clone());
    }
    match else_branch {
        Some(else_expr) => {
            ctx.refinements.push_saved(then_layer);
            push_post(
                stack,
                PostStep::IfAfterElse {
                    expr: expr_id,
                    then_branch,
                    else_branch: else_expr,
                },
            );
            sched_child(stack, else_expr);
        }
        None => {
            // The implicit else is the false path. A returning then-branch
            // cannot reach this join, but a write on a live path must survive.
            if !is_never(ctx, &then_ty) {
                ctx.refinements.push_saved(then_layer);
                ctx.refinements.join_saved();
            }
            ctx.in_progress
                .record_expr(expr_id, InferTy::Resolved(Type::new_unit(ctx.db)));
        }
    }
}

/// Stage (C) of [`schedule_if`]: the else-branch is typed.
pub(super) fn post_if_else<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    then_branch: ExprId<'db>,
    else_expr: ExprId<'db>,
) {
    let then_ty = ctx.expr_ty(then_branch);
    let else_ty = ctx.expr_ty(else_expr);
    let then_diverges = is_never(ctx, &then_ty);
    let else_diverges = is_never(ctx, &else_ty);
    match (then_diverges, else_diverges) {
        (true, false) => {
            ctx.refinements.pop_saved();
        }
        (false, true) => ctx.refinements.restore_saved(),
        _ => ctx.refinements.join_saved(),
    }
    let ty = if is_java(ctx) {
        java_conditional_type(ctx, then_branch, then_ty, else_expr, else_ty)
    } else {
        lub_infer(ctx, then_ty, else_ty)
    };
    ctx.in_progress.record_expr(expr_id, ty);
}

/// Evaluate a statement in the non-recursive walk.
pub(super) fn eval_stmt_one<'db>(
    ctx: &mut InferenceContext<'db>,
    stmt_id: StmtId<'db>,
    stack: &mut Vec<Step<'db>>,
) {
    let stmt = ctx.bwsm.body.stmts[stmt_id].clone();
    match stmt {
        Stmt::Let {
            pat,
            type_ref,
            initializer,
            delegate,
            ..
        } => {
            let at = ctx.stmt_position(stmt_id);
            let declared_ty = declared_local_type(ctx, type_ref.as_ref(), at).map(|tr| {
                InferTy::Resolved(super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at))
            });
            // A local whose written type a plugin names final, Lombok's
            // `val`, is checked as a `final` one (REQ-1496).
            if declared_ty.is_none()
                && is_java(ctx)
                && let Some(tr) = type_ref.as_ref()
                && super::processor_facts::inferred_local(ctx, tr, at)
                    == Some(vlie_def::extensions::LocalKind::Final)
                && let vlie_hir::Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat]
            {
                ctx.final_bindings.insert(binding);
            }
            push_post(
                stack,
                PostStep::Let {
                    stmt: stmt_id,
                    declared: declared_ty.clone(),
                },
            );
            if let Some(i) = initializer {
                sched_child_with_expected(stack, i, declared_ty);
            }
            if let Some(d) = delegate {
                sched_child(stack, d);
            }
        }
        Stmt::Expr(e) => {
            sched_child(stack, e);
        }
    }
}

/// A local declaration's step once its initializer or delegate is typed:
/// type its binding, against `declared` when it has a written type.
pub(super) fn post_let<'db>(
    ctx: &mut InferenceContext<'db>,
    stmt_id: StmtId<'db>,
    declared: Option<InferTy<'db>>,
) {
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    // A `Let` step is scheduled only for a `let` statement.
    let Stmt::Let {
        pat,
        initializer,
        delegate,
        is_mutable,
        ..
    } = &hir.body.stmts[stmt_id]
    else {
        return;
    };
    let (pat, initializer) = (*pat, *initializer);
    let binding_ty = if let Some(d) = *delegate {
        // A `by`-delegated local: the binding's type is the resolved
        // `getValue` return type, not the delegate expression's own
        // type. A declared type is checked against it as part of the
        // delegate's contract.
        let kinds = super::delegate::DelegateContractKinds::LOCAL;
        let get_ty = super::delegate::check_delegate_contract(ctx, d, *is_mutable, kinds);
        match (declared, get_ty) {
            (Some(declared), Some(actual)) => {
                super::delegate::check_get_value_result(ctx, d, kinds, &declared, &actual);
                declared
            }
            (None, Some(actual)) => let_binding_type(ctx, None, None, None, Some(actual)),
            (declared, None) => declared.unwrap_or_else(|| ctx.error_ty()),
        }
    } else if declared.is_none()
        && let Some(init) = initializer
        && var_initializer_reads_itself(ctx, pat, init)
    {
        // `var x = m(x);`: the type of `x` would depend on itself
        // (JLS 14.4.1).
        let range = ctx.local_header_range(pat);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::new(
                vlie_common::DiagnosticKind::CannotInferLocalVariableType,
                range,
            ));
        InferTy::Resolved(Type::new_error(ctx.db))
    } else {
        let init_ty = initializer.map(|i| ctx.expr_ty(i));
        let_binding_type(ctx, Some(pat), initializer, declared, init_ty)
    };
    infer_pat(ctx, pat, binding_ty);
}

/// Assignment conversion (JLS 5.2) of `value`, typed `value_ty`, to
/// `target_ty`, in a Java assignment context: a local or field initializer,
/// an assignment, a `return` value or an array initializer's element. A value
/// no assignment conversion takes to the target is `J08002` when a primitive
/// narrowing would and `J08001` otherwise; the type variables in scope are
/// rigid (JLS 4.10.2), and a constant of type `byte`, `short`, `char` or `int`
/// narrows to a smaller of those when its value fits.
/// Whether `ty` names, at any depth, a type parameter of one of `rigid`.
fn mentions_rigid<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: Type<'db>,
    rigid: &rustc_hash::FxHashSet<vlie_salsa::TypeId<'db>>,
) -> bool {
    match ty.kind(db) {
        TypeKind::TypeParam { owner, .. } => rigid.contains(owner),
        TypeKind::Applied { args, .. } => args.iter().any(|a| match a {
            vlie_types::TypeArg::Invariant(t)
            | vlie_types::TypeArg::Covariant(t)
            | vlie_types::TypeArg::Contravariant(t) => mentions_rigid(db, *t, rigid),
            vlie_types::TypeArg::Star => false,
        }),
        TypeKind::Array(elem) => mentions_rigid(db, *elem, rigid),
        _ => false,
    }
}

/// The context a Java value converts to its target in, which decides the
/// diagnostic a value that doesn't convert gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Conversion {
    /// An assignment context of its own (JLS 5.2).
    Assignment,
    /// The result of a lambda body, an assignment context whose target is
    /// the function type's result (JLS 15.27.3), which javac reports as a bad
    /// return type in the lambda.
    LambdaReturn,
}

/// Checks the Java value `value` against `target_ty` in an assignment context
/// (JLS 5.2).
pub(super) fn check_java_assignment<'db>(
    ctx: &mut InferenceContext<'db>,
    value: ExprId<'db>,
    value_ty: &InferTy<'db>,
    target_ty: &InferTy<'db>,
) {
    check_java_conversion(ctx, value, value_ty, target_ty, Conversion::Assignment);
}

/// Pushes the finding that `found` doesn't convert to `want`, `lossy` when
/// the conversion is a primitive narrowing, under the code `conversion`
/// gives it.
fn report_not_convertible<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    conversion: Conversion,
    lossy: bool,
    found: &str,
    want: &str,
) {
    let diagnostic = match (conversion, lossy) {
        (Conversion::Assignment, true) => vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::LossyConversion,
            range,
            [smol_str::SmolStr::new(found), smol_str::SmolStr::new(want)],
        ),
        (Conversion::Assignment, false) => vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::TypeMismatch,
            range,
            [smol_str::SmolStr::new(found), smol_str::SmolStr::new(want)],
        ),
        (Conversion::LambdaReturn, lossy) => vlie_common::Diagnostic::with_args(
            if lossy {
                vlie_common::DiagnosticKind::LambdaReturnLossyConversion
            } else {
                vlie_common::DiagnosticKind::LambdaReturnNotConvertible
            },
            range,
            [smol_str::SmolStr::new(found), smol_str::SmolStr::new(want)],
        ),
    };
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// [`check_java_assignment`] in the context `conversion`.
pub(super) fn check_java_conversion<'db>(
    ctx: &mut InferenceContext<'db>,
    value: ExprId<'db>,
    value_ty: &InferTy<'db>,
    target_ty: &InferTy<'db>,
    conversion: Conversion,
) {
    // A reference conditional in an assignment context is a poly expression
    // whose operands each convert to the target (JLS 15.25.3), so javac
    // reports the operand that doesn't; a numeric or boolean conditional has
    // its own type and is checked whole.
    if let Expr::If {
        then_branch,
        else_branch: Some(else_branch),
        ..
    } = ctx.bwsm.body.exprs[value]
    {
        use vlie_types::constant::Operand as O;
        let then_ty = ctx.expr_ty(then_branch);
        let else_ty = ctx.expr_ty(else_branch);
        let kind = |ty: &InferTy<'db>| match ty {
            InferTy::IntLiteral
            | InferTy::LongLiteral
            | InferTy::FloatLiteral
            | InferTy::DoubleLiteral => Some(true),
            _ => match java_operand(ctx.db, ty) {
                Some(O::Primitive(PrimitiveType::Boolean) | O::Boxed(PrimitiveType::Boolean)) => {
                    Some(false)
                }
                Some(O::Primitive(_) | O::Boxed(_)) => Some(true),
                _ => None,
            },
        };
        // JLS 15.25.3 / javac `Attr.visitConditional`: a conditional whose
        // operands are a primitive/boxed type and `null` (or both `null`)
        // under a primitive target (`long x = b ? 1L : null;`) is checked by
        // its standalone boxed type (`Long`) and unboxed as a whole, while a
        // non-numeric reference operand (`int y = c ? 1 : "a";`) still checks
        // each operand so the error lands on `"a"`.
        let is_java_null = |ty: &InferTy<'db>| matches!(ty, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Never));
        let target_is_primitive = matches!(
            target_ty,
            InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Primitive(_))
        );
        let null_and_primitive = target_is_primitive
            && ((kind(&then_ty).is_some() && is_java_null(&else_ty))
                || (is_java_null(&then_ty) && kind(&else_ty).is_some())
                || (is_java_null(&then_ty) && is_java_null(&else_ty)));
        let standalone = null_and_primitive
            || matches!((kind(&then_ty), kind(&else_ty)), (Some(a), Some(b)) if a == b);
        if !standalone {
            check_java_conversion(ctx, then_branch, &then_ty, target_ty, conversion);
            check_java_conversion(ctx, else_branch, &else_ty, target_ty, conversion);
            return;
        }
    }
    // A switch expression in an assignment context is a poly expression
    // whose result expressions each convert to the target (JLS 15.28.1), so
    // javac reports the one that doesn't.
    if let Expr::Match {
        arms,
        is_expression: true,
        ..
    } = &ctx.bwsm.body.exprs[value]
        && matches!(target_ty, InferTy::Resolved(_))
    {
        let results = crate::context::switch_results(&ctx.bwsm.body, arms);
        for result in results {
            let result_ty = ctx.expr_ty(result);
            check_java_conversion(ctx, result, &result_ty, target_ty, conversion);
        }
        return;
    }
    // A bare `{...}` initializer initializes an array only (JLS 10.6), so
    // one whose target isn't an array type is an error of its own, whatever
    // its elements.
    if let (
        Expr::ArrayInit {
            element_type: None, ..
        },
        InferTy::Resolved(expected),
    ) = (&ctx.bwsm.body.exprs[value], target_ty)
        && !matches!(expected.kind(ctx.db), TypeKind::Array(_))
    {
        if !expected.has_error(ctx.db) {
            let target = ctx.type_printer().display_type(*expected);
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::IllegalInitializerForType,
                    ctx.expr_diagnostic_range(value),
                    [smol_str::SmolStr::new(&target)],
                ));
        }
        return;
    }
    // The value's own type may still be open here; the post-pass reads it
    // once the body is typed.
    if let InferTy::Resolved(expected) = target_ty {
        ctx.in_progress.assignment_targets.insert(value, *expected);
    }
    // A lambda or method reference converts to a functional interface by
    // its own rules, which the functional check weighs once the body is
    // typed (JLS 15.13.2, 15.27.3).
    if matches!(
        ctx.bwsm.body.exprs[value],
        Expr::Lambda { .. } | Expr::MethodRef { .. }
    ) {
        return;
    }
    let rigid = super::resolve::rigid_type_param_owners(ctx);
    let mut checker = SubtypeChecker::with_rigid(ctx.db, ctx.view, rigid.clone());
    match (value_ty, target_ty) {
        (InferTy::Resolved(actual), InferTy::Resolved(expected)) => {
            let (actual, expected) = (*actual, *expected);
            // Unification binds a type parameter to whatever it meets, which
            // is wrong for one that is rigid here, the method's own `S` in
            // `<S> S make() { return "x"; }`; only the rigid-aware checker
            // may decide such a target.
            let unifiable = !mentions_rigid(ctx.db, expected, rigid)
                && ctx.table.unify(value_ty.clone(), target_ty.clone());
            if unifiable || checker.is_assignable(actual, expected) {
                return;
            }
            // A mismatch only in a nested nullability annotation is no type
            // incompatibility: nothing in Java's type system reads nullability
            // (SPC-1260).
            let stripped_actual = actual.with_nullability_stripped(ctx.db);
            let stripped_expected = expected.with_nullability_stripped(ctx.db);
            if checker.is_assignable(stripped_actual, stripped_expected) {
                return;
            }
            // An `Error` buried in either side makes the comparison
            // unknowable, so nothing is reported on it.
            if actual.has_error(ctx.db) || expected.has_error(ctx.db) {
                return;
            }
            // JLS 5.2: a constant expression of type `byte`, `short`, `char`
            // or `int` narrows to a `byte`, `short` or `char` it fits, and
            // then boxes to a `Byte`, `Short` or `Character`: spring's
            // `Byte LINE_FEED_BYTE = '\n'`.
            let narrow_target = match expected.kind(ctx.db) {
                TypeKind::Primitive(
                    target @ (PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char),
                ) => Some(*target),
                TypeKind::Applied { .. }
                    if matches!(
                        actual.kind(ctx.db),
                        TypeKind::Primitive(
                            PrimitiveType::Byte
                                | PrimitiveType::Short
                                | PrimitiveType::Char
                                | PrimitiveType::Int
                        )
                    ) =>
                {
                    use crate::subtype_checker::primitives::boxed_type;
                    [
                        PrimitiveType::Byte,
                        PrimitiveType::Short,
                        PrimitiveType::Char,
                    ]
                    .into_iter()
                    .find(|p| {
                        matches!(
                            (boxed_type(*p, ctx.db, ctx.view).kind(ctx.db), expected.kind(ctx.db)),
                            (TypeKind::Applied { base: a, .. }, TypeKind::Applied { base: b, .. })
                                if a == b
                        )
                    })
                }
                _ => None,
            };
            let constant_fits = narrow_target.is_some_and(|target| {
                vlie_resolve::constant::constant_value(ctx.db, ctx.func, value)
                    .is_some_and(|c| c.fits(target))
            });
            if constant_fits {
                return;
            }
            let range = ctx.expr_diagnostic_range(value);
            let printer = ctx.type_printer();
            let (found, want) = (printer.display_type(actual), printer.display_type(expected));
            let lossy = is_primitive_narrowing(ctx.db, actual, expected);
            report_not_convertible(ctx, range, conversion, lossy, &found, &want);
        }
        // A `long`, `float` or `double` literal never narrows: unlike an `int`
        // constant (JLS 5.2) it converts only to its own type or a wider one.
        (
            literal @ (InferTy::LongLiteral | InferTy::FloatLiteral | InferTy::DoubleLiteral),
            InferTy::Resolved(target),
        ) => {
            let (found, widest) = match literal {
                InferTy::LongLiteral => ("long", 1),
                InferTy::FloatLiteral => ("float", 2),
                _ => ("double", 3),
            };
            // How wide a primitive type is among the numeric ones, `None` for
            // `boolean`, which no numeric literal converts to at all.
            let reach = |prim: PrimitiveType| match prim {
                PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Char
                | PrimitiveType::Int => Some(0),
                PrimitiveType::Long => Some(1),
                PrimitiveType::Float => Some(2),
                PrimitiveType::Double => Some(3),
                _ => None,
            };
            if let TypeKind::Primitive(prim) = target.kind(ctx.db)
                && let Some(rank) = reach(*prim)
                && rank < widest
            {
                let range = ctx.expr_diagnostic_range(value);
                let want = ctx.type_printer().display_type(*target);
                report_not_convertible(ctx, range, conversion, true, found, &want);
            }
        }
        (InferTy::IntLiteral, InferTy::Resolved(target)) => {
            let target = *target;
            if let TypeKind::Primitive(
                prim @ (PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char),
            ) = target.kind(ctx.db)
                && !narrowing_literal_fits(ctx, value, *prim)
            {
                let range = ctx.expr_diagnostic_range(value);
                let want = ctx.type_printer().display_type(target);
                report_not_convertible(ctx, range, conversion, true, "int", &want);
            }
            // A reference or `boolean` target (JLS 5.2): an int boxes to
            // `Integer`, and a constant that fits narrows and boxes to `Byte`,
            // `Short` or `Character`; anything else is no assignment.
            let mut fits_reference = |ctx: &mut InferenceContext<'db>| {
                use crate::subtype_checker::primitives::boxed_type;
                if checker.is_assignable(boxed_type(PrimitiveType::Int, ctx.db, ctx.view), target) {
                    return true;
                }
                let base = |t: Type<'db>| match t.kind(ctx.db) {
                    TypeKind::Applied { base, .. } => Some(*base),
                    _ => None,
                };
                [
                    PrimitiveType::Byte,
                    PrimitiveType::Short,
                    PrimitiveType::Char,
                ]
                .into_iter()
                .any(|p| {
                    base(boxed_type(p, ctx.db, ctx.view)).is_some_and(|b| base(target) == Some(b))
                        && narrowing_literal_fits(ctx, value, p)
                })
            };
            let mismatch = match target.kind(ctx.db) {
                TypeKind::Primitive(PrimitiveType::Boolean) => true,
                TypeKind::Applied { .. } | TypeKind::Array(_) => {
                    !target.has_error(ctx.db) && !fits_reference(ctx)
                }
                _ => false,
            };
            if mismatch {
                let range = ctx.expr_diagnostic_range(value);
                let want = ctx.type_printer().display_type(target);
                report_not_convertible(ctx, range, conversion, false, "int", &want);
            }
        }
        _ => {}
    }
}

/// Reconcile a `let`/local declaration's declared type and initializer type,
/// emitting the initializer-mismatch / lossy-narrowing / cannot-infer findings,
/// and return the type to bind the pattern to. Shared by the recursive
/// [`infer_stmt`] and the non-recursive [`eval_stmt_one`]. A Java declaration
/// goes through [`check_java_assignment`], as every Java assignment context does.
/// Whether the initializer `init` of the Java `var` local `pat` declares
/// names that local, outside any lambda or class body in it.
fn var_initializer_reads_itself<'db>(
    ctx: &InferenceContext<'db>,
    pat: PatId<'db>,
    init: ExprId<'db>,
) -> bool {
    use vlie_hir::{HirNode, each_child};
    if !is_java(ctx) {
        return false;
    }
    let Pat::Bind { binding, .. } = ctx.bwsm.body.pats[pat] else {
        return false;
    };
    let mut work = vec![HirNode::Expr(init)];
    while let Some(node) = work.pop() {
        if let HirNode::Expr(e) = node {
            if matches!(
                ctx.bwsm.body.exprs[e],
                Expr::Lambda { .. } | Expr::NewAnonymous { .. }
            ) {
                continue;
            }
            if crate::refinements::resolve_local(e, &ctx.bwsm.body, ctx.scopes()) == Some(binding) {
                return true;
            }
        }
        each_child(&ctx.bwsm.body, node, |c| work.push(c));
    }
    false
}

/// Whether the Kotlin initializer `init` is a lambda whose type `init_ty` is
/// still the variable Case C deferred it with, and `declared` an interface no
/// Kotlin lambda converts to, a Kotlin one declared without `fun`: reports
/// the mismatch at the lambda (K08001) and leaves the variable unbound, since
/// binding it to `declared` would type the lambda as that interface. kotlinc
/// reports `val a: Measure = { value -> value.length }` so, with an actual
/// type of unknown parameter and result types.
fn deferred_lambda_meets_no_interface<'db>(
    ctx: &mut InferenceContext<'db>,
    init: ExprId<'db>,
    init_ty: &InferTy<'db>,
    declared: &InferTy<'db>,
) -> bool {
    let Expr::Lambda { params, .. } = &ctx.bwsm.body.exprs[init] else {
        return false;
    };
    let InferTy::Resolved(expected) = declared else {
        return false;
    };
    if matches!(
        ctx.table.shallow_resolve(init_ty.clone()),
        InferTy::Resolved(_)
    ) || !super::functional::takes_no_lambda(*expected, ctx)
    {
        return false;
    }
    let found = format!("({}) -> ???", vec!["???"; params.len()].join(", "));
    let want = ctx.type_printer().display_type(*expected);
    let range = ctx.expr_diagnostic_range(init);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KTypeMismatch,
            range,
            [
                smol_str::SmolStr::new(&found),
                smol_str::SmolStr::new(&want),
            ],
        ));
    true
}

/// Whether `ty` is a class type whose class declares type parameters.
pub(super) fn base_is_generic<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            !vlie_hir::class_type_params(ctx.db, ctx.view, *base).is_empty()
        }
        _ => false,
    }
}

fn let_binding_type<'db>(
    ctx: &mut InferenceContext<'db>,
    pat: Option<vlie_hir::PatId<'db>>,
    initializer: Option<ExprId<'db>>,
    declared_ty: Option<InferTy<'db>>,
    init_ty: Option<InferTy<'db>>,
) -> InferTy<'db> {
    match (declared_ty, init_ty) {
        (Some(d), Some(i)) => {
            // K12002: a `null` **literal** assigned to a non-null declared type.
            // This must be checked independently of the `is_assignable` gate
            // below: the subtype checker treats `Nothing?` (the null-literal type)
            // as bottom and thus assignable everywhere, so the mismatch block
            // never sees it. A literal `null` is unconditionally null — it can
            // never be smart-cast, narrowed by a `when`/`while (x != null)` guard,
            // or refined by a contract function — so this is sound with no
            // unmodeled-narrowing escape hatch. `Unknown` (Java platform type
            // `T!`) is excluded via the `NotNull` check, and a declared type
            // that doesn't resolve reports only that. Distinct from `K12001`
            // (nullable **call result**) in both emitter shape and quick-fix.
            if !is_java(ctx)
                && let InferTy::Resolved(expected) = &d
                && expected.nullability(ctx.db) == Nullability::NotNull
                && !matches!(expected.kind(ctx.db), TypeKind::Error)
                && let Some(init) = initializer
                && matches!(
                    ctx.bwsm.body.exprs[init],
                    Expr::Literal(vlie_hir::Literal {
                        kind: vlie_hir::LiteralKind::Null
                    })
                )
            {
                let expected = *expected;
                let range = ctx.expr_diagnostic_range(init);
                let want = ctx.type_printer().display_type(expected);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::KNullForNonNullType,
                        range,
                        [smol_str::SmolStr::new(&want)],
                    ));
                return d;
            }
            // K46001: a Java platform-type (`Unknown` nullability) initializer
            // silently forced into a non-null declared type. Checked
            // independently of the assignability gate below — `Unknown` is
            // always assignable to `NotNull` (the platform-type coercion
            // rule), so the mismatch branch never sees it.
            if !is_java(ctx)
                && let InferTy::Resolved(expected) = &d
                && expected.nullability(ctx.db) == Nullability::NotNull
                && let InferTy::Resolved(actual) = &i
                && actual.nullability(ctx.db) == Nullability::Unknown
                && let Some(init) = initializer
            {
                if platform_coercion_checked(ctx) {
                    let actual = *actual;
                    let range = ctx.expr_diagnostic_range(init);
                    let label = ctx.type_printer().display_type(actual);
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::KPlatformTypeCoercion,
                            range,
                            [smol_str::SmolStr::new(&label)],
                        ));
                }
                return d;
            }
            if is_java(ctx) {
                if let Some(init) = initializer {
                    check_java_assignment(ctx, init, &i, &d);
                }
                return d;
            }
            if let Some(init) = initializer
                && deferred_lambda_meets_no_interface(ctx, init, &i, &d)
            {
                return d;
            }
            // A lambda converts only to an interface Kotlin admits, a
            // `fun interface` or a Java one, so `val r: Plain = {}` against a
            // Kotlin interface declared without `fun` is a mismatch.
            if !ctx.table.unify(i.clone(), d.clone())
                && let (InferTy::Resolved(actual), InferTy::Resolved(expected)) = (&i, &d)
                && !SubtypeChecker::new(ctx.db, ctx.view)
                    .with_sam_rule(ctx.sam_rule())
                    .is_assignable(*actual, *expected)
            {
                let (actual, expected) = (*actual, *expected);
                // Kotlin: a mismatch attributable purely to nullability
                // (`String?` → `String`) belongs to theme 12 (NullabilityMismatch),
                // not theme 08 — skip it when the non-null forms are assignable, so
                // the nullability quick-fixes can attach there instead.
                let nullability_only = {
                    let a_nn = Type::new(ctx.db, actual.kind(ctx.db).clone(), Nullability::NotNull);
                    let e_nn =
                        Type::new(ctx.db, expected.kind(ctx.db).clone(), Nullability::NotNull);
                    SubtypeChecker::new(ctx.db, ctx.view)
                        .with_sam_rule(ctx.sam_rule())
                        .is_assignable(a_nn, e_nn)
                };
                // Kotlin: skip when either side's base **declares** type parameters
                // (`List`, `Map`, `Comparable`, a user generic). The
                // classpath-independent builtin decls do not model type-argument
                // subtyping, so an apparent mismatch involving a generic base is
                // unreliable — under-report until the Kotlin generic type model
                // lands (themes 09+). Simple non-generic types (`Int`, `String`,
                // `Boolean`, a user class) are unaffected.
                let uncertain_generic =
                    base_is_generic(ctx, actual) || base_is_generic(ctx, expected);
                // Either side's type tree carries an already-`Error`-typed
                // subterm — e.g. an unconstrained generic method type
                // parameter with no argument or expected-context to solve it
                // from (`private <T> Map<Integer, T> emptyInt()` called with
                // no args). Its printed form truncates deep enough
                // (`Tuple2<..., ...>`) that this often *displays* identically
                // to the declared side while structurally still carrying
                // `Error` several levels down — a real mismatch can't be told
                // apart from that poisoned-but-otherwise-fine case here, so
                // skip rather than report on an unknowable comparison.
                let nested_error = actual.has_error(ctx.db) || expected.has_error(ctx.db);
                if !nullability_only && !uncertain_generic && !nested_error {
                    let range = ctx.expr_diagnostic_range(initializer.expect("init present"));
                    let printer = ctx.type_printer();
                    let (found, want) =
                        (printer.display_type(actual), printer.display_type(expected));
                    // Kotlin has no implicit narrowing conversions — every
                    // non-nullability mismatch is a plain type mismatch (K08001).
                    let kind = vlie_common::DiagnosticKind::KTypeMismatch;
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            kind,
                            range,
                            [
                                smol_str::SmolStr::new(&found),
                                smol_str::SmolStr::new(&want),
                            ],
                        ));
                } else if nullability_only
                    && !uncertain_generic
                    && actual.nullability(ctx.db) == Nullability::Nullable
                    && matches!(
                        ctx.bwsm.body.exprs[initializer.expect("init present")],
                        vlie_hir::Expr::Call { .. }
                    )
                {
                    // K12001: a nullable **call result** assigned to a non-null slot.
                    // Restricting to a call RHS keeps this sound — a call result is
                    // never a stable expression, so Kotlin cannot smart-cast it, so
                    // no unmodeled narrowing (`when` guard, `while (x==null)`, contract
                    // functions) can make this a false positive. Stable-reference
                    // cases are deliberately under-reported until flow narrowing is
                    // fully modeled. `Unknown` (Java platform type `T!`) is excluded —
                    // that is `KPlatformTypeCoercion`'s job.
                    let range = ctx.expr_diagnostic_range(initializer.expect("init present"));
                    let printer = ctx.type_printer();
                    let (found, want) =
                        (printer.display_type(actual), printer.display_type(expected));
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::KNullabilityMismatch,
                            range,
                            [
                                smol_str::SmolStr::new(&found),
                                smol_str::SmolStr::new(&want),
                            ],
                        ));
                }
            } else if let InferTy::IntLiteral = &i
                && let InferTy::Resolved(target) = &d
                && let TypeKind::Primitive(
                    prim @ (PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char),
                ) = target.kind(ctx.db)
                && !narrowing_literal_fits(ctx, initializer.expect("init present"), *prim)
            {
                let target = *target;
                let range = ctx.expr_diagnostic_range(initializer.expect("init present"));
                let want = ctx.type_printer().display_type(target);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::LossyConversion,
                        range,
                        [smol_str::SmolStr::new("int"), smol_str::SmolStr::new(&want)],
                    ));
            }
            d
        }
        (Some(d), None) => d,
        (None, Some(i)) => {
            if is_java(ctx)
                && let Some(init) = initializer
                && var_initializer_is_non_denotable(ctx, init, &i)
            {
                // javac reports it at the variable's name, so the range is
                // the declaration's header (ADR-0531).
                let range = pat.map_or_else(
                    || ctx.expr_diagnostic_range(init),
                    |pat| ctx.local_header_range(pat),
                );
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::new(
                        vlie_common::DiagnosticKind::CannotInferLocalVariableType,
                        range,
                    ));
                InferTy::Resolved(Type::new_error(ctx.db))
            } else if is_java(ctx)
                && let InferTy::Resolved(t) = i
            {
                // A `var` declares the upward projection of its initializer's
                // type (JLS 14.4.1), so no capture names a variable's type.
                InferTy::Resolved(super::resolve::upward_projection(ctx.db, t))
            } else if is_java(ctx)
                && matches!(
                    i,
                    InferTy::IntLiteral
                        | InferTy::LongLiteral
                        | InferTy::FloatLiteral
                        | InferTy::DoubleLiteral
                )
            {
                // A literal's own type is the variable's, `int` for `1`, which
                // a later assignment converts to (JLS 14.4.1, 15.26).
                InferTy::Resolved(ctx.table.resolve_completely(i, None, ctx.db))
            } else {
                i
            }
        }
        (None, None) => ctx.table.fresh_var(),
    }
}

// ── Statements ───────────────────────────────────────────────────────────

/// Whether the file under inference is Java (vs. Kotlin).
pub(super) fn is_java(ctx: &InferenceContext<'_>) -> bool {
    matches!(ctx.file_import_map.language, vlie_common::Language::Java)
}

/// The type a local, `for` variable or resource declares, or `None` where
/// its type is inferred from the initializer. A Java `var` asks for
/// inference from the release that restricts it (JLS 14.4.1); below that
/// release it is a type name like any other (JLS 3.9), so the local takes
/// the type `var` names. `at` is where the declaration stands.
pub(super) fn declared_local_type<'a>(
    ctx: &InferenceContext<'_>,
    type_ref: Option<&'a vlie_def::TypeRef>,
    at: Option<rowan::TextSize>,
) -> Option<&'a vlie_def::TypeRef> {
    type_ref.filter(|tr| {
        if !is_java(ctx) {
            return true;
        }
        let restricted_var = tr.is_var()
            && vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db))
                .java
                .restricts_type_name("var");
        // A type a processor plugin names, Lombok's `val`, asks for the
        // initializer's type too (ADR-0687).
        !restricted_var && super::processor_facts::inferred_local(ctx, tr, at).is_none()
    })
}

/// Whether the K46001 platform-type coercion check runs here, counting one
/// execution when it does.
///
/// Called once the shared inference work has found a platform type forced to
/// non-null and only the report remains, so a configuration that turns K46001
/// off skips the report's type printing and counts nothing (REQ-3915).
pub(super) fn platform_coercion_checked(ctx: &InferenceContext<'_>) -> bool {
    let kind = vlie_common::DiagnosticKind::KPlatformTypeCoercion;
    let enabled = ctx.check_enabled(kind);
    if enabled {
        vlie_common::counters::record_check(kind);
    }
    enabled
}

/// K12004: a member access on a nullable receiver without `?.` or `!!`.
///
/// `access_expr` is the member-access expression (a `Call` with a receiver or a
/// `FieldAccess`); `receiver` is its receiver sub-expression, whose already-
/// inferred (and flow-narrowed) type decides the outcome. The diagnostic fires
/// only in Kotlin, only when the narrowed receiver type is `Nullable` — not
/// `NotNull` (a `!!`, a narrowing guard, or a non-null declaration), and not
/// `Unknown` (a Java platform type `T!`, which is `KPlatformTypeCoercion`'s
/// domain). Accesses that are the inner `call` of a `SafeCall` are skipped: the
/// `?.` already guards them even though the inner node still holds the nullable
/// receiver.
///
/// Gated on [`receiver_is_local`] (`REQ-9207` sound-subset gating) so enclosing
/// member properties do not report false positives where the forward walk does
/// not narrow member properties through `when` arms, boolean `require`/`check`
/// contracts, or `p ?: return`.
pub(super) fn check_unsafe_call<'db>(
    ctx: &mut InferenceContext<'db>,
    access_expr: ExprId<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
    name: &str,
) {
    // Skip synthetic desugar calls (no source range): a `for (x in xs)` lowers to
    // `xs.iterator()` / `.next()`, each carrying the real `xs` receiver, so without
    // this guard a nullable iterable would be flagged once per synthetic call. Only
    // user-written accesses are flagged; the desugared iterator/component cases are
    // deferred to their own dedicated checks.
    if ctx.safe_call_inner.contains(&access_expr)
        || ctx.expr_range(access_expr).is_empty()
        || !receiver_is_local(ctx, receiver)
    {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    if nullable_receiver_extension_in_scope(ctx, access_expr, name, recv_ty) {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KUnsafeCall,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// K12005: an operator convention (`+`, `<`, `[]`, `+=`, …) applied to a
/// nullable receiver. Kotlin desugars these to member calls (`a.plus(b)`,
/// `a.compareTo(b)`, `a.get(i)`), which — like any member call — are illegal on
/// a nullable receiver. `receiver` is the operator's left operand / base, whose
/// flow-narrowed type decides the outcome. Kotlin's `==`/`!=` are deliberately
/// **not** routed here: they desugar to a null-safe `equals` and are allowed on
/// nullable operands. An extension operator that accepts the nullable
/// receiver, as the standard library's `String?.plus(Any?)`, makes `operator`,
/// the call of `convention`, safe.
pub(super) fn check_unsafe_operator<'db>(
    ctx: &mut InferenceContext<'db>,
    operator: ExprId<'db>,
    convention: vlie_resolve::ConventionName,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    if nullable_receiver_extension_in_scope(ctx, operator, convention.as_str(), recv_ty) {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KUnsafeOperatorCall,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// K12006 / K17006: an implicit `invoke` (`g()`) on a value of nullable
/// function type.
///
/// The callee is a bare name that resolves to a local binding (`binding`).
/// `Expr::Call` has no separate callee `ExprId` for a bare call, so this is the
/// only site that narrows/checks the callee's stability — the ordinary local
/// read checks in `resolve::local_smartcast` never run for it, matching
/// kotlinc's FIR treating `SMARTCAST_IMPOSSIBLE_ON_IMPLICIT_INVOKE_RECEIVER` as
/// a distinct factory from plain-read `SMARTCAST_IMPOSSIBLE`.
///
/// - If the flow-narrowed type is still `Nullable`, invoking it implicitly is
///   unsafe outright: K12006 (`g?.invoke()`/`g!!()` required).
/// - If narrowing did reach non-null, but only because the binding is a
///   captured-and-reassigned `var` ([`InferenceContext::captured_mutable_locals`]),
///   the narrowing cannot be trusted at the call site: K17006.
/// - Otherwise the call is sound; no diagnostic.
pub(super) fn check_unsafe_implicit_invoke<'db>(
    ctx: &mut InferenceContext<'db>,
    call_expr: ExprId<'db>,
    binding: vlie_hir::BindingId<'db>,
) {
    if is_java(ctx) {
        return;
    }
    let InferTy::Resolved(base) = ctx
        .binding_types
        .get(&binding)
        .cloned()
        .unwrap_or(ctx.error_ty())
    else {
        return;
    };
    let narrowed = ctx.refinements.narrowed_type(binding, base, ctx.db);
    if !matches!(narrowed.kind(ctx.db), TypeKind::Function { .. }) {
        return;
    }
    if narrowed.nullability(ctx.db) == Nullability::Nullable {
        let display = ctx.type_printer().display_type(narrowed);
        let range = ctx.expr_diagnostic_range(call_expr);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KUnsafeImplicitInvokeCall,
                range,
                [smol_str::SmolStr::new(&display)],
            ));
        return;
    }
    if base.nullability(ctx.db) == Nullability::Nullable
        && ctx.captured_mutable_locals.contains(&binding)
    {
        let display = ctx.type_printer().display_type(narrowed);
        let name = ctx.bwsm.body.bindings[binding].name.clone();
        let range = ctx.expr_diagnostic_range(call_expr);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KSmartcastImpossibleOnImplicitInvokeReceiver,
                range,
                [smol_str::SmolStr::new(&display), name],
            ));
    }
}

/// K12008: an infix function call (`a to2 b`) targets a nullable receiver.
/// Infix calls desugar to an ordinary `Expr::Call` with no HIR-level tag, so
/// callers distinguish them from a plain dot-call by the CST node kind
/// (`KT_INFIX_EXPR`) before choosing between this and [`check_unsafe_call`] —
/// exactly one of the two fires per call, never both. Like
/// [`check_unsafe_call`], it leaves a call alone that an in-scope extension
/// accepting a nullable receiver can answer.
pub(super) fn check_unsafe_infix_call<'db>(
    ctx: &mut InferenceContext<'db>,
    call_expr: ExprId<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
    name: &str,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    if nullable_receiver_extension_in_scope(ctx, call_expr, name, recv_ty) {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KUnsafeInfixCall,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// K12009: a `for`-loop iterates a nullable expression.
///
/// `for (x in xs)` desugars to a synthetic `xs.iterator()` call carrying no
/// CST pointer (see [`super::call::infer_call_combine`]'s call site); this is
/// invoked with that synthetic call's real-range receiver (`xs`) directly,
/// rather than the synthetic call's own (absent) range, so the diagnostic
/// anchors on the user-written iterable expression.
pub(super) fn check_iterator_on_nullable<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KIteratorOnNullable,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// K12010: a destructuring declaration (`val (a, b) = p`) is applied to a
/// nullable value.
///
/// `p`'s `componentN()` calls are synthesized with no CST pointer (see
/// [`super::call::infer_call_combine`]'s call site); this is invoked with
/// each synthetic call's real-range receiver (`p`) directly. `p` must be a
/// local binding — a `for ((a, b) in pairs)` destructuring receiver is itself
/// a synthetic `iter.next()` call, not a local, so it is left to
/// [`check_iterator_on_nullable`] on the underlying iterable instead.
pub(super) fn check_component_on_nullable<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    if nullable_receiver_display(ctx, recv_ty).is_none() {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::new(
            vlie_common::DiagnosticKind::KComponentFunctionOnNullable,
            range,
        ));
}

/// K12011: a bound callable reference (`s::length`) is taken on a nullable
/// receiver.
pub(super) fn check_unsafe_callable_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !receiver_is_local(ctx, receiver) {
        return;
    }
    let Some(display) = nullable_receiver_display(ctx, recv_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KUnsafeCallableReference,
            range,
            [smol_str::SmolStr::new(&display)],
        ));
}

/// Whether `receiver` resolves to a parameter or local variable.
fn receiver_is_local<'db>(ctx: &InferenceContext<'db>, receiver: ExprId<'db>) -> bool {
    crate::refinements::resolve_local(receiver, &ctx.bwsm.body, ctx.scopes()).is_some()
}

/// Whether an extension visible at this access accepts the nullable receiver.
fn nullable_receiver_extension_in_scope<'db>(
    ctx: &InferenceContext<'db>,
    access_expr: ExprId<'db>,
    name: &str,
    recv_ty: &InferTy<'db>,
) -> bool {
    use vlie_resolve::ResolvedName;

    let InferTy::Resolved(actual) = recv_ty else {
        return false;
    };
    // Kotlin overload resolution requires the actual receiver to conform to
    // the extension receiver. An unrelated nullable overload cannot make an
    // unsafe access safe just because the two declarations share a name.
    let accepts = |fim: &vlie_resolve::FileImportMap<'db>, receiver: &vlie_def::TypeRef| {
        let declared = crate::context::resolve_type_ref_impl(ctx.db, fim, receiver);
        !matches!(declared.kind(ctx.db), TypeKind::Error)
            && declared.nullability(ctx.db) != Nullability::NotNull
            && SubtypeChecker::new(ctx.db, ctx.view).is_subtype(*actual, declared)
    };
    let unbounded_parameter = super::extension::is_type_parameter;
    if super::resolve::file_extension_receivers_named(ctx, name)
        .iter()
        .any(|receiver| accepts(ctx.fim(), receiver))
    {
        return true;
    }
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&access_expr)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);
    vlie_resolve::resolve_name_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        vlie_resolve::Namespace::Value,
        &crate::InferredSupertypes,
    )
    .iter()
    .any(|candidate| match candidate {
        ResolvedName::TopLevelFn { file, item_index } => {
            ctx.db.lookup_file(*file).is_some_and(|sf| {
                let Some(vlie_def::Item::Function(f)) =
                    ctx.declarations(sf).items.get(*item_index as usize)
                else {
                    return false;
                };
                f.receiver_type.as_ref().is_some_and(|receiver| {
                    let fim = vlie_resolve::file_import_map(ctx.db, sf);
                    accepts(&fim, receiver)
                        || f.type_params.iter().any(|param| {
                            param.bounds.is_empty() && unbounded_parameter(receiver, &param.name)
                        })
                })
            })
        }
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            let decl = ctx.type_decl(*owner);
            decl.kotlin_receiver_type(*member_index)
                .is_some_and(|receiver| {
                    accepts(ctx.fim(), &receiver)
                        || decl
                            .kotlin_type_parameters(*member_index)
                            .is_some_and(|params| {
                                params.iter().any(|param| {
                                    param.bounds.is_empty()
                                        && unbounded_parameter(&receiver, &param.name)
                                })
                            })
                })
        }
        _ => false,
    })
}

/// Display a resolved nullable Kotlin receiver.
fn nullable_receiver_display<'db>(
    ctx: &InferenceContext<'db>,
    recv_ty: &InferTy<'db>,
) -> Option<String> {
    if is_java(ctx) {
        return None;
    }
    let InferTy::Resolved(t) = recv_ty else {
        return None;
    };
    if t.nullability(ctx.db) != Nullability::Nullable
        || matches!(t.kind(ctx.db), TypeKind::Never | TypeKind::Error)
    {
        return None;
    }
    Some(ctx.type_printer().display_type(*t))
}

/// Whether `init` is an initializer that leaves a Java `var` declaration with
/// no denotable type to infer, per JLS §14.4.1.
///
/// These are the standalone/poly expressions that require a target type
/// (`null`, a lambda, a method reference, an array initializer) plus a `void`
/// result. Each is a distinct javac `cant.infer.local.var.type` trigger.
fn var_initializer_is_non_denotable<'db>(
    ctx: &InferenceContext<'db>,
    init: ExprId<'db>,
    init_ty: &InferTy<'db>,
) -> bool {
    match &ctx.bwsm.body.exprs[init] {
        Expr::Literal(lit) => matches!(lit.kind, vlie_hir::LiteralKind::Null),
        Expr::Lambda { .. } | Expr::MethodRef { .. } | Expr::ArrayInit { .. } => true,
        // A `void`-returning call (`var x = sysoutPrintln();`) has no value type.
        _ => matches!(
            init_ty,
            InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Unit)
        ),
    }
}

// ── Patterns ─────────────────────────────────────────────────────────────

pub(super) fn infer_pat<'db>(
    ctx: &mut InferenceContext<'db>,
    pat_id: PatId<'db>,
    ty: InferTy<'db>,
) {
    let pat = ctx.bwsm.body.pats[pat_id].clone();
    match pat {
        Pat::Missing | Pat::Wild => {}
        Pat::Bind { binding, subpat } => {
            ctx.binding_types.insert(binding, ty.clone());
            if let Some(s) = subpat {
                infer_pat(ctx, s, ty);
            }
        }
        Pat::Literal(e) => {
            super::resolve::check_when_shorthand_ambiguity(ctx, e, &ty);
            // A Java classic `switch` case label (`case SINGLE:`) lowers to a
            // bare `Pat::Literal` wrapping a `Path` expression — JLS §14.11.1
            // resolves that name against the switch's own scrutinee enum
            // type, not the ordinary scope chain, so evaluating it through
            // the normal `infer_expr` bare-name resolution (which knows
            // nothing about this context) reported every cross-file enum
            // constant as unresolved (`file_declares_enum_constant_named`
            // only ever sees enum declarations in the *current* file).
            // Resolving it directly against the scrutinee's real type first
            // sidesteps that gap entirely instead of widening the file-scoped
            // fallback's search radius.
            if is_java(ctx)
                && let Expr::Path(path) = &ctx.bwsm.body.exprs[e]
                && let [name] = path.segments.as_ref()
                && let InferTy::Resolved(scrutinee_ty) = &ty
                && let TypeKind::Applied { base: tid, .. } = scrutinee_ty.kind(ctx.db)
                && super::resolve::type_declares_enum_constant(ctx, *tid, name.as_str())
            {
                ctx.in_progress.record_expr(e, ty);
                return;
            }
            infer_expr(ctx, e);
            if is_java(ctx) {
                check_case_constant(ctx, e, &ty);
                super::switch_labels::check_case_label(ctx, e, &ty);
            }
        }
        Pat::TypeTest {
            type_ref, binding, ..
        } => {
            // JLS 14.30.1: a `var` component pattern takes the type of the
            // record component it matches, which the enclosing record
            // pattern passes as `ty`.
            let narrow_ty = if type_ref.is_var() {
                ty.clone()
            } else {
                let resolved = super::resolve::resolve_type_ref_in_body_scope(
                    ctx,
                    &type_ref,
                    ctx.pat_position(pat_id),
                );
                if is_java(ctx)
                    && vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db))
                        .java_preview
                {
                    check_primitive_inconvertible(ctx, ctx.pat_range(pat_id), &ty, resolved);
                }
                InferTy::Resolved(resolved)
            };
            if let Some(b) = binding {
                ctx.binding_types.insert(b, narrow_ty);
            }
        }
        Pat::Destructure { type_ref, fields } => {
            let fields: Vec<_> = fields.to_vec();
            let components = type_ref.as_ref().and_then(|t| {
                super::resolve::record_component_types(ctx, t, &ty, ctx.pat_position(pat_id))
            });
            if is_java(ctx)
                && let Some(type_ref) = type_ref.as_ref()
            {
                check_record_pattern(
                    ctx,
                    pat_id,
                    type_ref,
                    &ty,
                    components.as_deref(),
                    fields.len(),
                );
            }
            let components = components.filter(|c| c.len() == fields.len());
            for (i, f) in fields.into_iter().enumerate() {
                let field_ty = match components.as_ref().and_then(|c| c.get(i)) {
                    Some(t) => {
                        ctx.record_component_types.insert(f, *t);
                        InferTy::Resolved(*t)
                    }
                    None => ctx.table.fresh_var(),
                };
                infer_pat(ctx, f, field_ty);
            }
        }
        Pat::Or(pats) => {
            let pats: Vec<_> = pats.to_vec();
            for p in pats {
                infer_pat(ctx, p, ty.clone());
            }
        }
        Pat::Path(_) => {}
    }
}

/// The errors of a Java record pattern's own form (JLS 14.30.1): its type
/// written `var`, its type a class that isn't a record, a number of nested
/// patterns other than the record's number of components, and a raw generic
/// record whose type arguments `matched`, the type it matches, can't infer
/// (JLS 18.5.5), each reported at the pattern. `components` are the record's
/// component types, when its type resolves to a record.
fn check_record_pattern<'db>(
    ctx: &mut InferenceContext<'db>,
    pat: PatId<'db>,
    type_ref: &vlie_def::TypeRef,
    matched: &InferTy<'db>,
    components: Option<&[Type<'db>]>,
    nested: usize,
) {
    use smol_str::SmolStr;
    let range = ctx.pat_range(pat);
    if range.is_empty() {
        return;
    }
    if type_ref.is_var() {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::new(
                vlie_common::DiagnosticKind::DeconstructionPatternVarNotAllowed,
                range,
            ));
        return;
    }
    if let Some(components) = components {
        if components.len() != nested {
            let printer = ctx.type_printer();
            let declared = components
                .iter()
                .map(|t| printer.display_type(*t))
                .collect::<Vec<_>>()
                .join(", ");
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::IncorrectNumberOfNestedPatterns,
                    range,
                    [SmolStr::new(&declared), SmolStr::new(nested.to_string())],
                ));
        }
        return;
    }
    let at = Some(range.start());
    if record_pattern_infers(ctx, type_ref, matched, at) == Some(false) {
        let name = ctx
            .type_printer()
            .display_type(super::resolve::resolve_type_ref_in_body_scope(
                ctx, type_ref, at,
            ));
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::PatternTypeCannotInfer,
                range,
                [SmolStr::new(&name)],
            ));
        // With no type arguments inferred the type stays raw, a raw use the
        // semantic check leaves to this one (JLS 4.8).
        if ctx.check_enabled(vlie_common::DiagnosticKind::RawTypeUse) {
            vlie_common::counters::record_check(vlie_common::DiagnosticKind::RawTypeUse);
            let record = super::resolve::resolve_type_ref_in_body_scope(ctx, type_ref, at);
            if let TypeKind::Applied { base, .. } = record.kind(ctx.db) {
                let fqn = base.fqn(ctx.db);
                let classes = fqn.class_path.join(".");
                let qualified = if fqn.package.is_empty() {
                    classes
                } else {
                    format!("{}.{classes}", fqn.package)
                };
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::with_args(
                        vlie_common::DiagnosticKind::RawTypeUse,
                        range,
                        [SmolStr::new(qualified)],
                    ));
            }
        }
        return;
    }
    let record = super::resolve::resolve_type_ref_in_body_scope(ctx, type_ref, at);
    let TypeKind::Applied { base, .. } = record.kind(ctx.db) else {
        return;
    };
    // Only a type whose declaration is known and is no record: an
    // unresolved or local one is left alone.
    if matches!(
        ctx.type_decl(*base).kind(ctx.db),
        vlie_def::DeclKind::Class
            | vlie_def::DeclKind::ValueClass
            | vlie_def::DeclKind::Interface
            | vlie_def::DeclKind::FunInterface
            | vlie_def::DeclKind::Enum
            | vlie_def::DeclKind::AnnotationDecl
    ) {
        let name = ctx.type_printer().display_type(record);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::DeconstructionPatternOnlyRecords,
                range,
                [SmolStr::new(&name)],
            ));
    }
}

/// JLS 18.5.5: whether the type arguments of the raw generic record pattern
/// type `type_ref` infer from `matched`, the type the pattern matches. The
/// record's supertype of `matched`'s class equates each type parameter it
/// names bare as an argument with `matched`'s argument there; an argument
/// equated twice alike, or with a type outside the parameter's bounds,
/// fails. `None` where this can't tell: a parameterized or non-generic
/// pattern type, a `matched` with no class of the record's supertypes, or
/// bounds that can't be read. `at` is where the pattern stands.
fn record_pattern_infers<'db>(
    ctx: &InferenceContext<'db>,
    type_ref: &vlie_def::TypeRef,
    matched: &InferTy<'db>,
    at: Option<rowan::TextSize>,
) -> Option<bool> {
    let record = super::resolve::resolve_type_ref_in_body_scope(ctx, type_ref, at);
    let TypeKind::Applied { base, args, .. } = record.kind(ctx.db) else {
        return None;
    };
    let count = vlie_hir::class_type_params(ctx.db, ctx.view, *base).len();
    if !args.is_empty() || count == 0 {
        return None;
    }
    let InferTy::Resolved(matched) = matched else {
        return None;
    };
    let TypeKind::Applied {
        base: matched_base,
        args: matched_args,
        ..
    } = matched.kind(ctx.db)
    else {
        return None;
    };
    if matched_base == base {
        return None;
    }
    let generic = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: (0..count)
                .map(|i| {
                    vlie_types::TypeArg::Invariant(Type::new(
                        ctx.db,
                        TypeKind::TypeParam {
                            owner: *base,
                            index: i as u16,
                        },
                        Nullability::NotNull,
                    ))
                })
                .collect(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let supertype = crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, generic)
        .iter()
        .copied()
        .find(
            |s| matches!(s.kind(ctx.db), TypeKind::Applied { base, .. } if base == matched_base),
        )?;
    let TypeKind::Applied {
        args: super_args, ..
    } = supertype.kind(ctx.db)
    else {
        return None;
    };
    let mut equated: Vec<Option<Type<'db>>> = vec![None; count];
    for (super_arg, matched_arg) in super_args.iter().zip(matched_args.iter()) {
        let (vlie_types::TypeArg::Invariant(param), vlie_types::TypeArg::Invariant(actual)) =
            (super_arg, matched_arg)
        else {
            continue;
        };
        let TypeKind::TypeParam { owner, index } = param.kind(ctx.db) else {
            continue;
        };
        // A capture in the matched type is an inference variable of its own
        // here (javac's `Infer.instantiatePatternType`), which constrains
        // nothing this check reads.
        if owner != base
            || actual.has_error(ctx.db)
            || matches!(actual.kind(ctx.db), TypeKind::Captured { .. })
        {
            continue;
        }
        let slot = equated.get_mut(usize::from(*index))?;
        match slot {
            Some(earlier)
                if earlier.with_nullability_stripped(ctx.db)
                    != actual.with_nullability_stripped(ctx.db) =>
            {
                return Some(false);
            }
            Some(_) => {}
            None => *slot = Some(*actual),
        }
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    for (index, actual) in equated.iter().enumerate() {
        let Some(actual) = actual else { continue };
        let bounds =
            crate::declared_bounds::declared_bound_types(ctx.db, ctx.view, *base, index as u16)?;
        for bound in bounds {
            if bound.has_error(ctx.db) || names_type_variable(ctx.db, bound) {
                return None;
            }
            if !checker.is_subtype(*actual, bound) {
                return Some(false);
            }
        }
    }
    Some(true)
}

/// Whether `ty` names a type variable anywhere in it.
fn names_type_variable<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    match ty.kind(db) {
        TypeKind::TypeParam { .. } => true,
        TypeKind::Applied { args, outer, .. } => {
            args.iter().any(|a| match a {
                vlie_types::TypeArg::Invariant(t)
                | vlie_types::TypeArg::Covariant(t)
                | vlie_types::TypeArg::Contravariant(t) => names_type_variable(db, *t),
                vlie_types::TypeArg::Star => false,
            }) || outer.is_some_and(|o| names_type_variable(db, o))
        }
        TypeKind::Array(elem) => names_type_variable(db, *elem),
        TypeKind::Intersection(parts) => parts.iter().any(|p| names_type_variable(db, *p)),
        _ => false,
    }
}

/// A constant case label must be assignment compatible with its switch's
/// selector type (JLS 14.11.1), which javac checks as it checks an
/// initializer: `case 300:` on a `byte` and `case 1L:` on an `int` are
/// `J08002`, and `case 1:` on a `String` is `J08001`.
///
/// A boxed selector is a reference target, so every failure on it is
/// `J08001`. A `Byte`, `Short` or `Character` takes an integral constant
/// that fits its unboxed type (JLS 5.2), and an `Integer` takes only an
/// `int`, because boxing never follows a widening: `case 'a':` on an
/// `Integer` is `J08001`.
fn check_case_constant<'db>(
    ctx: &mut InferenceContext<'db>,
    label: ExprId<'db>,
    selector: &InferTy<'db>,
) {
    use smol_str::SmolStr;
    use vlie_types::constant::Constant;
    let Some(value) = vlie_resolve::constant::constant_value(ctx.db, ctx.func, label) else {
        return;
    };
    let Some(selector_operand) = java_operand(ctx.db, selector) else {
        return;
    };
    let label_name = match value.primitive() {
        Some(p) => SmolStr::new(primitive_name(p)),
        None => SmolStr::new("String"),
    };
    use vlie_types::constant::Operand as O;
    let sub_int = matches!(
        value,
        Constant::Byte(_) | Constant::Short(_) | Constant::Char(_) | Constant::Int(_)
    );
    let java_preview =
        vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db)).java_preview;
    let (kind, want) = match selector_operand {
        O::Boxed(p)
            if matches!(
                p,
                PrimitiveType::Byte
                    | PrimitiveType::Short
                    | PrimitiveType::Char
                    | PrimitiveType::Int
            ) =>
        {
            let fits = match p {
                PrimitiveType::Int => matches!(value, Constant::Int(_)),
                _ => sub_int && value.fits(p),
            };
            if fits {
                return;
            }
            let boxed = p.boxed_class_name();
            let simple = boxed.rsplit('.').next().unwrap_or(boxed);
            (
                vlie_common::DiagnosticKind::TypeMismatch,
                SmolStr::new(simple),
            )
        }
        O::Boxed(p) if java_preview => {
            if value.primitive() == Some(p) {
                return;
            }
            let boxed = p.boxed_class_name();
            let simple = boxed.rsplit('.').next().unwrap_or(boxed);
            (
                vlie_common::DiagnosticKind::TypeMismatch,
                SmolStr::new(simple),
            )
        }
        O::Primitive(p)
            if matches!(
                p,
                PrimitiveType::Byte
                    | PrimitiveType::Short
                    | PrimitiveType::Char
                    | PrimitiveType::Int
            ) =>
        {
            if sub_int && (p == PrimitiveType::Int || value.fits(p)) {
                return;
            }
            let lossy = matches!(
                value,
                Constant::Byte(_)
                    | Constant::Short(_)
                    | Constant::Char(_)
                    | Constant::Int(_)
                    | Constant::Long(_)
                    | Constant::Float(_)
                    | Constant::Double(_)
            );
            let kind = if lossy {
                vlie_common::DiagnosticKind::LossyConversion
            } else {
                vlie_common::DiagnosticKind::TypeMismatch
            };
            (kind, SmolStr::new(primitive_name(p)))
        }
        O::Primitive(p) if java_preview => {
            if value.primitive() == Some(p) {
                return;
            }
            // A widening constant (`case 1` on `long`/`float`/`double`,
            // `case 1L` on `float`/`double`, `case 1.0f` on `double`) is
            // reported by `switch_labels::check_case_label` as J22013
            // (`constant.label.not.compatible`), not a type/lossy error.
            if value
                .primitive()
                .is_some_and(|q| crate::subtype_checker::primitives::can_widen_primitive(q, p))
            {
                return;
            }
            let lossy = p != PrimitiveType::Boolean
                && value
                    .primitive()
                    .is_some_and(|q| q != PrimitiveType::Boolean);
            let kind = if lossy {
                vlie_common::DiagnosticKind::LossyConversion
            } else {
                vlie_common::DiagnosticKind::TypeMismatch
            };
            (kind, SmolStr::new(primitive_name(p)))
        }
        O::String if !matches!(value, Constant::String(_)) => (
            vlie_common::DiagnosticKind::TypeMismatch,
            SmolStr::new("String"),
        ),
        _ => return,
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            ctx.expr_diagnostic_range(label),
            [label_name, want],
        ));
}

fn primitive_name(p: PrimitiveType) -> &'static str {
    match p {
        PrimitiveType::Boolean => "boolean",
        PrimitiveType::Byte => "byte",
        PrimitiveType::Short => "short",
        PrimitiveType::Char => "char",
        PrimitiveType::Int => "int",
        PrimitiveType::Long => "long",
        PrimitiveType::Float => "float",
        PrimitiveType::Double => "double",
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────

/// A raw (empty-args) reference to a generic class or interface, filled in
/// with its own declared type parameters as identity placeholders — a no-op
/// for a non-generic type or one that already carries arguments. See
/// [`lub_infer`]'s call site for why this exists.
fn fill_identity_args_if_raw<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = ty.kind(ctx.db) else {
        return ty;
    };
    if !args.is_empty() {
        return ty;
    }
    let type_param_count = vlie_hir::class_type_params(ctx.db, ctx.view, *base).len();
    if type_param_count == 0 {
        return ty;
    }
    let identity_args: Box<[TypeArg<'db>]> = (0..type_param_count as u16)
        .map(|index| {
            TypeArg::Invariant(Type::new(
                ctx.db,
                TypeKind::TypeParam {
                    owner: *base,
                    index,
                },
                Nullability::Unknown,
            ))
        })
        .collect();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: identity_args,
            outer: *outer,
        },
        ty.nullability(ctx.db),
    )
}

/// Least upper bound of two InferTy values.
/// Materialize a Java conditional operand for JLS 15.25.3 reference LUB:
/// numeric literals and primitive types box to their wrapper classes.
fn box_for_java_reference_lub<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: &InferTy<'db>,
) -> Option<Type<'db>> {
    match ty {
        InferTy::IntLiteral => Some(crate::subtype_checker::primitives::boxed_type(
            PrimitiveType::Int,
            db,
            view,
        )),
        InferTy::LongLiteral => Some(crate::subtype_checker::primitives::boxed_type(
            PrimitiveType::Long,
            db,
            view,
        )),
        InferTy::FloatLiteral => Some(crate::subtype_checker::primitives::boxed_type(
            PrimitiveType::Float,
            db,
            view,
        )),
        InferTy::DoubleLiteral => Some(crate::subtype_checker::primitives::boxed_type(
            PrimitiveType::Double,
            db,
            view,
        )),
        InferTy::Resolved(t) => match as_primitive(*t, db) {
            Some(p) => Some(crate::subtype_checker::primitives::boxed_type(p, db, view)),
            None => Some(*t),
        },
        InferTy::Var(_) => None,
    }
}

/// The wrapper type both operands of a conditional name, when they are the same
/// wrapper class (JLS 15.25 Tables A and B: `Boolean`/`Boolean`,
/// `Integer`/`Integer`, ... have that wrapper type, with no unboxing).
///
/// The operands are compared by wrapper class, not by `InferTy` identity: types
/// are interned on kind and nullability, so a `Boolean` narrowed non-null by
/// `b == null` and an unannotated `Boolean.FALSE` are the same class but
/// distinct values. The result keeps the wrapper class and joins the operands'
/// nullability the way reference `lub` does (`Nullable` if either is).
fn same_wrapper_class<'db>(
    ctx: &InferenceContext<'db>,
    a: &InferTy<'db>,
    b: &InferTy<'db>,
) -> Option<InferTy<'db>> {
    let wrapper = |ty: &InferTy<'db>| match ty {
        InferTy::Resolved(t) => match t.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                crate::castability::boxed_primitive_of(ctx.db, *base).map(|p| (p, *t))
            }
            _ => None,
        },
        _ => None,
    };
    let (pa, ta) = wrapper(a)?;
    let (pb, tb) = wrapper(b)?;
    if pa != pb {
        return None;
    }
    let nullability = if [ta, tb]
        .iter()
        .any(|t| t.nullability(ctx.db) == Nullability::Nullable)
    {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    Some(InferTy::Resolved(Type::new(
        ctx.db,
        ta.kind(ctx.db).clone(),
        nullability,
    )))
}

/// JLS 15.25 conditional expression typing (`cond ? then_expr : else_expr`):
///
/// - Boolean conditional (15.25.1, Table 15.25-A): both operands are `boolean`
///   or `Boolean` -> `boolean` (or `Boolean` when both are of class `Boolean`).
/// - Numeric conditional (15.25.2, Table 15.25-B): both operands are numeric
///   primitives, boxed numeric wrappers, or numeric literals. Equal primitive
///   types stay that type; `byte` + `short` yields `short`; a narrow type
///   (`byte`/`short`/`char`, primitive or boxed) paired with a constant `int`
///   expression whose value fits that narrow type yields the narrow type;
///   otherwise binary numeric promotion (`double`/`float`/`long`/`int`) applies.
///   Two operands of one wrapper class keep that wrapper type.
/// - Reference conditional (15.25.3): any primitive or numeric literal operand
///   boxes to its wrapper class before computing JLS 4.10.4 `lub`.
fn java_conditional_type<'db>(
    ctx: &mut InferenceContext<'db>,
    then_expr: ExprId<'db>,
    a: InferTy<'db>,
    else_expr: ExprId<'db>,
    b: InferTy<'db>,
) -> InferTy<'db> {
    if a == b {
        return a;
    }
    if let Some(wrapper) = same_wrapper_class(ctx, &a, &b) {
        return wrapper;
    }
    if let (Some(pa), Some(pb)) = (
        unboxed_primitive_infer(ctx.db, &a),
        unboxed_primitive_infer(ctx.db, &b),
    ) && matches!(pa, PrimitiveType::Boolean) == matches!(pb, PrimitiveType::Boolean)
    {
        if matches!(pa, PrimitiveType::Boolean) {
            return InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean));
        }
        // JLS 15.25.2 Table 15.25-B: narrow (byte/short/char, primitive or
        // boxed) + constant int expression fitting the narrow type -> narrow.
        let is_int_expr = |ty: &InferTy<'db>| {
            matches!(ty, InferTy::IntLiteral)
                || matches!(ty, InferTy::Resolved(t) if as_primitive(*t, ctx.db) == Some(PrimitiveType::Int))
        };
        if matches!(
            pa,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
        ) && is_int_expr(&b)
            && vlie_resolve::constant::constant_value(ctx.db, ctx.func, else_expr)
                .is_some_and(|c| c.fits(pa))
        {
            return InferTy::Resolved(Type::new_primitive(ctx.db, pa));
        }
        if matches!(
            pb,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
        ) && is_int_expr(&a)
            && vlie_resolve::constant::constant_value(ctx.db, ctx.func, then_expr)
                .is_some_and(|c| c.fits(pb))
        {
            return InferTy::Resolved(Type::new_primitive(ctx.db, pb));
        }
        if let Some(promoted) =
            crate::subtype_checker::primitives::common_primitive_widening(pa, pb)
        {
            return InferTy::Resolved(Type::new_primitive(ctx.db, promoted));
        }
    }
    lub_infer(ctx, a, b)
}

pub(super) fn lub_infer<'db>(
    ctx: &mut InferenceContext<'db>,
    a: InferTy<'db>,
    b: InferTy<'db>,
) -> InferTy<'db> {
    // If both are the same, trivial.
    if a == b {
        return a;
    }
    // Two operands of one wrapper class keep that wrapper type.
    if is_java(ctx)
        && let Some(wrapper) = same_wrapper_class(ctx, &a, &b)
    {
        return wrapper;
    }
    // JLS §15.25 classifies a conditional or switch expression from its
    // operand types before any target type: when both operands are convertible
    // to a primitive of the same family (including numeric literals), it is a
    // boolean (Table 15.25-A) or numeric (Table 15.25-B) form.
    if is_java(ctx)
        && let (Some(pa), Some(pb)) = (
            unboxed_primitive_infer(ctx.db, &a),
            unboxed_primitive_infer(ctx.db, &b),
        )
        && matches!(pa, PrimitiveType::Boolean) == matches!(pb, PrimitiveType::Boolean)
    {
        return if matches!(pa, PrimitiveType::Boolean) {
            InferTy::Resolved(Type::new_primitive(ctx.db, PrimitiveType::Boolean))
        } else if let Some(promoted) =
            crate::subtype_checker::primitives::common_primitive_widening(pa, pb)
        {
            InferTy::Resolved(Type::new_primitive(ctx.db, promoted))
        } else {
            InferTy::Resolved(Type::new_primitive(
                ctx.db,
                crate::subtype_checker::primitives::binary_numeric_promotion(pa, pb),
            ))
        };
    }
    // When null and a diverging arm meet, null is the only possible value.
    if is_never(ctx, &a) {
        return b;
    }
    if is_never(ctx, &b) {
        return a;
    }
    match (&a, &b) {
        // If one is Never, the other wins — except in Java when the `Never`
        // branch is the `null` type (`Nullability::Nullable`), in which case
        // JLS §15.25.3 boxes a primitive other branch (`cond ? longVal : null`
        // has type `java.lang.Long`, not `long`).
        (InferTy::Resolved(ta), _) if matches!(ta.kind(ctx.db), TypeKind::Never) => {
            if is_java(ctx)
                && let Some(boxed) = box_for_java_reference_lub(ctx.db, ctx.view, &b)
            {
                return InferTy::Resolved(boxed);
            }
            return b;
        }
        (_, InferTy::Resolved(tb)) if matches!(tb.kind(ctx.db), TypeKind::Never) => {
            if is_java(ctx)
                && let Some(boxed) = box_for_java_reference_lub(ctx.db, ctx.view, &a)
            {
                return InferTy::Resolved(boxed);
            }
            return a;
        }
        // Unify variables.
        (InferTy::Var(_), _) => {
            ctx.table.unify(a.clone(), b.clone());
            return a;
        }
        (_, InferTy::Var(_)) => {
            ctx.table.unify(a.clone(), b.clone());
            return b;
        }
        _ => {}
    }
    let resolved_pair = if is_java(ctx) {
        box_for_java_reference_lub(ctx.db, ctx.view, &a)
            .zip(box_for_java_reference_lub(ctx.db, ctx.view, &b))
    } else if let (InferTy::Resolved(ta), InferTy::Resolved(tb)) = (&a, &b) {
        Some((*ta, *tb))
    } else {
        None
    };
    if let Some((ta, tb)) = resolved_pair {
        let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
        if checker.is_subtype(tb, ta) {
            return InferTy::Resolved(ta);
        }
        if checker.is_subtype(ta, tb) {
            return InferTy::Resolved(tb);
        }
        let ta = fill_identity_args_if_raw(ctx, ta);
        let tb = fill_identity_args_if_raw(ctx, tb);
        // A Java reference conditional's type is the lub of JLS 4.10.4.
        return if is_java(ctx) {
            InferTy::Resolved(checker.jls_lub(&[ta, tb]))
        } else {
            InferTy::Resolved(checker.common_supertype(ta, tb))
        };
    }
    a
}

pub(super) fn strip_nullable_infer<'db>(
    ty: InferTy<'db>,
    db: &'db dyn vlie_salsa::Db,
) -> InferTy<'db> {
    match ty {
        InferTy::Resolved(t) => {
            let kind = t.kind(db);
            InferTy::Resolved(Type::new(db, kind.clone(), Nullability::NotNull))
        }
        other => other,
    }
}

pub(super) fn clear_narrowings_for_target<'db>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
) {
    if let Some(key) = super::resolve_narrow_target(ctx, target) {
        ctx.refinements.clear_target(&key);
    }
}
