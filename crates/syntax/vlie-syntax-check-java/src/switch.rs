// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J01065 — MixedSwitchStyles
//! J22005, J22009, J22010, J22011, J22016 — SwitchLabelStructure

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::{SyntaxNode, SyntaxToken};

type SyntaxElement = rowan::NodeOrToken<SyntaxNode, SyntaxToken>;

pub(super) struct MixedSwitchStyles;

impl SyntaxCheck for MixedSwitchStyles {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JMixedSwitchStyles]
    }

    fn name(&self) -> &'static str {
        "MixedSwitchStyles"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::SWITCH_BODY {
            return;
        }
        // javac reports at the first case written in the other style than
        // the switch's first case.
        let mut cases = node
            .children()
            .filter(|c| matches!(c.kind(), SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE));
        let Some(first) = cases.next() else {
            return;
        };
        if let Some(other) = cases.find(|c| c.kind() != first.kind()) {
            out.push(Diagnostic::new(
                DiagnosticKind::JMixedSwitchStyles,
                other.text_range(),
            ));
        }
    }
}

/// The rules on how a switch's labels sit together that javac checks once it
/// has attributed the switch, none of which needs a type (JLS 14.11.1,
/// 15.28.1):
///
/// - J22005 DuplicateDefaultLabel: a second `default`, alone or in
///   `case null, default`.
/// - J22011 InvalidCaseLabelCombination: a case that mixes `null`, constants
///   and patterns.
/// - J22010 FallthroughFromPattern: control that leaves a pattern declaring
///   variables by falling between labels.
/// - J22016 EmptySwitchExpression: a switch expression with no case.
pub(super) struct SwitchLabelStructure;

/// One label of a case, in source order.
enum Label {
    Default(SyntaxElement),
    Null(SyntaxElement),
    Constant(SyntaxElement),
    /// A pattern, and whether it declares a variable.
    Pattern(SyntaxElement, bool),
}

impl Label {
    fn element(&self) -> &SyntaxElement {
        match self {
            Label::Default(e) | Label::Null(e) | Label::Constant(e) | Label::Pattern(e, _) => e,
        }
    }

    fn binds(&self) -> bool {
        matches!(self, Label::Pattern(_, true))
    }
}

/// The labels of a `SWITCH_CASE` or `SWITCH_RULE`, before its guard, `:` or
/// `->`.
fn labels(case: &SyntaxNode) -> Vec<Label> {
    use SyntaxKind::*;
    let mut out = Vec::new();
    for e in case.children_with_tokens() {
        match e.kind() {
            ARROW | COLON => break,
            IDENT if e.as_token().is_some_and(|t| t.text() == "when") => break,
            DEFAULT_KW => out.push(Label::Default(e)),
            TYPE_PATTERN | RECORD_PATTERN | UNNAMED_PATTERN => {
                let binds = e.as_node().is_some_and(|n| {
                    n.descendants().filter(|d| d.kind() == NAME).any(|name| {
                        name.descendants_with_tokens()
                            .filter_map(|t| t.into_token())
                            .any(|t| t.kind() == IDENT && t.text() != "_")
                    })
                });
                out.push(Label::Pattern(e, binds));
            }
            LITERAL_EXPR
                if e.as_node().is_some_and(|n| {
                    n.children_with_tokens().any(|t| t.kind() == NULL_LITERAL)
                }) =>
            {
                out.push(Label::Null(e));
            }
            ERROR => {}
            _ if e.as_node().is_some() => out.push(Label::Constant(e)),
            _ => {}
        }
    }
    out
}

/// The label of `labels` a case's label list breaks the combination rules
/// at, if any: after `null` only `default` may follow, after a constant only
/// constants, and after a pattern no constant.
fn invalid_combination(labels: &[Label]) -> Option<&Label> {
    match labels {
        [Label::Null(_), Label::Default(_), third, ..] => Some(third),
        [Label::Null(_), Label::Default(_)] => None,
        [Label::Null(_), second, ..] => Some(second),
        [Label::Default(_), rest @ ..] => rest.iter().find(|l| matches!(l, Label::Null(_))),
        [Label::Constant(_), rest @ ..] => rest.iter().find(|l| !matches!(l, Label::Constant(_))),
        [Label::Pattern(..), rest @ ..] => rest
            .iter()
            .find(|l| matches!(l, Label::Constant(_) | Label::Null(_))),
        _ => None,
    }
}

impl SyntaxCheck for SwitchLabelStructure {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::DuplicateDefaultLabel,
            DiagnosticKind::InvalidCaseLabelCombination,
            DiagnosticKind::FallthroughFromPattern,
            DiagnosticKind::EmptySwitchExpression,
        ]
    }

    fn name(&self) -> &'static str {
        "SwitchLabelStructure"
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
        if node.kind() != SyntaxKind::SWITCH_BODY {
            return;
        }
        let cases: Vec<SyntaxNode> = node
            .children()
            .filter(|c| matches!(c.kind(), SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE))
            .collect();
        if cases.is_empty() {
            if let Some(switch) = node
                .parent()
                .filter(|p| p.kind() == SyntaxKind::SWITCH_EXPR)
                && let Some(keyword) = switch
                    .children_with_tokens()
                    .find(|e| e.kind() == SyntaxKind::SWITCH_KW)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::EmptySwitchExpression,
                    keyword.text_range(),
                ));
            }
            return;
        }
        let case_labels: Vec<Vec<Label>> = cases
            .iter()
            .map(|case| {
                let parsed = labels(case);
                // A default inside a case label list requires pattern switch.
                // The parser's feature error precedes attribution of that
                // label list, so it contributes no labels to these checks.
                let case_default = case
                    .children_with_tokens()
                    .find(|e| !e.kind().is_trivia())
                    .is_some_and(|e| e.kind() == SyntaxKind::CASE_KW)
                    && parsed
                        .iter()
                        .any(|label| matches!(label, Label::Default(_)));
                if case_default
                    && !super::version_gates::feature_available(
                        vlie_core::JavaFeature::PatternMatchingSwitch,
                        context,
                    )
                {
                    Vec::new()
                } else {
                    parsed
                }
            })
            .collect();
        let mut seen_default = false;
        for labels in &case_labels {
            for label in labels {
                if let Label::Default(e) = label {
                    if seen_default {
                        out.push(Diagnostic::new(
                            DiagnosticKind::DuplicateDefaultLabel,
                            e.text_range(),
                        ));
                    }
                    seen_default = true;
                }
            }
        }
        for labels in &case_labels {
            // A pattern that declares a variable shares its case with no
            // other label, because the others would leave the variable
            // without a value; that is reported in place of a combination.
            let from_pattern = matches!(labels.first(), Some(Label::Pattern(..)))
                && labels.len() > 1
                && labels.iter().any(Label::binds);
            if from_pattern {
                out.push(Diagnostic::new(
                    DiagnosticKind::FallthroughFromPattern,
                    labels[1].element().text_range(),
                ));
            }
            if let Some(label) = invalid_combination(labels)
                && !(from_pattern && std::ptr::eq(label, &labels[1]))
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::InvalidCaseLabelCombination,
                    label.element().text_range(),
                ));
            }
        }
        if cases[0].kind() != SyntaxKind::SWITCH_CASE {
            return;
        }
        // Colon-form groups: a pattern's variables have no value in a later
        // group its own empty case falls into. Control falling into a
        // pattern, J22009, reads whether the group before completes
        // normally, which flow analysis judges.
        let has_statements: Vec<bool> = cases.iter().map(has_group_statements).collect();
        let Some(last_nonempty) = has_statements.iter().rposition(|has| *has) else {
            return;
        };
        for (i, labels) in case_labels.iter().enumerate().take(last_nonempty) {
            let head_binds = matches!(labels.first(), Some(Label::Pattern(..)))
                && (labels[0].binds() || guard_binds(&cases[i]));
            if head_binds && !has_statements[i] {
                out.push(Diagnostic::new(
                    DiagnosticKind::FallthroughFromPattern,
                    labels[0].element().text_range(),
                ));
            }
        }
    }
}

/// Whether a colon-form case has statements after its labels' colon.
fn has_group_statements(case: &SyntaxNode) -> bool {
    let mut after_colon = false;
    for e in case.children_with_tokens() {
        match e {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => after_colon = true,
            rowan::NodeOrToken::Node(_) if after_colon => return true,
            _ => {}
        }
    }
    false
}

/// Whether the `when` guard of `case` declares a pattern variable, which
/// javac's `hasBindings` counts as the case's own.
fn guard_binds(case: &SyntaxNode) -> bool {
    let mut in_guard = false;
    for e in case.children_with_tokens() {
        match e {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COLON => return false,
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "when" => {
                in_guard = true;
            }
            rowan::NodeOrToken::Node(n) if in_guard => {
                let mut stack = vec![n];
                while let Some(cur) = stack.pop() {
                    if matches!(
                        cur.kind(),
                        SyntaxKind::LAMBDA_EXPR
                            | SyntaxKind::CLASS_BODY
                            | SyntaxKind::SWITCH_EXPR
                            | SyntaxKind::SWITCH_STMT
                    ) {
                        continue;
                    }
                    if matches!(
                        cur.kind(),
                        SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN
                    ) {
                        let binds = cur
                            .descendants()
                            .filter(|d| d.kind() == SyntaxKind::NAME)
                            .any(|name| {
                                name.descendants_with_tokens()
                                    .filter_map(|t| t.into_token())
                                    .any(|t| t.kind() == SyntaxKind::IDENT && t.text() != "_")
                            });
                        if binds {
                            return true;
                        }
                    }
                    stack.extend(cur.children());
                }
            }
            _ => {}
        }
    }
    false
}
