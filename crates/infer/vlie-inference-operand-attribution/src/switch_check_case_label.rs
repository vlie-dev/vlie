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

use smol_str::SmolStr;
use vlie_core::JavaFeature;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId, LiteralKind};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// Checks one case label once it is typed, against the selector's type
/// `selector_ty` (JLS 14.11.1). javac attributes a label against the
/// selector's type first, so a label whose type doesn't convert to it is a
/// type error, and these rules apply only to one whose type does.
pub fn check_case_label<'db>(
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
        vlie_inference_context::context::is_subtype_in_scope(
            ctx.db,
            ctx.view,
            boxed(ctx, label_ty),
            to,
        )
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
            let fits = match vlie_inference_type_attribution::operand_attribution::java_operand(
                ctx.db,
                &InferTy::Resolved(label_ty),
            ) {
                Some(
                    vlie_type_model::constant::Operand::Primitive(p)
                    | vlie_type_model::constant::Operand::Boxed(p),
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
                Some(vlie_type_model::constant::Operand::String) => selector == Selector::String,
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
                let compatible = match vlie_inference_type_attribution::operand_attribution::java_operand(
                    ctx.db,
                    &InferTy::Resolved(label_ty),
                ) {
                    Some(
                        vlie_type_model::constant::Operand::Primitive(q)
                        | vlie_type_model::constant::Operand::Boxed(q),
                    ) => {
                        q == p
                            || vlie_type_relations::subtype_checker::primitives::can_widen_primitive(
                                q, p,
                            )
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
                    && vlie_type_relations::subtype_checker::primitives::can_widen_primitive(q, p)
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
            None if !matches!(named, Named::EnumConstant { .. })
                && !ctx.in_progress.is_type_name(label) =>
            {
                let is_rigid = matches!(
                    selector_ty.kind(ctx.db),
                    TypeKind::TypeParam { .. } | TypeKind::Captured { .. }
                );
                if converts(ctx, selector_ty) {
                    if vlie_inference_context::utils::java_switch_selector_unboxes_to_int(
                        ctx.db,
                        ctx.view,
                        selector_ty,
                    ) {
                        let args = [SmolStr::new(ctx.type_printer().display_type(selector_ty))];
                        let range = ctx.expr_diagnostic_range(label);
                        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                            DiagnosticKind::NonConstantCaseLabel,
                            range,
                            args,
                        ));
                    } else if named == Named::Variable || is_rigid {
                        push(ctx, DiagnosticKind::PatternOrEnumConstantRequired, label);
                    }
                } else if is_rigid && !selector_ty.has_error(ctx.db) {
                    let printer = ctx.type_printer();
                    let args = [
                        SmolStr::new(printer.display_type(label_ty)),
                        SmolStr::new(printer.display_type(selector_ty)),
                    ];
                    let range = ctx.expr_diagnostic_range(label);
                    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                        DiagnosticKind::TypeMismatch,
                        range,
                        args,
                    ));
                    ctx.in_progress
                        .record_expr(label, InferTy::Resolved(Type::new_error(ctx.db)));
                }
            }
            Some(_) => {
                // A constant of the selector's own boxed type is a pattern
                // switch's one constant label.
                // Compared without nullability, which a selector's declared
                // type carries and a constant's box doesn't.
                let label_ref = boxed(ctx, label_ty);
                let same = label_ref.with_nullability_stripped(ctx.db)
                    == selector_ty.with_nullability_stripped(ctx.db);
                if same || selector_ty.has_error(ctx.db) || label_ref.has_error(ctx.db) {
                    return;
                }
                let compatible = converts(ctx, selector_ty);
                // Primitive-wrapper constants are already attributed by
                // check_case_constant, including their incompatible values.
                if !compatible
                    && matches!(selector_ty.kind(ctx.db),
                    TypeKind::Applied { base, .. } if vlie_type_relations::boxed_primitive_of(ctx.db, *base).is_some())
                {
                    return;
                }
                let printer = ctx.type_printer();
                let args = [
                    SmolStr::new(printer.display_type(label_ty)),
                    SmolStr::new(printer.display_type(selector_ty)),
                ];
                let range = ctx.expr_diagnostic_range(label);
                let kind = if compatible {
                    DiagnosticKind::CaseConstantIncompatibleWithSelector
                } else {
                    DiagnosticKind::TypeMismatch
                };
                ctx.in_progress
                    .diagnostics
                    .push(Diagnostic::with_args(kind, range, args));
                if !compatible {
                    ctx.in_progress
                        .record_expr(label, InferTy::Resolved(Type::new_error(ctx.db)));
                }
            }
            None => {}
        },
    }
}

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
    if matches!(
        t.kind(ctx.db),
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. }
    ) {
        return Some(Selector::Other(*t));
    }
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
        if vlie_inference_type_lookup::body_scope_type_lookup::type_declares_enum_constant(
            ctx, owner, name,
        ) {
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
                            && vlie_inference_type_lookup::body_scope_type_lookup::type_declares_enum_constant(
                                ctx, tid, name,
                            ) =>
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
            vlie_type_relations::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view)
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
