// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J27014 for the rows of the Java feature table whose use depends on an
//! expression's type, which the syntax-stage gates can't see.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, FeatureStatus, JavaFeature, SyntaxKind};
use vlie_hir::{Expr, FunctionLoc};
use vlie_parser::SyntaxNode;
use vlie_salsa::WellKnownType;
use vlie_types::TypeKind;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J27014 for a type pattern in `instanceof` that its operand's type always
/// matches, below release 21 (JEP 441). javac reports it once per file, at
/// the first such `instanceof`.
pub struct JavaUnconditionalInstanceofPatternCheck;

impl SemanticCheck for JavaUnconditionalInstanceofPatternCheck {
    fn name(&self) -> &'static str {
        "JavaUnconditionalInstanceofPatternCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JFeatureBelowMinVersion]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(UnconditionalInstanceofPatternVisitor)
    }
}

/// The rule reads inferred types from whole bodies, so the work happens in
/// `finish`, which the driver calls once per file.
struct UnconditionalInstanceofPatternVisitor;

impl SemanticVisitor for UnconditionalInstanceofPatternVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::INSTANCEOF_EXPR]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let feature = JavaFeature::UnconditionalInstanceofPattern;
        let versions = vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()));
        // Below the release with type patterns in `instanceof`, the pattern
        // itself is the syntax stage's report.
        if feature.status(versions.java) == FeatureStatus::Final
            || JavaFeature::PatternMatchingInstanceof.status(versions.java) != FeatureStatus::Final
        {
            return;
        }
        let db = cx.db();
        let root = cx.cst_root();
        let first = cx
            .functions()
            .into_iter()
            .chain(vlie_hir::file_field_initializers(db, cx.file()))
            .flat_map(|func| unconditional_instanceof_keywords(cx, &root, func))
            .min_by_key(|range| range.start());
        let Some(at) = first else {
            return;
        };
        let row = feature.row();
        out.push(Diagnostic::with_args(
            row.code,
            at,
            [
                SmolStr::new(row.name),
                SmolStr::new(row.release.0.to_string()),
            ],
        ));
    }
}

/// J27014 for an `instanceof` whose type isn't reifiable (JLS 4.7), below
/// release 16 (JEP 394). javac reports it once per file, at the first such
/// `instanceof`, whether or not the cast it implies is checked.
pub struct JavaReifiableInstanceofTypeCheck;

impl SemanticCheck for JavaReifiableInstanceofTypeCheck {
    fn name(&self) -> &'static str {
        "JavaReifiableInstanceofTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JFeatureBelowMinVersion]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ReifiableInstanceofTypeVisitor)
    }
}

/// The rule reads resolved types from whole bodies, so the work happens in
/// `finish`.
struct ReifiableInstanceofTypeVisitor;

impl SemanticVisitor for ReifiableInstanceofTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::INSTANCEOF_EXPR]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let feature = JavaFeature::ReifiableTypesInstanceof;
        let versions = vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()));
        if feature.status(versions.java) == FeatureStatus::Final {
            return;
        }
        let db = cx.db();
        let root = cx.cst_root();
        let first = cx
            .functions()
            .into_iter()
            .chain(vlie_hir::file_field_initializers(db, cx.file()))
            .flat_map(|func| non_reifiable_instanceof_keywords(cx, &root, func))
            .min_by_key(|range| range.start());
        let Some(at) = first else {
            return;
        };
        let row = feature.row();
        out.push(Diagnostic::with_args(
            row.code,
            at,
            [
                SmolStr::new(row.name),
                SmolStr::new(row.release.0.to_string()),
            ],
        ));
    }
}

/// The `instanceof` keyword of each test in `func` whose type, as inference
/// resolved it, isn't reifiable. An unresolved type counts as reifiable, so
/// it reports nothing here.
fn non_reifiable_instanceof_keywords<'db>(
    cx: &SemanticContext<'db>,
    root: &SyntaxNode,
    func: FunctionLoc<'db>,
) -> Vec<rowan::TextRange> {
    let db = cx.db();
    let bwsm = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    bwsm.body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::TypeCheck { .. }))
        .filter(|(expr_id, _)| {
            inference
                .type_ref_resolution(&vlie_hir::TypeRefSource::TypeCheck { expr: *expr_id })
                .is_some_and(|tested| !tested.is_reifiable(db))
        })
        .filter_map(|(expr_id, _)| instanceof_keyword(&bwsm, root, expr_id))
        .collect()
}

/// The `instanceof` keyword of the type test `expr_id`.
fn instanceof_keyword<'db>(
    bwsm: &vlie_hir::BodyWithSourceMap<'db>,
    root: &SyntaxNode,
    expr_id: vlie_hir::ExprId<'db>,
) -> Option<rowan::TextRange> {
    let range = bwsm
        .source_map
        .expr_map_back
        .get(expr_id)
        .and_then(|ptr| ptr.as_ref())
        .map(|ptr| ptr.range)?;
    let covering = match root.covering_element(range) {
        rowan::NodeOrToken::Node(n) => Some(n),
        rowan::NodeOrToken::Token(t) => t.parent(),
    };
    covering
        .into_iter()
        .flat_map(|n| n.ancestors())
        .find(|n| n.kind() == SyntaxKind::INSTANCEOF_EXPR)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::INSTANCEOF_KW)
        })
        .map(|keyword| keyword.text_range())
}

/// J27006 for a switch whose selector is of a type no switch took before
/// release 21, `Object` say: only `char`, `byte`, `short`, `int`, their boxes,
/// `String` and an enum type were switchable (JLS 14.11 of release 17), and
/// javac gates any other selector as pattern matching for switch. It's
/// reported at the parenthesized selector; the aggregator keeps the file's
/// first use of the feature.
pub struct JavaPatternSwitchSelectorCheck;

impl SemanticCheck for JavaPatternSwitchSelectorCheck {
    fn name(&self) -> &'static str {
        "JavaPatternSwitchSelectorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JPatternMatchingSwitchBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PatternSwitchSelectorVisitor)
    }
}

/// The rule reads inferred selector types, so the work happens in `finish`.
struct PatternSwitchSelectorVisitor;

impl SemanticVisitor for PatternSwitchSelectorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SWITCH_STMT, SyntaxKind::SWITCH_EXPR]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let feature = JavaFeature::PatternMatchingSwitch;
        let versions = vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()));
        let forced = versions.java_force_preview;
        // javac's `Attr.handleSwitch` checks the selector through
        // `Preview.checkSourceLevel`, which `-XDforcePreview` makes report a
        // feature the release has as a preview: disabled at the file's first
        // use with preview off, and a `preview` lint warning at every use
        // with preview on.
        let kind = match feature.status_in(&versions) {
            FeatureStatus::Final => return,
            FeatureStatus::Preview
                if versions.java == vlie_common::JavaVersion::LATEST || forced =>
            {
                if !versions.java_preview {
                    DiagnosticKind::JPreviewFeatureDisabled
                } else if forced && cx.check_enabled(DiagnosticKind::PreviewFeatureUse) {
                    vlie_common::counters::record_check(DiagnosticKind::PreviewFeatureUse);
                    DiagnosticKind::PreviewFeatureUse
                } else {
                    return;
                }
            }
            FeatureStatus::Preview | FeatureStatus::Absent => feature.row().code,
        };
        let db = cx.db();
        let root = cx.cst_root();
        let mut selectors: Vec<_> = cx
            .functions()
            .into_iter()
            .chain(vlie_hir::file_field_initializers(db, cx.file()))
            .flat_map(|func| unswitchable_selectors(cx, &root, func))
            .collect();
        selectors.sort_by_key(|range| range.start());
        if kind != DiagnosticKind::PreviewFeatureUse {
            selectors.truncate(1);
        }
        for at in selectors {
            out.push(Diagnostic::with_args(
                kind,
                at,
                [SmolStr::new(feature.row().name)],
            ));
        }
    }
}

/// J27011 / J27013 for type-dependent uses of primitive types in patterns,
/// `instanceof`, and `switch` (JEP 507) when preview is disabled or the
/// target release is below the latest release: `boolean`/`long`/`float`/`double`
/// switch selectors and constant case labels, primitive `instanceof` operands,
/// and primitive-converting record pattern components. Syntax-level primitive
/// type patterns (`o instanceof int i`, `case int i`) are gated in
/// `vlie-parser`, and the aggregator keeps the file's first use.
pub struct JavaPrimitivePatternsGateCheck;

impl SemanticCheck for JavaPrimitivePatternsGateCheck {
    fn name(&self) -> &'static str {
        "JavaPrimitivePatternsGateCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JPrimitivePatternsUnsupported,
            DiagnosticKind::JPreviewFeatureDisabled,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PrimitivePatternsGateVisitor {
            has_candidate: false,
        })
    }
}

/// Reads inferred expression and record-component types across the file in
/// `finish` to find the earliest semantic JEP 507 use.
struct PrimitivePatternsGateVisitor {
    has_candidate: bool,
}

impl SemanticVisitor for PrimitivePatternsGateVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::SWITCH_STMT,
            SyntaxKind::SWITCH_EXPR,
            SyntaxKind::INSTANCEOF_EXPR,
        ]
    }

    fn visit(&mut self, _node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
        self.has_candidate = true;
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !self.has_candidate {
            return;
        }
        let feature = JavaFeature::PrimitivePatterns;
        let versions = vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()));
        let kind = match feature.status_in(&versions) {
            FeatureStatus::Final => return,
            FeatureStatus::Preview
                if versions.java == vlie_common::JavaVersion::LATEST
                    || versions.java_force_preview =>
            {
                if versions.java_preview {
                    return;
                }
                DiagnosticKind::JPreviewFeatureDisabled
            }
            FeatureStatus::Preview | FeatureStatus::Absent => feature.row().code,
        };
        let db = cx.db();
        let root = cx.cst_root();
        let first = cx
            .functions()
            .into_iter()
            .chain(vlie_hir::file_field_initializers(db, cx.file()))
            .flat_map(|func| super::preview_use::primitive_pattern_uses(cx, &root, func))
            .min_by_key(|range| range.start());
        let Some(at) = first else {
            return;
        };
        out.push(Diagnostic::with_args(
            kind,
            at,
            [SmolStr::new(feature.row().name)],
        ));
    }
}

/// The parenthesized selector of each switch in `func` whose selector type no
/// switch took before release 21.
fn unswitchable_selectors<'db>(
    cx: &SemanticContext<'db>,
    root: &SyntaxNode,
    func: FunctionLoc<'db>,
) -> Vec<rowan::TextRange> {
    let db = cx.db();
    let bwsm = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    let mut found = Vec::new();
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let Expr::Match { scrutinee, .. } = expr else {
            continue;
        };
        // A capture switches as its upper bound (JLS 14.11.1).
        let Some(selector_ty) = inference
            .expr_types
            .get(*scrutinee)
            .map(|t| t.capture_upper_bound(db))
        else {
            continue;
        };
        if !needs_pattern_switch(db, cx.view(), selector_ty) {
            continue;
        }
        let Some(range) = bwsm
            .source_map
            .expr_map_back
            .get(expr_id)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
        else {
            continue;
        };
        if let Some(selector) = parenthesized_selector(root, range) {
            found.push(selector);
        }
    }
    found
}

/// The parenthesized selector of the switch whose text range is `switch`.
pub(super) fn parenthesized_selector(
    root: &SyntaxNode,
    switch: rowan::TextRange,
) -> Option<rowan::TextRange> {
    let switch = root.descendants().find(|n| {
        matches!(n.kind(), SyntaxKind::SWITCH_STMT | SyntaxKind::SWITCH_EXPR)
            && n.text_range() == switch
    })?;
    let token = |kind: SyntaxKind| {
        switch
            .children_with_tokens()
            .filter_map(|c| c.into_token())
            .find(|t| t.kind() == kind)
    };
    let (open, close) = (token(SyntaxKind::L_PAREN)?, token(SyntaxKind::R_PAREN)?);
    Some(rowan::TextRange::new(
        open.text_range().start(),
        close.text_range().end(),
    ))
}

/// Whether a selector of type `ty` needed pattern matching for switch: a
/// class or array type other than the boxes of `char`, `byte`, `short` and
/// `int`, `String` and an enum. A type variable, a primitive and an
/// unresolved type are left alone, as is a local or anonymous class, whose
/// kind the declaration index doesn't hold.
fn needs_pattern_switch<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: vlie_types::Type<'db>,
) -> bool {
    match ty.kind(db) {
        TypeKind::Array(_) => true,
        TypeKind::Applied { base, .. } => {
            if !matches!(
                base.origin(db),
                vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
            ) {
                return false;
            }
            if matches!(
                vlie_def::type_decl_in(db, view, *base).kind(db),
                vlie_def::DeclKind::Enum
            ) {
                return false;
            }
            let fqn = base.fqn(db);
            let switchable = [
                WellKnownType::JavaLangString,
                WellKnownType::JavaLangCharacter,
                WellKnownType::JavaLangByte,
                WellKnownType::JavaLangShort,
                WellKnownType::JavaLangInteger,
            ]
            .into_iter()
            .any(|known| fqn.is(known));
            !switchable
        }
        _ => false,
    }
}

/// The `instanceof` keyword of each type-pattern test in `func` whose
/// operand's type is a subtype of the pattern's type.
fn unconditional_instanceof_keywords<'db>(
    cx: &SemanticContext<'db>,
    root: &SyntaxNode,
    func: FunctionLoc<'db>,
) -> Vec<rowan::TextRange> {
    let db = cx.db();
    let bwsm = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    let mut checker = vlie_infer::SubtypeChecker::new(db, cx.view());
    let mut found = Vec::new();
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        let Expr::TypeCheck {
            expr: operand,
            binding: Some(binding),
            pattern: None,
            negated: false,
            ..
        } = expr
        else {
            continue;
        };
        let Some(operand_ty) = inference
            .expr_types
            .get(*operand)
            .map(|t| t.capture_upper_bound(db))
        else {
            continue;
        };
        let Some(pattern_ty) = inference.binding_types.get(*binding).copied() else {
            continue;
        };
        let reference =
            |kind: &TypeKind<'db>| matches!(kind, TypeKind::Applied { .. } | TypeKind::Array(_));
        if !reference(operand_ty.kind(db)) || !reference(pattern_ty.kind(db)) {
            continue;
        }
        if !checker.is_subtype(operand_ty, pattern_ty) {
            continue;
        }
        let Some(range) = bwsm
            .source_map
            .expr_map_back
            .get(expr_id)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.range)
        else {
            continue;
        };
        let covering = match root.covering_element(range) {
            rowan::NodeOrToken::Node(n) => Some(n),
            rowan::NodeOrToken::Token(t) => t.parent(),
        };
        let keyword = covering
            .into_iter()
            .flat_map(|n| n.ancestors())
            .find(|n| n.kind() == SyntaxKind::INSTANCEOF_EXPR)
            .and_then(|n| {
                n.children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::INSTANCEOF_KW)
            });
        if let Some(keyword) = keyword {
            found.push(keyword.text_range());
        }
    }
    found
}
