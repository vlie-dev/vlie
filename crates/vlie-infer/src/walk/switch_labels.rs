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
use vlie_common::{Diagnostic, DiagnosticKind, JavaFeature};
use vlie_hir::{CaseLabelSite, Expr, ExprId, LiteralKind, Pat, SwitchCaseSite};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::constant::Constant;
use vlie_types::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::SubtypeChecker;
use crate::context::InferenceContext;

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
    use vlie_types::constant::Operand;
    let integral = |p| {
        matches!(
            p,
            PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char | PrimitiveType::Int
        )
    };
    let InferTy::Resolved(t) = ty else {
        return None;
    };
    match super::flow::java_operand(ctx.db, ty)? {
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
                vlie_def::DeclKind::Enum => Some(Selector::Enum(*base)),
                vlie_def::DeclKind::Error => None,
                _ => Some(Selector::Other(*t)),
            },
            TypeKind::Array(_) => Some(Selector::Other(*t)),
            _ => None,
        },
    }
}

/// What a label that is a name denotes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Named<'db> {
    /// An enum constant, by its enum and name, and whether the label
    /// qualifies it.
    EnumConstant {
        owner: TypeId<'db>,
        name: SmolStr,
        qualified: bool,
    },
    /// A variable that is no enum constant: a field or a local.
    Variable,
    /// Anything else, or a name that didn't resolve.
    Other,
}

fn named<'db>(
    ctx: &InferenceContext<'db>,
    label: ExprId<'db>,
    selector: Option<Selector<'db>>,
) -> Named<'db> {
    let member = |owner: TypeId<'db>, name: &SmolStr, qualified: bool| {
        if super::resolve::type_declares_enum_constant(ctx, owner, name) {
            Named::EnumConstant {
                owner,
                name: name.clone(),
                qualified,
            }
        } else {
            Named::Variable
        }
    };
    match &ctx.bwsm.body.exprs[label] {
        Expr::Path(path) => {
            let Some(name) = path.segments.last() else {
                return Named::Other;
            };
            let qualified = path.segments.len() > 1;
            match ctx.in_progress.path_resolutions.get(label) {
                Some(ResolvedName::Member { owner, .. }) => member(*owner, name, qualified),
                Some(ResolvedName::Local(_) | ResolvedName::Captured { .. }) => Named::Variable,
                // An enum switch's simple label resolves against the enum
                // itself, past the scope chain.
                None => match selector {
                    Some(Selector::Enum(tid))
                        if !qualified
                            && super::resolve::type_declares_enum_constant(ctx, tid, name) =>
                    {
                        Named::EnumConstant {
                            owner: tid,
                            name: name.clone(),
                            qualified,
                        }
                    }
                    _ => Named::Other,
                },
                _ => Named::Other,
            }
        }
        Expr::FieldAccess { receiver, name } => {
            match ctx.in_progress.field_resolutions.get(label) {
                Some(Some((owner, _))) => member(*owner, name, true),
                // A qualifier that names a type, as in `Color.RED`, makes a
                // static access whose owner is that type.
                _ => match ctx.in_progress.expr_tys.get(*receiver) {
                    Some(InferTy::Resolved(t))
                        if ctx.in_progress.is_type_name(*receiver)
                            || matches!(
                                ctx.in_progress.path_resolutions.get(*receiver),
                                Some(ResolvedName::Type(_))
                            ) =>
                    {
                        match t.kind(ctx.db) {
                            TypeKind::Applied { base, .. } => member(*base, name, true),
                            _ => Named::Other,
                        }
                    }
                    _ => Named::Other,
                },
            }
        }
        _ => Named::Other,
    }
}

fn is_null(ctx: &InferenceContext<'_>, label: ExprId<'_>) -> bool {
    matches!(
        &ctx.bwsm.body.exprs[label],
        Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Null)
    )
}

/// The reference type a value of `ty` converts to by boxing, or `ty` itself.
fn boxed<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    match ty.kind(ctx.db) {
        TypeKind::Primitive(p) => {
            crate::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view)
        }
        _ => ty,
    }
}

fn push<'db>(ctx: &mut InferenceContext<'db>, kind: DiagnosticKind, label: ExprId<'db>) {
    let range = ctx.expr_diagnostic_range(label);
    ctx.in_progress
        .diagnostics
        .push(Diagnostic::new(kind, range));
}

/// Checks one case label once it is typed, against the selector's type
/// `selector_ty` (JLS 14.11.1). javac attributes a label against the
/// selector's type first, so a label whose type doesn't convert to it is a
/// type error, and these rules apply only to one whose type does.
pub(super) fn check_case_label<'db>(
    ctx: &mut InferenceContext<'db>,
    label: ExprId<'db>,
    selector_ty: &InferTy<'db>,
) {
    let Some(selector) = selector(ctx, selector_ty) else {
        return;
    };
    if is_null(ctx, label) {
        // A `null` label needs a reference selector: javac attributes it
        // against the selector's type, and `null` doesn't convert to a
        // primitive (JLS 14.11.1, JEP 507).
        if let InferTy::Resolved(t) = selector_ty
            && !t.has_error(ctx.db)
            && matches!(t.kind(ctx.db), TypeKind::Primitive(_))
        {
            let args = [
                SmolStr::new("<null>"),
                SmolStr::new(ctx.type_printer().display_type(*t)),
            ];
            let range = ctx.expr_diagnostic_range(label);
            ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::TypeMismatch,
                range,
                args,
            ));
        }
        return;
    }
    // A literal label keeps its literal's own type until a context narrows
    // it; as a label it has its plain primitive type.
    let literal = |p| Type::new(ctx.db, TypeKind::Primitive(p), Nullability::NotNull);
    let label_ty = match ctx.expr_ty(label) {
        InferTy::Resolved(t) => t,
        InferTy::IntLiteral => literal(PrimitiveType::Int),
        InferTy::LongLiteral => literal(PrimitiveType::Long),
        InferTy::FloatLiteral => literal(PrimitiveType::Float),
        InferTy::DoubleLiteral => literal(PrimitiveType::Double),
        _ => return,
    };
    if label_ty.has_error(ctx.db) {
        return;
    }
    let value = ctx.constant_value(label);
    let named = named(ctx, label, Some(selector));
    let converts = |ctx: &InferenceContext<'db>, to: Type<'db>| {
        SubtypeChecker::new(ctx.db, ctx.view).is_subtype(boxed(ctx, label_ty), to)
    };
    match selector {
        Selector::Enum(tid) => match named {
            Named::Variable if matches!(label_ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == tid) =>
            {
                push(ctx, DiagnosticKind::EnumCaseLabelNotConstant, label);
            }
            Named::EnumConstant {
                owner,
                qualified: true,
                ..
            } if owner == tid
                && !JavaFeature::PatternMatchingSwitch.allowed_in(
                    &vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db)),
                ) =>
            {
                push(ctx, DiagnosticKind::QualifiedEnumCaseLabel, label);
            }
            _ => {}
        },
        Selector::Integral | Selector::String if value.is_none() && named == Named::Variable => {
            let fits = match super::flow::java_operand(ctx.db, &InferTy::Resolved(label_ty)) {
                Some(
                    vlie_types::constant::Operand::Primitive(p)
                    | vlie_types::constant::Operand::Boxed(p),
                ) => {
                    selector == Selector::Integral
                        && matches!(
                            p,
                            PrimitiveType::Byte
                                | PrimitiveType::Short
                                | PrimitiveType::Char
                                | PrimitiveType::Int
                        )
                }
                Some(vlie_types::constant::Operand::String) => selector == Selector::String,
                _ => false,
            };
            if fits
                && let InferTy::Resolved(selector_ty) = selector_ty
                && !selector_ty.has_error(ctx.db)
            {
                let args = [SmolStr::new(ctx.type_printer().display_type(*selector_ty))];
                let range = ctx.expr_diagnostic_range(label);
                ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                    DiagnosticKind::NonConstantCaseLabel,
                    range,
                    args,
                ));
            }
        }
        Selector::Integral | Selector::String => {}
        Selector::PrimitivePreview(p) => match value {
            None if named == Named::Variable => {
                let compatible =
                    match super::flow::java_operand(ctx.db, &InferTy::Resolved(label_ty)) {
                        Some(
                            vlie_types::constant::Operand::Primitive(q)
                            | vlie_types::constant::Operand::Boxed(q),
                        ) => {
                            q == p || crate::subtype_checker::primitives::can_widen_primitive(q, p)
                        }
                        _ => false,
                    };
                if compatible {
                    push(ctx, DiagnosticKind::PatternOrEnumConstantRequired, label);
                }
            }
            Some(val) => {
                // Under JEP 507 a `boolean`/`long`/`float`/`double` switch
                // accepts only constants of the exact selector type; a
                // widening constant (`case 1` on `long`/`float`/`double`,
                // `case 1L` on `float`/`double`, `case 1.0f` on `double`)
                // reports J22013.
                if let Some(q) = val.primitive()
                    && q != p
                    && crate::subtype_checker::primitives::can_widen_primitive(q, p)
                {
                    let printer = ctx.type_printer();
                    let args = [
                        SmolStr::new(printer.display_type(label_ty)),
                        SmolStr::new(printer.display_type(literal(p))),
                    ];
                    let range = ctx.expr_diagnostic_range(label);
                    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                        DiagnosticKind::CaseConstantIncompatibleWithSelector,
                        range,
                        args,
                    ));
                }
            }
            None => {}
        },
        Selector::Other(selector_ty) => match value {
            None if named == Named::Variable && converts(ctx, selector_ty) => {
                push(ctx, DiagnosticKind::PatternOrEnumConstantRequired, label);
            }
            Some(_) => {
                // A constant of the selector's own boxed type is a pattern
                // switch's one constant label.
                // Compared without nullability, which a selector's declared
                // type carries and a constant's box doesn't.
                let label_ref = boxed(ctx, label_ty);
                let same = label_ref.with_nullability_stripped(ctx.db)
                    == selector_ty.with_nullability_stripped(ctx.db);
                if same || !converts(ctx, selector_ty) || selector_ty.has_error(ctx.db) {
                    return;
                }
                let printer = ctx.type_printer();
                let args = [
                    SmolStr::new(printer.display_type(label_ty)),
                    SmolStr::new(printer.display_type(selector_ty)),
                ];
                let range = ctx.expr_diagnostic_range(label);
                ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                    DiagnosticKind::CaseConstantIncompatibleWithSelector,
                    range,
                    args,
                ));
            }
            None => {}
        },
    }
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
    String(vlie_types::constant::ConstantString),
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
                let boxed_const =
                    crate::subtype_checker::primitives::boxed_type(p, ctx.db, ctx.view);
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
        None => super::entry::string_type(ctx.db, ctx.view),
    }
}

/// Checks the labels of each Java switch in the body together, in source
/// order, once the body is typed.
pub(crate) fn check_switch_labels(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != vlie_common::Language::Java {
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
        super::flow::java_operand(ctx.db, selector_ty),
        Some(
            vlie_types::constant::Operand::Primitive(PrimitiveType::Boolean)
                | vlie_types::constant::Operand::Boxed(PrimitiveType::Boolean)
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
                    let pattern_ty = super::resolve::resolve_type_ref_in_body_scope(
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
                                crate::castability::is_unconditional_pattern_match(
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
                            crate::castability::is_unconditional_pattern_match(
                                ctx.db, ctx.view, pattern_ty, earlier,
                            ) == Some(true)
                        });
                    if dominated {
                        found.push(Diagnostic::new(DiagnosticKind::PatternDominated, range));
                    }
                    let valid_for_dominance = match pattern_ty.kind(ctx.db) {
                        TypeKind::Applied { base, .. } => {
                            ctx.type_decl(*base).kind(ctx.db) != vlie_def::DeclKind::Error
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
                            crate::castability::is_unconditional_pattern_match(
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

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn add_object_stub(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class Boolean {}");
    }

    #[test]
    fn object_switch_with_boolean_cases_and_default_does_not_report_boolean_exhaustiveness() {
        let (mut db, sf) = TestDb::single_java(
            "
            class Use {
                int test(Object obj) {
                    switch (obj) {
                        case true:
                        case false:
                        default:
                            return 0;
                    }
                }
            }
            ",
        );
        add_object_stub(&mut db);
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::DefaultAndBothBooleanValues),
            "Object switch must not report DefaultAndBothBooleanValues: {diags:?}"
        );
    }

    #[test]
    fn unresolved_case_variable_does_not_cascade_pattern_required() {
        let (mut db, sf) = TestDb::single_java(
            "
            class Use {
                int test(Object obj) {
                    Unknown u = null;
                    switch (obj) {
                        case u:
                            return 1;
                        default:
                            return 0;
                    }
                }
            }
            ",
        );
        add_object_stub(&mut db);
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        assert!(
            !diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::PatternOrEnumConstantRequired),
            "unresolved case label must not cascade PatternOrEnumConstantRequired: {diags:?}"
        );
    }
}
