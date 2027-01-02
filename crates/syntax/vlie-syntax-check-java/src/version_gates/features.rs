// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J27014 — shared language-version feature gate (`FeatureGateCheck`).

use vlie_core::{FileId, JavaFeature, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_java::{ConstructorDecl, HasBody};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::{AstNode, SyntaxNode};

use super::gate_reported_at;
use super::inner_and_underscore::static_members_of_inner_class;

/// J27014 — every feature of the feature table without a code of its own,
/// each found at the syntax that writes it and gated by `gate`.
pub(crate) struct FeatureGateCheck;

impl SyntaxCheck for FeatureGateCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JFeatureBelowMinVersion,
            DiagnosticKind::JPreviewFeatureDisabled,
            DiagnosticKind::PreviewFeatureUse,
            DiagnosticKind::JModifierNotAllowed,
        ]
    }

    fn name(&self) -> &'static str {
        "JFeatureGateCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        use SyntaxKind::*;
        let mut report_at =
            |feature: JavaFeature, range: rowan::TextRange, at: Option<rowan::TextSize>| {
                gate_reported_at(feature, context, range, at, out);
            };
        match node.kind() {
            METHOD_DECL => {
                let private = has_modifier(node, PRIVATE_KW);
                if private && enclosing_type_kind(node) == Some(INTERFACE_DECL) {
                    let open = node
                        .children()
                        .find(|c| c.kind() == PARAM_LIST)
                        .and_then(|l| {
                            l.children_with_tokens()
                                .find(|e| e.kind() == L_PAREN)
                                .map(|e| e.text_range().start())
                        });
                    report_at(
                        JavaFeature::PrivateInterfaceMethods,
                        vlie_syntax::positioning::declaration_header(node),
                        open,
                    );
                }
                if private
                    && !has_modifier(node, SyntaxKind::STATIC_KW)
                    && !has_modifier(node, SyntaxKind::FINAL_KW)
                    && has_annotation(node, "SafeVarargs")
                {
                    report_at(JavaFeature::PrivateSafeVarargs, name_range(node), None);
                }
            }
            NEW_EXPR => {
                let diamond = node
                    .children()
                    .filter(|c| c.kind() == CLASS_TYPE)
                    .flat_map(|t| t.children())
                    .find(|c| {
                        c.kind() == TYPE_ARG_LIST
                            && !c.children().any(|a| a.kind() != SyntaxKind::ERROR)
                    });
                if let Some(diamond) = diamond
                    && node.children().any(|c| c.kind() == CLASS_BODY)
                {
                    report_at(
                        JavaFeature::DiamondWithAnonymousClass,
                        diamond.text_range(),
                        None,
                    );
                }
            }
            RESOURCE_LIST => {
                for resource in node
                    .children()
                    .filter(|c| matches!(c.kind(), NAME_EXPR | FIELD_ACCESS_EXPR | THIS_EXPR))
                {
                    let after = resource
                        .last_token()
                        .and_then(|t| {
                            std::iter::successors(t.next_token(), |n| n.next_token())
                                .find(|n| !n.kind().is_trivia())
                        })
                        .map(|t| t.text_range().start());
                    report_at(
                        JavaFeature::TryResourceVariables,
                        resource.text_range(),
                        after,
                    );
                }
            }
            MODULE_DECL => report_at(
                JavaFeature::Modules,
                keyword_range(node, MODULE_KW_TEXT),
                None,
            ),
            PARAM if context.java_version().restricts_type_name("var") => {
                if node.parent().is_some_and(|p| {
                    p.kind() == LAMBDA_EXPR || p.parent().is_some_and(|g| g.kind() == LAMBDA_EXPR)
                }) && node.children().any(|c| c.kind() == VAR_TYPE)
                {
                    report_at(
                        JavaFeature::VarLambdaParameters,
                        vlie_syntax::positioning::declaration_header(node),
                        None,
                    );
                }
            }
            SWITCH_CASE | SWITCH_RULE => {
                if node.kind() == SWITCH_RULE {
                    let arrow = node
                        .children_with_tokens()
                        .find(|e| e.kind() == ARROW)
                        .map_or_else(|| case_label_range(node), |a| a.text_range());
                    report_at(JavaFeature::SwitchRules, arrow, None);
                }
                if let Some(second) = node
                    .children_with_tokens()
                    .take_while(|e| !matches!(e.kind(), ARROW | COLON))
                    .skip_while(|e| e.kind() != COMMA)
                    .find(|e| e.as_node().is_some())
                {
                    report_at(
                        JavaFeature::SwitchMultipleCaseLabels,
                        second.text_range(),
                        None,
                    );
                }
                if let Some(null) = node
                    .children_with_tokens()
                    .take_while(|e| !matches!(e.kind(), ARROW | COLON))
                    .filter_map(|e| e.into_node())
                    .find(|c| {
                        c.kind() == LITERAL_EXPR
                            && c.children_with_tokens().any(|t| t.kind() == NULL_LITERAL)
                    })
                {
                    report_at(JavaFeature::CaseNull, null.text_range(), None);
                }
            }
            ENUM_DECL | INTERFACE_DECL => {
                if node.parent().is_some_and(|p| {
                    matches!(p.kind(), BLOCK | SWITCH_CASE)
                        || (node.kind() == ENUM_DECL
                            && matches!(
                                p.kind(),
                                IF_STMT
                                    | WHILE_STMT
                                    | DO_WHILE_STMT
                                    | FOR_STMT
                                    | FOR_EACH_STMT
                                    | LABELED_STMT
                            ))
                }) {
                    report_at(
                        JavaFeature::LocalTypeDeclarations,
                        vlie_syntax::positioning::declaration_header(node),
                        None,
                    );
                }
            }
            CONSTRUCTOR_DECL => {
                if let Some(call) = constructor_call_after_statements(node) {
                    report_at(JavaFeature::FlexibleConstructorBodies, call, None);
                }
            }
            CLASS_BODY => static_members_of_inner_class(node, context, out),
            MODULE_DIRECTIVE => {
                let tokens: Vec<_> = node
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .filter(|t| !t.kind().is_trivia())
                    .map(|t| t.text().to_string())
                    .collect();
                if tokens.first().map(String::as_str) == Some("requires") {
                    let rest = &tokens[1..];
                    let mod_end = rest
                        .iter()
                        .position(|t| t != "static" && t != "transitive")
                        .unwrap_or(rest.len());
                    let has_transitive = rest[..mod_end].iter().any(|t| t == "transitive");
                    let target: Vec<&str> = rest[mod_end..].iter().map(String::as_str).collect();
                    if has_transitive && target == ["java", ".", "base", ";"] {
                        report_at(JavaFeature::JavaBaseTransitive, node.text_range(), None);
                    }
                }
            }
            _ => {}
        }
    }
}

/// The text of the `module` keyword, which the lexer reads as an identifier.
const MODULE_KW_TEXT: &str = "module";

pub(super) fn has_modifier(node: &SyntaxNode, keyword: SyntaxKind) -> bool {
    modifier_token(node, keyword).is_some()
}

pub(super) fn modifier_token(
    node: &SyntaxNode,
    keyword: SyntaxKind,
) -> Option<vlie_syntax::SyntaxToken> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)?
        .children_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| token.kind() == keyword)
}

fn has_annotation(node: &SyntaxNode, simple_name: &str) -> bool {
    vlie_ast_java::modifier_annotations(node).any(|a| {
        a.syntax()
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.kind() == SyntaxKind::IDENT)
            .last()
            .is_some_and(|t| t.text() == simple_name)
    })
}

/// The kind of the class `node` is a member of: its nearest enclosing type
/// declaration, where the body of an anonymous class or an enum constant
/// declares a class of its own (JLS 15.9.5, 8.9.1).
fn enclosing_type_kind(node: &SyntaxNode) -> Option<SyntaxKind> {
    node.ancestors().skip(1).find_map(|a| match a.kind() {
        SyntaxKind::CLASS_DECL
        | SyntaxKind::INTERFACE_DECL
        | SyntaxKind::ENUM_DECL
        | SyntaxKind::RECORD_DECL
        | SyntaxKind::ANNOTATION_DECL => Some(a.kind()),
        SyntaxKind::CLASS_BODY
            if a.parent().is_some_and(|p| {
                matches!(p.kind(), SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT)
            }) =>
        {
            Some(SyntaxKind::CLASS_DECL)
        }
        _ => None,
    })
}

/// The declaration's name, or the whole declaration where it has none.
pub(super) fn name_range(node: &SyntaxNode) -> rowan::TextRange {
    node.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map_or_else(|| node.text_range(), |n| n.text_range())
}

/// The first token of `node` with the text `text`, or the whole node.
fn keyword_range(node: &SyntaxNode, text: &str) -> rowan::TextRange {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text() == text)
        .map_or_else(|| node.text_range(), |t| t.text_range())
}

/// A switch label's `case` or `default` keyword.
fn case_label_range(node: &SyntaxNode) -> rowan::TextRange {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW))
        .map_or_else(|| node.text_range(), |t| t.text_range())
}

/// The explicit `super(...)` or `this(...)` call of the constructor `node`'s
/// body when a statement precedes it (JLS 8.8.7, JEP 513).
fn constructor_call_after_statements(node: &SyntaxNode) -> Option<rowan::TextRange> {
    let stmt = ConstructorDecl::cast(node.clone())?
        .body()?
        .explicit_constructor_invocation()?;
    stmt.syntax().prev_sibling()?;
    Some(stmt.constructor_invocation()?.syntax().text_range())
}
