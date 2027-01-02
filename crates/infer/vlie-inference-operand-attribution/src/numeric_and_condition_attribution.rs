// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Attributes numeric, condition and index operand types and checks their conversions.

use vlie_hir_queries::{BinaryOp, Expr, ExprId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::{Expected, InferenceContext};
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::expression_walk::{PostStep, Step, push_post};

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
use vlie_inference_context::utils::is_java;
use vlie_inference_context::utils::is_synthetic;
use vlie_inference_context::utils::unboxed_primitive_infer;
use vlie_inference_receiver_lookup::operand_types::Conversion;
use vlie_inference_receiver_lookup::operand_types::binary_symbol;
use vlie_inference_receiver_lookup::operand_types::error_operand;
use vlie_inference_receiver_lookup::operand_types::is_java_string;
use vlie_inference_receiver_lookup::operand_types::is_literal_ty;
use vlie_inference_receiver_lookup::operand_types::java_binary_operator;
use vlie_inference_receiver_lookup::operand_types::java_unary_numeric_promotion;
use vlie_inference_receiver_lookup::operand_types::kotlin_arithmetic_result;
use vlie_inference_receiver_lookup::operand_types::mentions_rigid;
use vlie_inference_receiver_lookup::operand_types::narrowing_literal_fits;
use vlie_inference_receiver_lookup::operand_types::operator_range;
use vlie_inference_receiver_lookup::operand_types::primitive_name;
use vlie_inference_receiver_lookup::operand_types::report_operator_not_applicable;
use vlie_inference_receiver_lookup::operand_types::reports_void_value;
use vlie_inference_type_attribution::operand_attribution::check_incomparable;
use vlie_inference_type_attribution::operand_attribution::check_incompatible_enum_comparison;
use vlie_inference_type_attribution::operand_attribution::is_integral_operand;
use vlie_inference_type_attribution::operand_attribution::is_primitive_narrowing;
use vlie_inference_type_attribution::operand_attribution::java_operand;
use vlie_inference_type_attribution::operand_attribution::kotlin_number_operand;
use vlie_inference_type_attribution::operand_attribution::literal_arithmetic;
use vlie_inference_type_attribution::operand_attribution::narrowings_of;
use vlie_inference_type_attribution::operand_attribution::post_assert;
use vlie_inference_type_attribution::operand_attribution::report_not_convertible;

/// Combine the two operand types of a binary operation into the result type,
/// emitting the incomparability finding for `==`/`!=` on the way.
pub fn binary_op_combine<'db>(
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
    // javac finds no operator for an erroneous operand, a missing one
    // included, so the operation is erroneous whatever the operator's type
    // would be (`Attr.visitBinary`).
    if is_java(ctx)
        && let Some(err) = error_operand(ctx.db, &lhs_ty, &rhs_ty)
    {
        return err;
    }
    match op {
        // JLS §15.23/§15.24: `&&` and `||` require boolean operands and are
        // always of type `boolean`, whatever the operands turned out to be.
        BinaryOp::And | BinaryOp::Or => InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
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
                numeric_lub(ctx, lhs_ty, &rhs_ty, op)
            } else {
                InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean))
            }
        }
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::RefEq | BinaryOp::RefNe => {
            check_incomparable(ctx, expr_id, &lhs_ty, &rhs_ty);
            check_incompatible_enum_comparison(ctx, expr_id, &lhs_ty, &rhs_ty);
            InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean))
        }
        BinaryOp::Lt
        | BinaryOp::Gt
        | BinaryOp::Le
        | BinaryOp::Ge
        | BinaryOp::In
        | BinaryOp::NotIn => InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
        BinaryOp::Add
            if matches!(ctx.fim().language, vlie_core::Language::Java)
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
        // A Kotlin concatenation is a `String`, whose left operand may be
        // null.
        BinaryOp::Add
            if let InferTy::Resolved(text) = lhs_ty
                && !is_java(ctx)
                && vlie_inference_context::utils::is_string(ctx.db, text) =>
        {
            InferTy::Resolved(Type::new(
                ctx.db,
                text.kind(ctx.db).clone(),
                Nullability::NotNull,
            ))
        }
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
            // Numeric: pick the promoted numeric type (JLS 5.6.2 in Java).
            numeric_lub(ctx, lhs_ty, &rhs_ty, op)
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
                numeric_lub(ctx, lhs_ty, &rhs_ty, op)
            } else if is_java(ctx)
                && unboxed_primitive_infer(ctx.db, &lhs_ty) == Some(PrimitiveType::Boolean)
                && unboxed_primitive_infer(ctx.db, &rhs_ty) == Some(PrimitiveType::Boolean)
            {
                InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean))
            } else {
                lhs_ty
            }
        }
        // JLS §15.19: a shift's result type is the unary numeric promotion of
        // the *left* operand alone — the right operand's type never reaches it.
        BinaryOp::Shl | BinaryOp::Shr | BinaryOp::UShr => {
            if is_java(ctx) {
                java_unary_numeric_promotion(ctx, lhs_ty)
            } else {
                lhs_ty
            }
        }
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
pub fn check_case_constant<'db>(
    ctx: &mut InferenceContext<'db>,
    label: ExprId<'db>,
    selector: &InferTy<'db>,
) {
    use smol_str::SmolStr;
    use vlie_type_model::constant::Constant;
    let Some(value) = ctx.constant_value(label) else {
        return;
    };
    let Some(selector_operand) = java_operand(ctx.db, selector) else {
        return;
    };
    let label_name = match value.primitive() {
        Some(p) => SmolStr::new(primitive_name(p)),
        None => SmolStr::new("String"),
    };
    use vlie_type_model::constant::Operand as O;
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
                vlie_diagnostics::DiagnosticKind::TypeMismatch,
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
                vlie_diagnostics::DiagnosticKind::TypeMismatch,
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
                vlie_diagnostics::DiagnosticKind::LossyConversion
            } else {
                vlie_diagnostics::DiagnosticKind::TypeMismatch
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
            if value.primitive().is_some_and(|q| {
                vlie_type_relations::subtype_checker::primitives::can_widen_primitive(q, p)
            }) {
                return;
            }
            let lossy = p != PrimitiveType::Boolean
                && value
                    .primitive()
                    .is_some_and(|q| q != PrimitiveType::Boolean);
            let kind = if lossy {
                vlie_diagnostics::DiagnosticKind::LossyConversion
            } else {
                vlie_diagnostics::DiagnosticKind::TypeMismatch
            };
            (kind, SmolStr::new(primitive_name(p)))
        }
        O::String if !matches!(value, Constant::String(_)) => (
            vlie_diagnostics::DiagnosticKind::TypeMismatch,
            SmolStr::new("String"),
        ),
        _ => return,
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            ctx.expr_diagnostic_range(label),
            [label_name, want],
        ));
}

/// A Java condition, of an `if`, a loop or a conditional expression, must be
/// a `boolean` or a `Boolean` (JLS 14.9, 14.12, 15.25); any other type is
/// `J08001`, javac's `inconvertible.types` to `boolean`. A loop's test is the
/// lowering's synthetic `!cond`, so its `cond` is what is checked.
pub fn check_java_condition<'db>(ctx: &mut InferenceContext<'db>, condition: ExprId<'db>) {
    let tested = match &ctx.bwsm.body.exprs[condition] {
        Expr::UnaryOp {
            expr,
            op: vlie_hir_queries::UnaryOp::Not,
        } if is_synthetic(ctx, condition) => *expr,
        _ => condition,
    };
    if ctx.record_lowering_facts && java_condition_has_attributed_context(ctx, tested) {
        let boolean = ctx.value_type(PrimitiveType::Boolean);
        ctx.in_progress.assignment_targets.insert(tested, boolean);
    }
    let ty = ctx.expr_ty(tested);
    let found = match &ty {
        InferTy::Resolved(t) => {
            if t.has_error(ctx.db)
                || matches!(
                    java_operand(ctx.db, &ty),
                    Some(vlie_type_model::constant::Operand::Primitive(
                        PrimitiveType::Boolean
                    )) | Some(vlie_type_model::constant::Operand::Boxed(
                        PrimitiveType::Boolean
                    )) | None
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
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::TypeMismatch,
            ctx.expr_diagnostic_range(tested),
            [
                smol_str::SmolStr::new(&found),
                smol_str::SmolStr::new("boolean"),
            ],
        ));
}

// A complete source condition has a conversion context. Parser recovery
// can supply a synthetic expression or drop its delimiters; those do not
// establish a written lowering target. A structurally rejected direct
// void callback also has no attributed body in javac's check phase.
fn java_condition_has_attributed_context<'db>(
    ctx: &InferenceContext<'db>,
    tested: ExprId<'db>,
) -> bool {
    if let Some(frame) = ctx.lambda_return_frames.last()
        && ctx.java_sites().is_argument_lambda(&frame.lambda)
        && ctx.lone_candidate_lambdas.contains(&frame.lambda)
        && let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[frame.lambda]
        && ctx
            .lambda_targets
            .get(&frame.lambda)
            .is_some_and(|&target| vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, target))
        && !vlie_inference_type_attribution::application_diagnostics::lambda_body_compatibility(
            ctx, body,
        )
        .1
    {
        return false;
    }
    let mut pending = vec![vlie_hir_queries::HirNode::Expr(tested)];
    while let Some(node) = pending.pop() {
        if let vlie_hir_queries::HirNode::Expr(id) = node
            && matches!(ctx.bwsm.body.exprs[id], Expr::Missing)
        {
            return false;
        }
        vlie_hir_queries::each_child(&ctx.bwsm.body, node, |child| pending.push(child));
    }
    let Some(ptr) = ctx
        .bwsm
        .source_map
        .expr_source(tested)
        .and_then(Option::as_ref)
    else {
        return false;
    };
    let Some(green) = vlie_hir_queries::body_syntax(ctx.db, ctx.func) else {
        return false;
    };
    let root = vlie_parse_queries::SyntaxNode::new_root(green);
    let Some(node) = ptr.node_in_file(&root, rowan::TextSize::default()) else {
        return false;
    };
    use vlie_syntax_kind::SyntaxKind;
    let mut outer = node;
    while let Some(parent) = outer
        .parent()
        .filter(|parent| parent.kind() == SyntaxKind::PAREN_EXPR)
    {
        outer = parent;
    }
    if let Some(parent) = outer.parent()
        && matches!(
            parent.kind(),
            SyntaxKind::IF_STMT | SyntaxKind::WHILE_STMT | SyntaxKind::DO_WHILE_STMT
        )
    {
        let range = outer.text_range();
        let tokens: Vec<_> = parent
            .children_with_tokens()
            .filter_map(|element| element.into_token())
            .collect();
        return (parent.kind() != SyntaxKind::DO_WHILE_STMT
            || tokens
                .iter()
                .any(|token| token.kind() == SyntaxKind::WHILE_KW))
            && tokens.iter().any(|token| {
                token.kind() == SyntaxKind::L_PAREN && token.text_range().end() <= range.start()
            })
            && tokens.iter().any(|token| {
                token.kind() == SyntaxKind::R_PAREN && token.text_range().start() >= range.end()
            });
    }
    // A recovered assert condition may have lost the malformed prefix of its
    // expression. Its surviving operand has no independent conversion site.
    if let Some(parent) = outer.parent()
        && parent.kind() == SyntaxKind::ASSERT_STMT
    {
        return !parent.children_with_tokens().any(|child| {
            matches!(child.kind(), SyntaxKind::ERROR | SyntaxKind::AT)
                && child.text_range().end() <= outer.text_range().start()
        });
    }
    true
}

/// `check_java_assignment` in the context `conversion`.
pub fn check_java_conversion<'db>(
    ctx: &mut InferenceContext<'db>,
    value: ExprId<'db>,
    value_ty: &InferTy<'db>,
    target_ty: &InferTy<'db>,
    conversion: Conversion,
) {
    let rigid =
        vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx).clone();
    let mut work = vec![(value, value_ty.clone())];
    while let Some((value, value_ty)) = work.pop() {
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
            use vlie_type_model::constant::Operand as O;
            let then_ty = ctx.expr_ty(then_branch);
            let else_ty = ctx.expr_ty(else_branch);
            let kind = |ty: &InferTy<'db>| match ty {
                InferTy::IntLiteral
                | InferTy::LongLiteral
                | InferTy::FloatLiteral
                | InferTy::DoubleLiteral => Some(true),
                _ => match java_operand(ctx.db, ty) {
                    Some(
                        O::Primitive(PrimitiveType::Boolean) | O::Boxed(PrimitiveType::Boolean),
                    ) => Some(false),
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
                work.push((else_branch, else_ty));
                work.push((then_branch, then_ty));
                continue;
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
            let results = vlie_inference_context::context::switch_results(&ctx.bwsm.body, arms);
            for result in results.into_iter().rev() {
                let result_ty = ctx.expr_ty(result);
                work.push((result, result_ty));
            }
            continue;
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
            if !expected.has_error(ctx.db) && !expected.has_infer_var(ctx.db) {
                let target = ctx.type_printer().display_type(*expected);
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::IllegalInitializerForType,
                        ctx.expr_diagnostic_range(value),
                        [smol_str::SmolStr::new(&target)],
                    ));
            }
            continue;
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
            continue;
        }
        let mut checker = SubtypeChecker::with_rigid(ctx.db, ctx.view, rigid.clone());
        match (&value_ty, target_ty) {
            (InferTy::Resolved(actual), InferTy::Resolved(expected)) => {
                let (actual, expected) = (*actual, *expected);
                // Unification binds a type parameter to whatever it meets, which
                // is wrong for one that is rigid here, the method's own `S` in
                // `<S> S make() { return "x"; }`; only the rigid-aware checker
                // may decide such a target.
                let unifiable = !mentions_rigid(ctx.db, expected, &rigid)
                    && ctx.table.unify(ctx.db, value_ty.clone(), target_ty.clone());
                if unifiable || checker.is_assignable(actual, expected) {
                    if ctx.record_lowering_facts {
                        ctx.valid_conversions.insert(
                            value,
                            vlie_inference_context::context::ValidConversion {
                                target: expected,
                                constant_narrowing: false,
                            },
                        );
                    }
                    continue;
                }
                // A mismatch only in a nested nullability annotation is no type
                // incompatibility: nothing in Java's type system reads nullability
                // (SPC-1260).
                let stripped_actual = actual.with_nullability_stripped(ctx.db);
                let stripped_expected = expected.with_nullability_stripped(ctx.db);
                if checker.is_assignable(stripped_actual, stripped_expected) {
                    if ctx.record_lowering_facts {
                        ctx.valid_conversions.insert(
                            value,
                            vlie_inference_context::context::ValidConversion {
                                target: expected,
                                constant_narrowing: false,
                            },
                        );
                    }
                    continue;
                }
                // An `Error` or inference variable buried in either side makes
                // the comparison unknowable, so nothing is reported on it.
                if actual.has_error(ctx.db)
                    || expected.has_error(ctx.db)
                    || actual.has_infer_var(ctx.db)
                    || expected.has_infer_var(ctx.db)
                {
                    continue;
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
                        use vlie_type_relations::subtype_checker::primitives::boxed_type;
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
                    ctx.constant_value(value).is_some_and(|c| c.fits(target))
                });
                if constant_fits {
                    if ctx.record_lowering_facts {
                        ctx.valid_conversions.insert(
                            value,
                            vlie_inference_context::context::ValidConversion {
                                target: expected,
                                constant_narrowing: true,
                            },
                        );
                    }
                    continue;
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
                let target = *target;
                let (found, prim_of_literal, widest) = match literal {
                    InferTy::LongLiteral => ("long", PrimitiveType::Long, 1),
                    InferTy::FloatLiteral => ("float", PrimitiveType::Float, 2),
                    _ => ("double", PrimitiveType::Double, 3),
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
                match target.kind(ctx.db) {
                    TypeKind::Primitive(PrimitiveType::Boolean) => {
                        let range = ctx.expr_diagnostic_range(value);
                        let want = ctx.type_printer().display_type(target);
                        report_not_convertible(ctx, range, conversion, false, found, &want);
                    }
                    TypeKind::Primitive(prim) => {
                        if let Some(rank) = reach(*prim)
                            && rank < widest
                        {
                            let range = ctx.expr_diagnostic_range(value);
                            let want = ctx.type_printer().display_type(target);
                            report_not_convertible(ctx, range, conversion, true, found, &want);
                        } else if ctx.record_lowering_facts {
                            ctx.valid_conversions.insert(
                                value,
                                vlie_inference_context::context::ValidConversion {
                                    target,
                                    constant_narrowing: false,
                                },
                            );
                        }
                    }
                    TypeKind::Applied { .. }
                    | TypeKind::Array(_)
                    | TypeKind::TypeParam { .. }
                    | TypeKind::Captured { .. }
                    | TypeKind::Intersection(_)
                        if !target.has_error(ctx.db) && !target.has_infer_var(ctx.db) =>
                    {
                        let boxed = vlie_type_relations::subtype_checker::primitives::boxed_type(
                            prim_of_literal,
                            ctx.db,
                            ctx.view,
                        );
                        if checker.is_assignable(boxed, target) {
                            if ctx.record_lowering_facts {
                                ctx.valid_conversions.insert(
                                    value,
                                    vlie_inference_context::context::ValidConversion {
                                        target,
                                        constant_narrowing: false,
                                    },
                                );
                            }
                        } else {
                            let range = ctx.expr_diagnostic_range(value);
                            let want = ctx.type_printer().display_type(target);
                            report_not_convertible(ctx, range, conversion, false, found, &want);
                        }
                    }
                    _ => {}
                }
            }
            (InferTy::IntLiteral, InferTy::Resolved(target)) => {
                let target = *target;
                let mut narrowed_ok = false;
                let mut narrow_failed = false;
                if let TypeKind::Primitive(
                    prim @ (PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char),
                ) = target.kind(ctx.db)
                {
                    if !narrowing_literal_fits(ctx, value, *prim) {
                        narrow_failed = true;
                        let range = ctx.expr_diagnostic_range(value);
                        let want = ctx.type_printer().display_type(target);
                        report_not_convertible(ctx, range, conversion, true, "int", &want);
                    } else {
                        narrowed_ok = true;
                    }
                }
                // A reference or `boolean` target (JLS 5.2): an int boxes to
                // `Integer`, and a constant that fits narrows and boxes to `Byte`,
                // `Short` or `Character`; anything else is no assignment.
                let mut boxed_narrowed = false;
                let mut fits_reference = |ctx: &mut InferenceContext<'db>| {
                    use vlie_type_relations::subtype_checker::primitives::boxed_type;
                    if checker
                        .is_assignable(boxed_type(PrimitiveType::Int, ctx.db, ctx.view), target)
                    {
                        return true;
                    }
                    let base = |t: Type<'db>| match t.kind(ctx.db) {
                        TypeKind::Applied { base, .. } => Some(*base),
                        _ => None,
                    };
                    let ok = [
                        PrimitiveType::Byte,
                        PrimitiveType::Short,
                        PrimitiveType::Char,
                    ]
                    .into_iter()
                    .any(|p| {
                        base(boxed_type(p, ctx.db, ctx.view))
                            .is_some_and(|b| base(target) == Some(b))
                            && narrowing_literal_fits(ctx, value, p)
                    });
                    if ok {
                        boxed_narrowed = true;
                    }
                    ok
                };
                let mismatch = match target.kind(ctx.db) {
                    TypeKind::Primitive(PrimitiveType::Boolean) => true,
                    TypeKind::Applied { .. }
                    | TypeKind::Array(_)
                    | TypeKind::TypeParam { .. }
                    | TypeKind::Captured { .. }
                    | TypeKind::Intersection(_) => {
                        !target.has_error(ctx.db)
                            && !target.has_infer_var(ctx.db)
                            && !fits_reference(ctx)
                    }
                    _ => false,
                };
                if mismatch {
                    let range = ctx.expr_diagnostic_range(value);
                    let want = ctx.type_printer().display_type(target);
                    report_not_convertible(ctx, range, conversion, false, "int", &want);
                } else if !narrow_failed
                    && !target.has_error(ctx.db)
                    && !target.has_infer_var(ctx.db)
                    && ctx.record_lowering_facts
                {
                    ctx.valid_conversions.insert(
                        value,
                        vlie_inference_context::context::ValidConversion {
                            target,
                            constant_narrowing: narrowed_ok || boxed_narrowed,
                        },
                    );
                }
            }
            _ => {}
        }
    }
}

/// A Java array index is promoted to `int` (JLS 15.10.3): a `long`, `float`
/// or `double` index is `J08002`, javac's lossy conversion to `int`, and any
/// other type that doesn't promote to `int` is `J08001`.
pub fn check_java_index<'db>(ctx: &mut InferenceContext<'db>, index: ExprId<'db>) {
    use vlie_type_model::constant::Operand as O;
    let ty = ctx.expr_ty(index);
    let (kind, found) = match &ty {
        InferTy::IntLiteral => return,
        InferTy::LongLiteral => (
            vlie_diagnostics::DiagnosticKind::LossyConversion,
            "long".to_string(),
        ),
        InferTy::FloatLiteral => (
            vlie_diagnostics::DiagnosticKind::LossyConversion,
            "float".to_string(),
        ),
        InferTy::DoubleLiteral => (
            vlie_diagnostics::DiagnosticKind::LossyConversion,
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
                        vlie_diagnostics::DiagnosticKind::LossyConversion
                    }
                    PrimitiveType::Boolean => vlie_diagnostics::DiagnosticKind::TypeMismatch,
                },
                Some(_) => vlie_diagnostics::DiagnosticKind::TypeMismatch,
                None => return,
            };
            (kind, ctx.type_printer().display_type(*t))
        }
        _ => return,
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            kind,
            ctx.expr_diagnostic_range(index),
            [
                smol_str::SmolStr::new(&found),
                smol_str::SmolStr::new("int"),
            ],
        ));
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
    use vlie_type_model::constant::OperatorResult as R;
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
            void_operand |= reports_void_value(ctx, operand, ty);
        }
        if void_operand {
            return Some(InferTy::Resolved(Type::new_error(ctx.db)));
        }
    }
    let operator = java_binary_operator(op)?;
    let (l, r) = (java_operand(ctx.db, lhs)?, java_operand(ctx.db, rhs)?);
    match vlie_type_model::constant::binary_result(operator, l, r) {
        R::Primitive(p) => {
            if ctx.record_lowering_facts
                && let Expr::BinaryOp {
                    lhs: lhs_expr,
                    rhs: rhs_expr,
                    ..
                } = ctx.bwsm.body.exprs[expr_id]
            {
                use vlie_type_model::constant::{Operand as O, unary_promotion};
                let prim_of = |o: O| match o {
                    O::Primitive(p) | O::Boxed(p) => Some(p),
                    _ => None,
                };
                if let (Some(pl), Some(pr)) = (prim_of(l), prim_of(r)) {
                    if matches!(op, BinaryOp::And | BinaryOp::Or)
                        || (matches!(
                            op,
                            BinaryOp::BitAnd
                                | BinaryOp::BitOr
                                | BinaryOp::Xor
                                | BinaryOp::Eq
                                | BinaryOp::Ne
                        ) && pl == PrimitiveType::Boolean
                            && pr == PrimitiveType::Boolean)
                    {
                        let target = ctx.value_type(PrimitiveType::Boolean);
                        ctx.operator_targets.insert(lhs_expr, target);
                        ctx.operator_targets.insert(rhs_expr, target);
                    } else if matches!(op, BinaryOp::Shl | BinaryOp::Shr | BinaryOp::UShr) {
                        if let Some(tl) = unary_promotion(pl) {
                            ctx.operator_targets.insert(lhs_expr, ctx.value_type(tl));
                        }
                        if let Some(tr) = unary_promotion(pr) {
                            ctx.operator_targets.insert(rhs_expr, ctx.value_type(tr));
                        }
                    } else if pl != PrimitiveType::Boolean && pr != PrimitiveType::Boolean {
                        let promoted = ctx.value_type(
                            vlie_type_relations::subtype_checker::primitives::binary_numeric_promotion(
                                pl, pr,
                            ),
                        );
                        ctx.operator_targets.insert(lhs_expr, promoted);
                        ctx.operator_targets.insert(rhs_expr, promoted);
                    }
                }
            }
            if is_literal_ty(lhs) && is_literal_ty(rhs) {
                None
            } else {
                Some(InferTy::Resolved(ctx.value_type(p)))
            }
        }
        R::String | R::ReferenceComparison => None,
        // A primitive compared with a value of the other kind (JLS 15.21),
        // which javac reports as `incomparable.types`.
        R::Incomparable => {
            let resolve_side = |ty: &InferTy<'db>| match ty {
                InferTy::Resolved(t) => Some(*t),
                InferTy::Var(_) => None,
                literal => unboxed_primitive_infer(ctx.db, literal).map(|p| ctx.value_type(p)),
            };
            let (Some(a), Some(b)) = (resolve_side(lhs), resolve_side(rhs)) else {
                return None;
            };
            let a_ok =
                (!a.has_error(ctx.db) || is_java_string(ctx.db, lhs)) && !a.has_infer_var(ctx.db);
            let b_ok =
                (!b.has_error(ctx.db) || is_java_string(ctx.db, rhs)) && !b.has_infer_var(ctx.db);
            if a_ok && b_ok {
                let printer = ctx.type_printer();
                let (la, lb) = (printer.display_type(a), printer.display_type(b));
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::IncomparableTypes,
                        ctx.expr_diagnostic_range(expr_id),
                        [smol_str::SmolStr::new(&la), smol_str::SmolStr::new(&lb)],
                    ));
            }
            Some(InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)))
        }
        R::NotApplicable => {
            let range = match &ctx.bwsm.body.exprs[expr_id] {
                Expr::BinaryOp { .. } => operator_range(ctx, expr_id),
                _ => ctx.expr_diagnostic_range(expr_id),
            };
            report_operator_not_applicable(ctx, range, binary_symbol(op), &[lhs, rhs]);
            Some(InferTy::Resolved(Type::new_error(ctx.db)))
        }
    }
}

/// The type of the Kotlin binary operator `expr_id` as the convention call
/// it stands for, `None` when the operator keeps its own typing. `in` and
/// `!in` are `Boolean` whatever `contains` returns, because the operator
/// requires it to return `Boolean`.
pub fn kotlin_operator_call<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs: ExprId<'db>,
    rhs: ExprId<'db>,
    op: BinaryOp,
) -> Option<InferTy<'db>> {
    use vlie_inference_receiver_lookup::intrinsic_operator_shapes::Receives;
    let (convention, receives) =
        vlie_inference_type_attribution::intrinsic_operator_attribution::binary_convention(op)?;
    let (receiver, arg) = match receives {
        Receives::Left => (lhs, rhs),
        Receives::Right => (rhs, lhs),
    };
    let ty = Walk::infer_operator_call(ctx, expr_id, receiver, convention, &[arg])?;
    Some(match receives {
        Receives::Left => ty,
        Receives::Right => InferTy::Resolved(ctx.value_type(PrimitiveType::Boolean)),
    })
}

/// The type of the arithmetic or integral bitwise operator `op` on `a` and
/// `b`: Java's binary numeric promotion (JLS 5.6.2), or what the operator
/// functions of Kotlin's number classes return.
fn numeric_lub<'db>(
    ctx: &InferenceContext<'db>,
    a: InferTy<'db>,
    b: &InferTy<'db>,
    op: BinaryOp,
) -> InferTy<'db> {
    if let Some(literal) = literal_arithmetic(&a, b) {
        return literal;
    }
    if let (InferTy::Resolved(ta), InferTy::Resolved(tb)) = (&a, b)
        && let Some(ty) =
            vlie_type_views::kotlin_view::unsigned_arithmetic_result(ctx.db, ctx.view, *ta, *tb)
    {
        return InferTy::Resolved(ty);
    }
    let (pa, pb) = if is_java(ctx) {
        (
            unboxed_primitive_infer(ctx.db, &a),
            unboxed_primitive_infer(ctx.db, b),
        )
    } else {
        (
            kotlin_number_operand(ctx, &a),
            kotlin_number_operand(ctx, b),
        )
    };
    let result = match (pa, pb) {
        (Some(pa), Some(pb)) if is_java(ctx) => (!matches!(pa, PrimitiveType::Boolean)
            && !matches!(pb, PrimitiveType::Boolean))
        .then(|| {
            vlie_type_relations::subtype_checker::primitives::binary_numeric_promotion(pa, pb)
        }),
        (Some(pa), Some(pb)) => kotlin_arithmetic_result(pa, pb, op),
        _ => None,
    };
    result.map_or(a, |p| InferTy::Resolved(ctx.value_type(p)))
}

/// The step of an `assert` once its condition is typed by
/// [`schedule_if`](vlie_inference_receiver_lookup::operand_types::schedule_if) as an `if`'s is:
/// its message is evaluated where the condition is false.
pub fn post_assert_condition<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    stack: &mut Vec<Step<'db>>,
    expr_id: ExprId<'db>,
    condition: ExprId<'db>,
    message: Option<ExprId<'db>>,
) {
    check_java_condition(ctx, condition);
    let (holds, fails) = narrowings_of::<Walk>(ctx, condition);
    let holds = holds.into_boxed_slice();
    ctx.refinements.defer_continuation();
    let Some(message) = message else {
        return post_assert(ctx, expr_id, None, &holds);
    };
    for (target, narrowing) in fails {
        ctx.refinements.narrow_target(&target, narrowing);
    }
    push_post(
        stack,
        PostStep::AssertAfterMessage {
            expr: expr_id,
            message,
            holds,
        },
    );
    vlie_inference_context::expression_walk::sched_child_with_expected(
        stack,
        message,
        Expected::Nothing,
    );
}

/// The guard of a Kotlin `when` entry is typed: the entry's body runs only
/// where it held.
pub fn post_when_guard<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    guard: ExprId<'db>,
) {
    let (holds, _) = narrowings_of::<Walk>(ctx, guard);
    for (target, fact) in holds {
        ctx.refinements.narrow_target(&target, fact);
    }
}
