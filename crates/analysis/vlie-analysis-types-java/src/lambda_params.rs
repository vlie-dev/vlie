// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac attributes after it rejects a lambda parameter list that mixes
//! styles, as `(int x, y)` or `(x, var y)` (J01066).
//!
//! javac's parser reads a name with no type in such a list as a type with no
//! name, so attribution reports the type `y` as unresolved, and a `var`
//! parameter in a list that starts with a typed one has nothing to infer its
//! type from. The lowering to the body model drops the parameter `y`, so a use
//! of it in the body is reported as unresolved there.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::{named_ref, resolve_class_including_local};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J06007 for the type a mixed lambda list reads an untyped name as, and
/// J02002 for a `var` parameter of a list whose first parameter is typed.
pub struct MixedLambdaAttributionCheck;

impl SemanticCheck for MixedLambdaAttributionCheck {
    fn name(&self) -> &'static str {
        "MixedLambdaAttributionCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::UnresolvedTypeRef,
            DiagnosticKind::JVarWithoutInitializer,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(MixedLambdaAttributionVisitor)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Var,
    Explicit,
    Untyped,
}

fn style(param: &SyntaxNode, release: vlie_core::JavaVersion) -> Style {
    if param.children().any(|c| c.kind() == SyntaxKind::VAR_TYPE) {
        if release.restricts_type_name("var") {
            Style::Var
        } else {
            Style::Explicit
        }
    } else if param.children().any(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_TYPE
                | SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::WILDCARD_TYPE
        )
    }) {
        Style::Explicit
    } else {
        Style::Untyped
    }
}

/// The identifier token of a parameter's name.
fn name_token(param: &SyntaxNode) -> Option<SyntaxToken> {
    param
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)?
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

struct MixedLambdaAttributionVisitor;

impl SemanticVisitor for MixedLambdaAttributionVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::LAMBDA_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(list) = node.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST) else {
            return;
        };
        let params: Vec<SyntaxNode> = list
            .children()
            .filter(|c| c.kind() == SyntaxKind::PARAM)
            .collect();
        let release = vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db())).java;
        let Some(first) = params.first().map(|param| style(param, release)) else {
            return;
        };
        if params.iter().all(|p| style(p, release) == first) {
            return;
        }
        for param in &params {
            let Some(name) = name_token(param) else {
                continue;
            };
            match style(param, release) {
                Style::Untyped => {
                    if !cx.names_type_variable(param, name.text())
                        && resolve_class_including_local(cx, param, &named_ref(name.text()))
                            .is_none()
                    {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::UnresolvedTypeRef,
                            name.text_range(),
                            [SmolStr::new(name.text())],
                        ));
                    }
                }
                // A list that starts with a `var` parameter is implicit, and
                // `var` there infers its type from the target.
                Style::Var if first != Style::Var => {
                    out.push(
                        Diagnostic::new(DiagnosticKind::JVarWithoutInitializer, name.text_range())
                            .with_javac_stage(JavacStage::Attribution),
                    );
                }
                _ => {}
            }
        }
    }
}
