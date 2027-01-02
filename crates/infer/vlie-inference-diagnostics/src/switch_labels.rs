// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The labels of a Java switch checked together once the body is typed
//! (JLS 14.11.1): `PatternDominated` (J22003), `DuplicateCaseLabel`
//! (J22004), `DuplicateUnconditionalPattern` (J22006),
//! `UnconditionalPatternAndDefault` (J22007) and `FalseConstantGuard`
//! (J22008). Single-label attribution belongs to
//! `vlie-inference-operand-attribution`.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{CaseLabelSite, Expr, ExprId, LiteralKind, Pat, SwitchCaseSite};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::constant::Constant;
use vlie_type_model::{InferTy, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// How a switch's selector type decides what its constant labels may be.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Selector<'db> {
    /// An enum: its labels name its constants.
    Enum(TypeId<'db>),
    /// `char`, `byte`, `short`, `int` or a box of one: constant labels.
    Integral,
    /// `String`: constant string labels.
    String,
    /// `boolean`, `long`, `float`, or `double` when Java preview is enabled
    /// (JEP 507): accepts only exact-type constant labels or patterns.
    PrimitivePreview(PrimitiveType),
    /// Any other reference type: a pattern switch, whose constant labels
    /// must have the selector's own type.
    Other(Type<'db>),
}

/// The selector's kind, or `None` for a type this check leaves alone: one
/// that didn't resolve, and primitive preview selectors when preview is off.
fn selector<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> Option<Selector<'db>> {
    use vlie_type_model::constant::Operand;
    let integral = |p| {
        matches!(
            p,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char | PrimitiveType::Int
        )
    };
    let InferTy::Resolved(t) = ty else {
        return None;
    };
    match vlie_inference_type_attribution::operand_attribution::java_operand(ctx.db, ty)? {
        Operand::String => Some(Selector::String),
        Operand::Primitive(p) | Operand::Boxed(p) if integral(p) => Some(Selector::Integral),
        Operand::Primitive(p) => {
            if vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db)).java_preview {
                Some(Selector::PrimitivePreview(p))
            } else {
                None
            }
        }
        Operand::Boxed(_) => Some(Selector::Other(*t)),
        _ => match t.kind(ctx.db) {
            TypeKind::Applied { base, .. } => match ctx.type_decl(*base).kind(ctx.db) {
                vlie_declaration_types::DeclKind::Enum => Some(Selector::Enum(*base)),
                vlie_declaration_types::DeclKind::Error => None,
                _ => Some(Selector::Other(*t)),
            },
            TypeKind::Array(_) => Some(Selector::Other(*t)),
            _ => None,
        },
    }
}

/// The enum constant a label names, if known.
fn enum_constant<'db>(
    ctx: &InferenceContext<'db>,
    label: ExprId<'db>,
    selector: Option<Selector<'db>>,
) -> Option<(TypeId<'db>, SmolStr)> {
    let constant = |owner: TypeId<'db>, name: &SmolStr| {
        vlie_inference_type_lookup::body_scope_type_lookup::type_declares_enum_constant(
            ctx, owner, name,
        )
        .then(|| (owner, name.clone()))
    };
    match &ctx.bwsm.body.exprs[label] {
        Expr::Path(path) => {
            let name = path.segments.last()?;
            match ctx.in_progress.path_resolutions.get(label) {
                Some(ResolvedName::Member { owner, .. }) => constant(*owner, name),
                // An enum switch's simple label resolves against its enum,
                // past the scope chain.
                None if path.segments.len() == 1 => match selector {
                    Some(Selector::Enum(owner)) => constant(owner, name),
                    _ => None,
                },
                _ => None,
            }
        }
        Expr::FieldAccess { receiver, name } => {
            match ctx.in_progress.field_resolutions.get(label) {
                Some(Some((owner, _))) => constant(*owner, name),
                // A qualifier that names a type makes a static access.
                _ => match ctx.in_progress.expr_tys.get(*receiver) {
                    Some(InferTy::Resolved(t))
                        if ctx.in_progress.is_type_name(*receiver)
                            || matches!(
                                ctx.in_progress.path_resolutions.get(*receiver),
                                Some(ResolvedName::Type(_))
                            ) =>
                    {
                        match t.kind(ctx.db) {
                            TypeKind::Applied { base, .. } => constant(*base, name),
                            _ => None,
                        }
                    }
                    _ => None,
                },
            }
        }
        _ => None,
    }
}

fn is_null(ctx: &InferenceContext<'_>, label: ExprId<'_>) -> bool {
    matches!(
        &ctx.bwsm.body.exprs[label],
        Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Null)
    )
}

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
        None => enum_constant(ctx, label, selector)
            .map(|(owner, name)| LabelValue::EnumConstant(owner, name)),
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
        InferTy::Resolved(t)
            if matches!(
                t.kind(ctx.db),
                TypeKind::Applied { .. } | TypeKind::Array(_)
            ) =>
        {
            Some(*t)
        }
        InferTy::Resolved(t)
            if java_preview && matches!(t.kind(ctx.db), TypeKind::Primitive(_)) =>
        {
            Some(*t)
        }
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
