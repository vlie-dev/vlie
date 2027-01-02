// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J27022 for each use of a preview language feature, with preview on.
//!
//! javac warns under `-Xlint:preview` at every use of a preview feature in a
//! release that has it only as a preview and with `--enable-preview` set.
//! Primitive types in patterns (JEP 507) are the one such feature Vlie
//! analyzes: javac checks it at six places in `Attr`, of which this covers a
//! switch selector, a case constant and a case pattern, and an `instanceof`
//! operand and pattern, each of a primitive type.

use smol_str::SmolStr;
use vlie_core::{FeatureStatus, JavaFeature};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, FunctionLoc, Pat, PatId, TypeRefSource};
use vlie_item_tree::{PrimitiveType, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::TypeKind;

use super::version_gates::parenthesized_selector;
use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// J27022 at each use of primitive types in patterns while preview is on.
pub(super) struct PreviewFeatureUseCheck;

impl HirFileCheck for PreviewFeatureUseCheck {
    fn name(&self) -> &'static str {
        "PreviewFeatureUseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::PreviewFeatureUse]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let feature = JavaFeature::PrimitivePatterns;
        let versions = vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()));
        if !versions.java_preview
            || (versions.java != versions.java_compiler && !versions.java_force_preview)
            || feature.status(versions.java) != FeatureStatus::Preview
        {
            return;
        }
        if !cx.check_enabled(DiagnosticKind::PreviewFeatureUse) {
            return;
        }
        let db = cx.db();
        let root = cx.cst_root();
        let name = SmolStr::new(feature.row().name);
        for at in cx
            .functions()
            .into_iter()
            .chain(vlie_hir_queries::file_field_initializers(db, cx.file()))
            .flat_map(|func| {
                vlie_runtime::counters::record_check(DiagnosticKind::PreviewFeatureUse);
                primitive_pattern_uses(cx, &root, func)
            })
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::PreviewFeatureUse,
                at,
                [name.clone()],
            ));
        }
    }
}

/// Where javac checks primitive types in patterns in `func`: the parenthesized
/// selector of a switch on a `boolean`, `long`, `float` or `double`, the
/// constant of a case of such a type (on a compatible selector), a case
/// pattern of a primitive type, an `instanceof` whose operand is primitive, an
/// `instanceof` pattern of a primitive type, and a primitive-converting record
/// pattern component.
pub(super) fn primitive_pattern_uses<'db>(
    cx: &SemanticContext<'db>,
    root: &SyntaxNode,
    func: FunctionLoc<'db>,
) -> Vec<rowan::TextRange> {
    let db = cx.db();
    let bwsm = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let inference = vlie_inference_bodies::inference(db, func);
    let expr_range = |id| {
        bwsm.source_map
            .expr_source(id)
            .and_then(|ptr| ptr.as_ref())
            .map(|ptr| ptr.file_range(body_base))
    };
    let primitive_of = |id| {
        inference
            .expr_types
            .get(id)
            .and_then(|ty| match ty.kind(db) {
                TypeKind::Primitive(p) => Some(*p),
                _ => None,
            })
    };
    let mut found = Vec::new();
    for (expr_id, expr) in bwsm.body.exprs.iter() {
        match expr {
            Expr::Match {
                scrutinee, arms, ..
            } => {
                let beyond_int = |p: vlie_type_model::PrimitiveType| {
                    matches!(
                        p,
                        vlie_type_model::PrimitiveType::Boolean
                            | vlie_type_model::PrimitiveType::Long
                            | vlie_type_model::PrimitiveType::Float
                            | vlie_type_model::PrimitiveType::Double
                    )
                };
                if primitive_of(*scrutinee).is_some_and(beyond_int)
                    && let Some(selector) =
                        expr_range(expr_id).and_then(|r| parenthesized_selector(root, r))
                {
                    found.push(selector);
                }
                let selector_ty = inference.expr_types.get(*scrutinee);
                let allows_beyond_int_constant = |p: vlie_type_model::PrimitiveType| -> bool {
                    let Some(sel) = selector_ty else {
                        return false;
                    };
                    match sel.kind(db) {
                        TypeKind::Primitive(sp) => beyond_int(*sp),
                        TypeKind::Applied { base, .. } => {
                            let fqn = base.fqn(db);
                            if [
                                vlie_salsa::WellKnownType::JavaLangString,
                                vlie_salsa::WellKnownType::JavaLangCharacter,
                                vlie_salsa::WellKnownType::JavaLangByte,
                                vlie_salsa::WellKnownType::JavaLangShort,
                                vlie_salsa::WellKnownType::JavaLangInteger,
                            ]
                            .into_iter()
                            .any(|known| fqn.is(known))
                                || vlie_declaration_index::type_decl_in(db, cx.view(), *base)
                                    .kind(db)
                                    == vlie_declaration_types::DeclKind::Enum
                            {
                                return false;
                            }
                            let boxed_name = p.boxed_class_name();
                            let simple = boxed_name.rsplit('.').next().unwrap_or(boxed_name);
                            let Some(boxed_id) =
                                vlie_analysis_declarations_java::checked::resolve_fqn(
                                    cx,
                                    &["java", "lang"],
                                    simple,
                                )
                            else {
                                return true;
                            };
                            let boxed = vlie_type_model::Type::new(
                                db,
                                TypeKind::Applied {
                                    base: boxed_id,
                                    args: Box::new([]),
                                    outer: None,
                                },
                                vlie_type_model::Nullability::NotNull,
                            );
                            vlie_inference_bodies::is_subtype_in_scope(db, cx.view(), boxed, sel)
                        }
                        _ => false,
                    }
                };
                let mut pats: Vec<PatId<'db>> = arms.iter().map(|arm| arm.pat).collect();
                found.extend(
                    pats.iter()
                        .flat_map(|&p| record_component_uses(cx, &bwsm, &inference, p, body_base)),
                );
                while let Some(pat) = pats.pop() {
                    match &bwsm.body.pats[pat] {
                        Pat::Or(alternatives) => pats.extend(alternatives.iter().copied()),
                        Pat::Bind {
                            subpat: Some(sub), ..
                        } => pats.push(*sub),
                        Pat::Literal(constant) => {
                            if let Some(p) = primitive_of(*constant)
                                && beyond_int(p)
                                && allows_beyond_int_constant(p)
                                && let Some(range) = expr_range(*constant)
                            {
                                found.push(range);
                            }
                        }
                        Pat::TypeTest { type_ref, .. }
                            if matches!(type_ref.unannotated(),
                                TypeRef::Primitive(p) if *p != PrimitiveType::Void) =>
                        {
                            if let Some(range) = bwsm
                                .source_map
                                .pat_source(pat)
                                .and_then(|ptr| ptr.as_ref())
                                .map(|ptr| ptr.file_range(body_base))
                            {
                                found.push(range);
                            }
                        }
                        _ => {}
                    }
                }
            }
            Expr::TypeCheck {
                expr: operand,
                target_type,
                pattern,
                ..
            } => {
                if let Some(pattern) = pattern {
                    found.extend(record_component_uses(
                        cx, &bwsm, &inference, *pattern, body_base,
                    ));
                }
                if primitive_of(*operand).is_some()
                    && let Some(range) = expr_range(*operand)
                {
                    found.push(range);
                }
                if matches!(target_type.unannotated(), TypeRef::Primitive(p) if *p != PrimitiveType::Void)
                    && let Some(pattern) = expr_range(expr_id).and_then(|r| pattern_start(root, r))
                {
                    found.push(pattern);
                }
            }
            _ => {}
        }
    }
    found
}

/// The nested patterns of the record patterns in `root` whose type and the
/// record component they match differ and one of them is primitive, the
/// sixth place javac checks primitive types in patterns
/// (`Attr.checkCastablePattern` from `visitRecordPattern`). A pair javac
/// can't cast between is an error of its own and isn't counted; where
/// castability isn't certain from the types alone, nothing is.
fn record_component_uses<'db>(
    cx: &SemanticContext<'db>,
    bwsm: &vlie_hir_queries::BodyWithSourceMap<'db>,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    root: PatId<'db>,
    body_base: rowan::TextSize,
) -> Vec<rowan::TextRange> {
    let db = cx.db();
    let mut found = Vec::new();
    let mut pats = vec![root];
    while let Some(pat) = pats.pop() {
        match &bwsm.body.pats[pat] {
            Pat::Or(alternatives) => pats.extend(alternatives.iter().copied()),
            Pat::Bind {
                subpat: Some(sub), ..
            } => pats.push(*sub),
            Pat::Destructure { fields, .. } => {
                for &field in fields.iter() {
                    pats.push(field);
                    let Some(component) = inference.record_component_type(field) else {
                        continue;
                    };
                    let Pat::TypeTest { type_ref, .. } = &bwsm.body.pats[field] else {
                        continue;
                    };
                    if type_ref.is_var() {
                        continue;
                    }
                    // Attribution records the type of the written pattern
                    // independently of whether that pattern binds a name.
                    let Some(pattern) =
                        inference.type_ref_resolution(&TypeRefSource::Pattern { pat: field })
                    else {
                        continue;
                    };
                    let component_kind = component.kind(db);
                    let pattern_kind = pattern.kind(db);
                    let preview = match (component_kind, pattern_kind) {
                        (TypeKind::Primitive(a), TypeKind::Primitive(b)) if a == b => false,
                        (TypeKind::Primitive(_), _) | (_, TypeKind::Primitive(_)) => {
                            vlie_inference_bodies::castability(db, cx.view(), component, pattern)
                                == vlie_inference_bodies::Castability::Checked
                        }
                        _ => false,
                    };
                    if preview
                        && let Some(range) = bwsm
                            .source_map
                            .pat_source(field)
                            .and_then(|ptr| ptr.as_ref())
                            .map(|ptr| ptr.file_range(body_base))
                    {
                        found.push(range);
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// The range of the first element after the `instanceof` keyword of the test
/// at `range`: the pattern, or the type of a test with no binding.
fn pattern_start(root: &SyntaxNode, range: rowan::TextRange) -> Option<rowan::TextRange> {
    let covering = match root.covering_element(range) {
        rowan::NodeOrToken::Node(n) => Some(n),
        rowan::NodeOrToken::Token(t) => t.parent(),
    };
    let test = covering?
        .ancestors()
        .find(|n| n.kind() == SyntaxKind::INSTANCEOF_EXPR)?;
    test.children_with_tokens()
        .skip_while(|e| e.kind() != SyntaxKind::INSTANCEOF_KW)
        .skip(1)
        .find(|e| !e.kind().is_trivia())
        .map(|e| e.text_range())
}
