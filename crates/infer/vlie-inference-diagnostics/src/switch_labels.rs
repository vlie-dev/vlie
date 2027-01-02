// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules on a Java switch's case labels that javac checks as it
//! attributes the switch, so a label error stops flow analysis of its body
//! as javac's does (JLS 14.11.1, ADR-0404):
//!
//! - one label against the selector's type, checked as the label is typed:
//!   `PatternOrEnumConstantRequired` (J22012),
//!   `CaseConstantIncompatibleWithSelector` (J22013), `QualifiedEnumCaseLabel`
//!   (J22014), `EnumCaseLabelNotConstant` (J22015) and `NonConstantCaseLabel`
//!   (J22017);
//! - the labels of one switch together, checked once the body is typed:
//!   `PatternDominated` (J22003), `DuplicateCaseLabel` (J22004),
//!   `DuplicateUnconditionalPattern` (J22006),
//!   `UnconditionalPatternAndDefault` (J22007) and `FalseConstantGuard`
//!   (J22008).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{CaseLabelSite, Expr, ExprId, Pat, SwitchCaseSite};
use vlie_salsa::TypeId;
use vlie_type_model::constant::Constant;
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
pub use vlie_inference_operand_attribution::switch_check_case_label::check_case_label;
use vlie_inference_operand_attribution::switch_check_case_label::{
    Named, Selector, is_null, named, selector,
};

/// A case label's value, as `duplicate.case.label` compares labels: `null`,
/// a constant's boolean, integral, floating-point bit pattern, or string
/// value, or an enum constant.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum LabelValue<'db> {
    Null,
    Boolean(bool),
    Integral(i64),
    FloatBits(u32),
    DoubleBits(u64),
    String(vlie_type_model::constant::ConstantString),
    EnumConstant(TypeId<'db>, SmolStr),
}

fn label_value<'db>(
    ctx: &InferenceContext<'db>,
    label: ExprId<'db>,
    selector: Option<Selector<'db>>,
) -> Option<LabelValue<'db>> {
    if is_null(ctx, label) {
        return Some(LabelValue::Null);
    }
    match ctx.constant_value(label) {
        Some(Constant::Boolean(v)) => Some(LabelValue::Boolean(v)),
        Some(Constant::Byte(v)) => Some(LabelValue::Integral(i64::from(v))),
        Some(Constant::Short(v)) => Some(LabelValue::Integral(i64::from(v))),
        Some(Constant::Char(v)) => Some(LabelValue::Integral(i64::from(v))),
        Some(Constant::Int(v)) => Some(LabelValue::Integral(i64::from(v))),
        Some(Constant::Long(v)) => Some(LabelValue::Integral(v)),
        // JLS 14.11.1 (JEP 507): +0.0 and -0.0 are distinct representations,
        // while all NaN representations collapse to one canonical NaN.
        Some(Constant::Float(v)) => Some(LabelValue::FloatBits(if v.is_nan() {
            f32::NAN.to_bits()
        } else {
            v.to_bits()
        })),
        Some(Constant::Double(v)) => Some(LabelValue::DoubleBits(if v.is_nan() {
            f64::NAN.to_bits()
        } else {
            v.to_bits()
        })),
        Some(Constant::String(s)) => Some(LabelValue::String(s)),
        Some(Constant::Unsigned(_)) => None,
        None => match named(ctx, label, selector) {
            Named::EnumConstant { owner, name, .. } => Some(LabelValue::EnumConstant(owner, name)),
            _ => None,
        },
    }
}

/// Whether `constant` is a valid constant case label for `selector`, so
/// constant-label dominance does not double-report on a constant that already
/// failed compatibility checking.
fn constant_valid_for_selector<'db>(
    ctx: &InferenceContext<'db>,
    constant: &Constant,
    selector: Option<Selector<'db>>,
) -> bool {
    match selector {
        Some(Selector::Integral) => matches!(
            constant,
            Constant::Byte(_) | Constant::Short(_) | Constant::Char(_) | Constant::Int(_)
        ),
        Some(Selector::String) => matches!(constant, Constant::String(_)),
        Some(Selector::PrimitivePreview(p)) => constant.primitive() == Some(p),
        Some(Selector::Other(sel)) => match constant.primitive() {
            Some(p) => {
                let boxed_const = vlie_type_relations::subtype_checker::primitives::boxed_type(
                    p, ctx.db, ctx.view,
                );
                boxed_const.with_nullability_stripped(ctx.db)
                    == sel.with_nullability_stripped(ctx.db)
            }
            None => false,
        },
        _ => false,
    }
}

fn constant_type<'db>(ctx: &InferenceContext<'db>, constant: &Constant) -> Type<'db> {
    match constant.primitive() {
        Some(p) => ctx.value_type(p),
        None => vlie_inference_context::utils::string_type(ctx.db, ctx.view),
    }
}

/// Checks the labels of each Java switch in the body together, in source
/// order, once the body is typed.
pub fn check_switch_labels(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != vlie_core::Language::Java {
        return;
    }
    // The body outlives the checks, which take the context mutably.
    let hir = std::sync::Arc::clone(&ctx.bwsm);
    let sites = std::sync::Arc::clone(ctx.sites());
    for (switch, e) in hir.body.exprs.iter() {
        let Expr::Match { scrutinee, .. } = e else {
            continue;
        };
        let Some(cases) = sites.java().switch_cases(&switch) else {
            continue;
        };
        let selector_ty = ctx.expr_ty(*scrutinee);
        check_switch(ctx, cases, &selector_ty);
    }
}

fn check_switch<'db>(
    ctx: &mut InferenceContext<'db>,
    cases: &[SwitchCaseSite<'db>],
    selector_ty: &InferTy<'db>,
) {
    let java_preview =
        vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db)).java_preview;
    let selector_kind = selector(ctx, selector_ty);
    let selector_resolved = match selector_ty {
        InferTy::Resolved(t) => match t.kind(ctx.db) {
            TypeKind::Applied { base, .. }
                if vlie_type_hierarchy::nominal_type_is_readable(ctx.db, ctx.view, *base) =>
            {
                Some(*t)
            }
            TypeKind::Array(_) => Some(*t),
            TypeKind::Primitive(_) if java_preview => Some(*t),
            TypeKind::TypeParam { .. }
            | TypeKind::Captured { .. }
            | TypeKind::Intersection(_)
            | TypeKind::Flexible { .. } => {
                // JLS 14.30.3 / javac Attr: switch-label unconditionality tests
                // against the selector's erased type, which is the leftmost
                // concrete upper bound.
                vlie_type_hierarchy::expand_java_upper_bounds(ctx.db, ctx.view, *t)
                    .and_then(|leaves| leaves.into_iter().next())
                    .filter(|leaf| {
                        !matches!(leaf.kind(ctx.db), TypeKind::Primitive(_)) || java_preview
                    })
            }
            _ => None,
        },
        _ => None,
    };
    let mut seen = FxHashSet::default();
    // Whether an unguarded `false` and `true` label came before, which
    // together cover a `boolean` selector, so a later `default` or
    // unconditional pattern matches nothing (JLS 14.11.1).
    let mut booleans_seen = [false, false];
    let boolean_selector = matches!(
        vlie_inference_type_attribution::operand_attribution::java_operand(ctx.db, selector_ty),
        Some(
            vlie_type_model::constant::Operand::Primitive(PrimitiveType::Boolean)
                | vlie_type_model::constant::Operand::Boxed(PrimitiveType::Boolean)
        )
    );
    let mut default_seen = false;
    let mut unconditional_seen = false;
    // The unguarded type patterns so far, which dominate any later pattern or
    // constant for which they are unconditional (JLS 14.11.1, JEP 507).
    let mut earlier_patterns: Vec<Type<'db>> = Vec::new();
    let mut found = Vec::new();
    for case in cases {
        let guarded = if case.guard.is_some() {
            ctx.is_restricting_guard(case.guard)
        } else {
            case.guarded
        };
        if let Some(guard_expr) = case.guard
            && ctx.constant_value(guard_expr) == Some(Constant::Boolean(false))
        {
            found.push(Diagnostic::new(
                DiagnosticKind::FalseConstantGuard,
                ctx.expr_diagnostic_range(guard_expr),
            ));
        }
        let case_kw = case.case_keyword_in_body();
        for label in case.labels.iter() {
            match *label {
                CaseLabelSite::Default(range) => {
                    let range = range.range_in_body();
                    if boolean_selector && java_preview && booleans_seen == [true, true] {
                        found.push(Diagnostic::new(
                            DiagnosticKind::DefaultAndBothBooleanValues,
                            range,
                        ));
                    }
                    if unconditional_seen {
                        found.push(Diagnostic::new(
                            DiagnosticKind::UnconditionalPatternAndDefault,
                            range,
                        ));
                    }
                    default_seen = true;
                }
                CaseLabelSite::TypePattern(pat, range) => {
                    let range = range.range_in_body();
                    let Pat::TypeTest { type_ref, .. } = &ctx.bwsm.body.pats[pat] else {
                        continue;
                    };
                    let pattern_ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
                        ctx,
                        type_ref,
                        Some(range.start()),
                    );
                    let involves_primitive =
                        matches!(pattern_ty.kind(ctx.db), TypeKind::Primitive(_))
                            || selector_resolved
                                .is_some_and(|s| matches!(s.kind(ctx.db), TypeKind::Primitive(_)));
                    let is_unconditional = !guarded
                        && (!involves_primitive || java_preview)
                        && selector_resolved
                            .and_then(|s| {
                                vlie_type_relations::castability::is_unconditional_pattern_match(
                                    ctx.db, ctx.view, s, pattern_ty,
                                )
                            })
                            .unwrap_or(false);
                    // A primitive pattern or boolean switch is a preview
                    // feature, which javac attributes only with preview on.
                    if is_unconditional
                        && boolean_selector
                        && booleans_seen == [true, true]
                        && java_preview
                    {
                        found.push(Diagnostic::new(
                            DiagnosticKind::UnconditionalPatternAndBothBooleanValues,
                            range,
                        ));
                    }
                    let dominated = !is_unconditional
                        && earlier_patterns.iter().any(|&earlier| {
                            if !java_preview
                                && (matches!(earlier.kind(ctx.db), TypeKind::Primitive(_))
                                    || matches!(pattern_ty.kind(ctx.db), TypeKind::Primitive(_)))
                            {
                                return false;
                            }
                            vlie_type_relations::castability::is_unconditional_pattern_match(
                                ctx.db, ctx.view, pattern_ty, earlier,
                            ) == Some(true)
                        });
                    if dominated {
                        found.push(Diagnostic::new(DiagnosticKind::PatternDominated, range));
                    }
                    let valid_for_dominance = match pattern_ty.kind(ctx.db) {
                        TypeKind::Applied { base, .. } => {
                            ctx.type_decl(*base).kind(ctx.db)
                                != vlie_declaration_types::DeclKind::Error
                        }
                        TypeKind::Primitive(_) => java_preview,
                        _ => false,
                    };
                    if !guarded
                        && valid_for_dominance
                        && !dominated
                        && !earlier_patterns.contains(&pattern_ty)
                    {
                        earlier_patterns.push(pattern_ty);
                    }
                    if !is_unconditional {
                        continue;
                    }
                    if unconditional_seen {
                        found.push(Diagnostic::new(
                            DiagnosticKind::DuplicateUnconditionalPattern,
                            range,
                        ));
                    } else if default_seen {
                        found.push(Diagnostic::new(
                            DiagnosticKind::UnconditionalPatternAndDefault,
                            range,
                        ));
                    }
                    unconditional_seen = true;
                }
                CaseLabelSite::Other(pat) => {
                    let Pat::Literal(label) = ctx.bwsm.body.pats[pat] else {
                        continue;
                    };
                    let const_val = ctx.constant_value(label);
                    if !guarded
                        && boolean_selector
                        && java_preview
                        && let Some(Constant::Boolean(value)) = const_val
                    {
                        booleans_seen[usize::from(value)] = true;
                    }
                    if !earlier_patterns.is_empty()
                        && let Some(ref constant) = const_val
                        && constant_valid_for_selector(ctx, constant, selector_kind)
                    {
                        let const_ty = constant_type(ctx, constant);
                        let dominated = earlier_patterns.iter().any(|&earlier| {
                            if !java_preview
                                && matches!(earlier.kind(ctx.db), TypeKind::Primitive(_))
                            {
                                return false;
                            }
                            vlie_type_relations::castability::is_unconditional_pattern_match(
                                ctx.db, ctx.view, const_ty, earlier,
                            ) == Some(true)
                        });
                        if dominated {
                            found.push(Diagnostic::new(
                                DiagnosticKind::PatternDominated,
                                ctx.expr_diagnostic_range(label),
                            ));
                        }
                    }
                    if let Some(value) = label_value(ctx, label, selector_kind)
                        && !seen.insert(value)
                    {
                        // The label clause from its `case` keyword through the
                        // repeated value, where javac reports it at `case`.
                        let value_range = ctx.expr_diagnostic_range(label);
                        let start = case_kw.map_or(value_range.start(), |kw| {
                            kw.start().min(value_range.start())
                        });
                        found.push(Diagnostic::new(
                            DiagnosticKind::DuplicateCaseLabel,
                            rowan::TextRange::new(start, value_range.end()),
                        ));
                    }
                }
            }
        }
    }
    ctx.in_progress.diagnostics.extend(found);
}
