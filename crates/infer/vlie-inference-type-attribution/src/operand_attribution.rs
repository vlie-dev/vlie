// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks operand conversions, comparisons, boxing and record pattern types.

use vlie_hir_queries::{Expr, ExprId, PatId};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_flow_facts::{NarrowTarget, Narrowing};
use vlie_type_relations::SubtypeChecker;

/// The narrowings `condition` makes when it holds and when it doesn't, each
/// type test narrowing to the type the walk resolved for it where it is
/// written.
use vlie_inference_context::utils::unboxed_primitive;
use vlie_inference_context::utils::unboxed_primitive_infer;
use vlie_inference_receiver_lookup::operand_types::Conversion;
use vlie_inference_receiver_lookup::operand_types::Narrowings;
use vlie_inference_receiver_lookup::operand_types::NullableAccess;
use vlie_inference_receiver_lookup::operand_types::as_primitive;
use vlie_inference_receiver_lookup::operand_types::is_enum_class;
use vlie_inference_receiver_lookup::operand_types::is_java_string;
use vlie_inference_receiver_lookup::operand_types::is_unrelatable_class;
use vlie_inference_receiver_lookup::operand_types::literal_rank;
use vlie_inference_receiver_lookup::operand_types::nullable_receiver_display;
use vlie_inference_receiver_lookup::operand_types::record_pattern_infers;
use vlie_inference_receiver_lookup::operand_types::report_unsafe_receiver;
use vlie_inference_receiver_lookup::operand_types::reports_void_value;
use vlie_inference_receiver_lookup::operand_types::same_wrapper_class;
use vlie_type_model::constant::Constant;
use vlie_type_relations::subtype_checker::primitives::can_widen_primitive;

/// Materialize a Java conditional operand for JLS 15.25.3 reference LUB:
/// numeric literals and primitive types box to their wrapper classes.
pub fn box_for_java_reference_lub<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: &InferTy<'db>,
) -> Option<Type<'db>> {
    match ty {
        InferTy::IntLiteral => Some(
            vlie_type_relations::subtype_checker::primitives::boxed_type(
                PrimitiveType::Int,
                db,
                view,
            ),
        ),
        InferTy::LongLiteral => Some(
            vlie_type_relations::subtype_checker::primitives::boxed_type(
                PrimitiveType::Long,
                db,
                view,
            ),
        ),
        InferTy::FloatLiteral => Some(
            vlie_type_relations::subtype_checker::primitives::boxed_type(
                PrimitiveType::Float,
                db,
                view,
            ),
        ),
        InferTy::DoubleLiteral => Some(
            vlie_type_relations::subtype_checker::primitives::boxed_type(
                PrimitiveType::Double,
                db,
                view,
            ),
        ),
        InferTy::Resolved(t) => match as_primitive(*t, db) {
            Some(p) => {
                Some(vlie_type_relations::subtype_checker::primitives::boxed_type(p, db, view))
            }
            None => Some(*t),
        },
        InferTy::Var(_) => None,
    }
}

/// Attribute a complete set of standalone Java switch results (JLS 15.28.1,
/// javac `Attr.condType`). The operands carry their own constant values for
/// narrow integral promotion. Classify them together before any boxing or
/// unboxing; joining a reference subset must not turn it into a numeric
/// operand of a subsequent join.
pub fn java_standalone_result_type<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    results: &[(InferTy<'db>, Option<Constant>)],
) -> InferTy<'db> {
    let Some((first, _)) = results.first() else {
        return InferTy::Resolved(Type::new_error(db));
    };
    if results.iter().all(|(ty, _)| ty == first) {
        return match first {
            InferTy::Resolved(_) | InferTy::Var(_) => first.clone(),
            _ => InferTy::Resolved(Type::new_primitive(
                db,
                unboxed_primitive_infer(db, first).expect("numeric literal"),
            )),
        };
    }
    if let Some(wrapper) = results[1..].iter().try_fold(first.clone(), |acc, (ty, _)| {
        same_wrapper_class(db, &acc, ty)
    }) {
        return wrapper;
    }
    let unboxed: Option<Vec<_>> = results
        .iter()
        .map(|(ty, _)| unboxed_primitive_infer(db, ty))
        .collect();
    if let Some(unboxed) = unboxed {
        for candidate in [
            PrimitiveType::Byte,
            PrimitiveType::Short,
            PrimitiveType::Char,
        ] {
            if unboxed.contains(&candidate)
                && unboxed.iter().zip(results).all(|(&p, (ty, constant))| {
                    p == candidate
                        || (p == PrimitiveType::Int
                            && (matches!(ty, InferTy::IntLiteral)
                                || matches!(ty, InferTy::Resolved(t) if as_primitive(*t, db) == Some(PrimitiveType::Int)))
                            && constant.as_ref().is_some_and(|c| c.fits(candidate)))
                })
            {
                return InferTy::Resolved(Type::new_primitive(db, candidate));
            }
        }
        // The first primitive supertype of every operand is its common
        // widened type. The Boolean and numeric families have no such
        // primitive type in common.
        for candidate in [
            PrimitiveType::Byte,
            PrimitiveType::Char,
            PrimitiveType::Short,
            PrimitiveType::Int,
            PrimitiveType::Long,
            PrimitiveType::Float,
            PrimitiveType::Double,
            PrimitiveType::Boolean,
        ] {
            if unboxed.iter().all(|&p| can_widen_primitive(p, candidate)) {
                return InferTy::Resolved(Type::new_primitive(db, candidate));
            }
        }
    }
    let boxed: Option<Vec<_>> = results
        .iter()
        .map(|(ty, _)| box_for_java_reference_lub(db, view, ty))
        .collect();
    let Some(boxed) = boxed else {
        return InferTy::Resolved(Type::new_error(db));
    };
    if boxed
        .iter()
        .any(|t| matches!(t.kind(db), TypeKind::Error | TypeKind::Unit))
    {
        return InferTy::Resolved(Type::new_error(db));
    }
    InferTy::Resolved(SubtypeChecker::new(db, view).jls_lub(&boxed))
}

/// J08005: flag `==`/`!=` between two reference types that can never share a
/// value. Sound-but-conservative: fires only when **both** operands are
/// class-kind (not interfaces) and neither is a subtype of the other — under
/// Java's single inheritance no type can extend two unrelated classes, so no
/// value can be both. Interfaces are excluded (a class could implement two
/// unrelated interfaces), as are `Error`/inference-var operands. Result stays
/// `boolean`, so the comparison is fully recoverable.
pub fn check_incomparable<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs: &InferTy<'db>,
    rhs: &InferTy<'db>,
) {
    // Kotlin `==` desugars to `.equals`, which is defined on every type — only
    // Java's reference `==` has the incomparability rule.
    if !matches!(ctx.fim().language, vlie_core::Language::Java) {
        return;
    }
    let (InferTy::Resolved(a), InferTy::Resolved(b)) = (lhs, rhs) else {
        return;
    };
    let (a, b) = (*a, *b);
    if !is_unrelatable_class(ctx, a)
        || !is_unrelatable_class(ctx, b)
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, a)
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, b)
    {
        return;
    }
    // javac's `Attr.visitBinary` reports a reference `==` whose operands
    // don't cast to each other (JLS 15.21.3), so an operand's capture
    // compares as the wildcard it stands for.
    if vlie_type_relations::castability::castability(ctx.db, ctx.view, a, b)
        != vlie_type_relations::castability::Castability::Never
    {
        return;
    }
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

/// K14030: flag `==`/`!=` between two unrelated `enum class` types. Kotlin's
/// `==` desugars to `.equals`, which is defined on every type, so the general
/// [`check_incomparable`] rule does not apply here — this is a Kotlin-only
/// rule because each `enum class` is a genuinely closed, disjoint value
/// domain: no value can belong to two unrelated enum classes, even when both
/// implement a common interface (a shared interface does not put either enum
/// in the other's value domain, so the comparison stays unconditionally
/// `false`). Fires only when both operands are `Applied` types whose
/// declaration kind is `Enum` and neither is a subtype of the other.
pub fn check_incompatible_enum_comparison<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    lhs: &InferTy<'db>,
    rhs: &InferTy<'db>,
) {
    if !ctx.fim().language.is_kotlin() {
        return;
    }
    let (InferTy::Resolved(a), InferTy::Resolved(b)) = (lhs, rhs) else {
        return;
    };
    let (a, b) = (*a, *b);
    if !is_enum_class(ctx, a)
        || !is_enum_class(ctx, b)
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, a)
        || vlie_inference_context::utils::has_unprintable_type(ctx.db, b)
    {
        return;
    }
    // Two nullable operands can both be `null`, so they can be equal.
    if a.nullability(ctx.db) == Nullability::Nullable
        && b.nullability(ctx.db) == Nullability::Nullable
    {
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
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KIncompatibleEnumComparison,
            ctx.expr_diagnostic_range(expr_id),
            [smol_str::SmolStr::new(&la), smol_str::SmolStr::new(&lb)],
        ));
}

/// The errors of a Java record pattern's own form (JLS 14.30.1): its type
/// written `var`, its type a class that isn't a record, a number of nested
/// patterns other than the record's number of components, and a raw generic
/// record whose type arguments `matched`, the type it matches, can't infer
/// (JLS 18.5.5), each reported at the pattern. `record` is the already-resolved
/// pattern type and `components` are the record's component types, when its
/// type resolves to a record.
pub fn check_record_pattern<'db>(
    ctx: &mut InferenceContext<'db>,
    pat: PatId<'db>,
    type_ref: &vlie_item_tree::TypeRef,
    record: Type<'db>,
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
            .push(vlie_diagnostics::Diagnostic::new(
                vlie_diagnostics::DiagnosticKind::DeconstructionPatternVarNotAllowed,
                range,
            ));
        return;
    }
    if let Some(components) = components {
        if components.len() != nested
            && !components
                .iter()
                .any(|t| vlie_inference_context::utils::has_unprintable_type(ctx.db, *t))
        {
            let printer = ctx.type_printer();
            let declared = components
                .iter()
                .map(|t| printer.display_type(*t))
                .collect::<Vec<_>>()
                .join(", ");
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::IncorrectNumberOfNestedPatterns,
                    range,
                    [SmolStr::new(&declared), SmolStr::new(nested.to_string())],
                ));
        }
        return;
    }
    if record_pattern_infers(ctx, record, matched) == Some(false) {
        if !vlie_inference_context::utils::has_unprintable_type(ctx.db, record) {
            let name = ctx.type_printer().display_type(record);
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::PatternTypeCannotInfer,
                    range,
                    [SmolStr::new(&name)],
                ));
        }
        // With no type arguments inferred the type stays raw, a raw use the
        // semantic check leaves to this one (JLS 4.8).
        if ctx.check_enabled(vlie_diagnostics::DiagnosticKind::RawTypeUse) {
            vlie_runtime::counters::record_check(vlie_diagnostics::DiagnosticKind::RawTypeUse);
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
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::RawTypeUse,
                        range,
                        [SmolStr::new(qualified)],
                    ));
            }
        }
        return;
    }
    let TypeKind::Applied { base, .. } = record.kind(ctx.db) else {
        return;
    };
    // Only a type whose declaration is known and is no record: an
    // unresolved or local one is left alone.
    if matches!(
        ctx.type_decl(*base).kind(ctx.db),
        vlie_declaration_types::DeclKind::Class
            | vlie_declaration_types::DeclKind::ValueClass
            | vlie_declaration_types::DeclKind::Interface
            | vlie_declaration_types::DeclKind::FunInterface
            | vlie_declaration_types::DeclKind::Enum
            | vlie_declaration_types::DeclKind::AnnotationDecl
    ) && !vlie_inference_context::utils::has_unprintable_type(ctx.db, record)
    {
        let name = ctx.type_printer().display_type(record);
        ctx.in_progress
            .diagnostics
            .push(vlie_diagnostics::Diagnostic::with_args(
                vlie_diagnostics::DiagnosticKind::DeconstructionPatternOnlyRecords,
                range,
                [SmolStr::new(&name)],
            ));
    }
}

/// K12004 on a selected member extension property whose implicit dispatch
/// receiver may be null. The receiver has no expression at the use site,
/// so the diagnostic marks the access itself.
pub fn check_unsafe_dispatch<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    dispatch: Type<'db>,
) {
    if let Some(display) = nullable_receiver_display(ctx, &InferTy::Resolved(dispatch)) {
        let range = ctx.expr_diagnostic_range(expr);
        if !range.is_empty() {
            report_unsafe_receiver(ctx, range, &display);
        }
    }
}

/// True when `ty` is an integral primitive (byte/short/char/int/long) or an
/// unresolved integer literal — the operand shapes for which Java's `&`/`|`
/// is the bitwise numeric form (JLS 15.22.1) rather than the boolean form.
pub fn is_integral_operand<'db>(db: &'db dyn vlie_salsa::Db, ty: &InferTy<'db>) -> bool {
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

/// Whether the body under inference belongs to a class, and not to a
/// top-level declaration.
pub fn is_member_body(ctx: &InferenceContext<'_>) -> bool {
    ctx.func.inner_class(ctx.db).is_some()
        || crate::member_type_projection::enclosing_owner_type_id(ctx).is_some()
}

/// True when assigning `actual` into `expected` is a narrowing primitive
/// conversion — both are numeric primitives and `actual` cannot widen to
/// `expected` (JLS 5.1.2 / 5.1.3). Distinguishes J08002 (lossy narrowing)
/// from J08001 (unrelated types) once `is_assignable` has already rejected the
/// implicit conversion.
pub fn is_primitive_narrowing<'db>(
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
    a != e && !vlie_type_relations::subtype_checker::primitives::can_widen_primitive(a, e)
}

/// How Java's operator table sees an operand type, after unboxing (JLS 5.1.8),
/// or `None` when the type didn't resolve or is a type variable, which may
/// unbox through its bound, so that no operator rule is applied to a guess.
pub fn java_operand<'db>(
    db: &'db dyn vlie_salsa::Db,
    ty: &InferTy<'db>,
) -> Option<vlie_type_model::constant::Operand> {
    use vlie_type_model::constant::Operand;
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

/// The primitive a Kotlin operand of a number's operator function is, a
/// literal's being its default type.
pub fn kotlin_number_operand<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
) -> Option<PrimitiveType> {
    match ty {
        InferTy::Var(_) => None,
        ty => as_primitive(
            vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, ty),
            ctx.db,
        ),
    }
}

/// The type of an arithmetic operation on two numeric literals, the wider
/// of their kinds: `64L * 1024` is a `long`, not an `int`, while `1 + 2`
/// stays a literal, so constant narrowing in `byte b = 1 + 2;` keeps
/// working. `None` when an operand is no literal.
pub fn literal_arithmetic<'db>(a: &InferTy<'db>, b: &InferTy<'db>) -> Option<InferTy<'db>> {
    let (rank_a, rank_b) = (literal_rank(a)?, literal_rank(b)?);
    Some(if rank_a >= rank_b { a } else { b }.clone())
}

/// Read the in-progress checked type resolution recorded for a `TypeCheck`
/// expression in `ctx`.
pub fn checked_type<'db>(ctx: &InferenceContext<'db>, e: ExprId<'db>) -> Option<Type<'db>> {
    ctx.in_progress
        .type_ref_resolutions
        .get(&vlie_hir_queries::TypeRefSource::TypeCheck { expr: e })
        .copied()
}

/// Extract positive (then-branch) and negative (else-branch) flow narrowings
/// implied by `condition`, using the statically monomorphized
/// [`vlie_inference_context::ExprWalk`].
pub fn narrowings_of<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    condition: ExprId<'db>,
) -> (Narrowings<'db>, Narrowings<'db>) {
    Walk::narrowings_of(ctx, condition)
}

/// Classify how a Kotlin safe-call or direct member expression accesses a
/// nullable receiver (`Read` for field access, `Call` for direct calls, or
/// `Convention` for infix/operator conventions).
pub fn nullable_access<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> NullableAccess {
    match &ctx.bwsm.body.exprs[expr] {
        Expr::FieldAccess { .. } => NullableAccess::Read,
        Expr::Call { .. }
            if !vlie_inference_receiver_lookup::call_site::is_infix_call_expr(ctx, expr)
                && vlie_inference_receiver_lookup::intrinsic_operator_shapes::lowered_convention(ctx, expr).is_none() =>
        {
            NullableAccess::Call
        }
        _ => NullableAccess::Function,
    }
}

/// The step of an `assert` once its message is typed, which needs a value
/// (JLS 14.10): what follows runs only when the condition held, by the
/// narrowings `holds`.
pub fn post_assert<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    message: Option<ExprId<'db>>,
    holds: &[(NarrowTarget<'db>, Narrowing<'db>)],
) {
    if let Some(message) = message {
        let ty = ctx.expr_ty(message);
        reports_void_value(ctx, message, &ty);
    }
    ctx.refinements.follow_continuation();
    for (target, narrowing) in holds {
        ctx.refinements.narrow_target(target, narrowing.clone());
    }
    ctx.in_progress
        .record_expr(expr_id, InferTy::Resolved(ctx.unit_type()));
}

/// Pushes the finding that `found` doesn't convert to `want`, `lossy` when
/// the conversion is a primitive narrowing, under the code `conversion`
/// gives it.
pub fn report_not_convertible<'db>(
    ctx: &mut InferenceContext<'db>,
    range: rowan::TextRange,
    conversion: Conversion,
    lossy: bool,
    found: &str,
    want: &str,
) {
    let diagnostic = match (conversion, lossy) {
        (Conversion::Assignment, true) => vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::LossyConversion,
            range,
            [smol_str::SmolStr::new(found), smol_str::SmolStr::new(want)],
        ),
        (Conversion::Assignment, false) => vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::TypeMismatch,
            range,
            [smol_str::SmolStr::new(found), smol_str::SmolStr::new(want)],
        ),
        (Conversion::LambdaReturn, lossy) => vlie_diagnostics::Diagnostic::with_args(
            if lossy {
                vlie_diagnostics::DiagnosticKind::LambdaReturnLossyConversion
            } else {
                vlie_diagnostics::DiagnosticKind::LambdaReturnNotConvertible
            },
            range,
            [smol_str::SmolStr::new(found), smol_str::SmolStr::new(want)],
        ),
    };
    ctx.in_progress.diagnostics.push(diagnostic);
}
