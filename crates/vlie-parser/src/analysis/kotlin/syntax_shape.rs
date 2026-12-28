// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin syntactic-shape rules detected by the syntax analysis.
//!
//! K01064 — KSuperIsNotAnExpression
//! K01065 — KAssignmentInExpressionContext
//! K01066 — KWrappedLhsInAssignment
//! K01067 — KInvalidIfAsExpression
//!
//! These are grouped with the Theme 01 (Syntax) parser diagnostics: they are
//! purely structural checks over the green tree — no resolved model or types are
//! required — but they are detected during the syntax-analysis pass rather than as
//! a parser by-product.

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use super::is_value_required;
use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::ast::kotlin::KtType;
use crate::parser::{AstNode, SyntaxNode};

/// Returns true if `node` has a child token of `kind`.
fn has_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens()
        .any(|e| e.as_token().map(|t| t.kind() == kind).unwrap_or(false))
}

/// The left-hand side (first child expression) of an assignment `node`.
fn assignment_lhs(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().next()
}

/// K01064 — `super` used as a value rather than as the receiver of a member
/// access. A `super.` that names no member is such a value.
pub(super) struct SuperIsNotAnExpression;

impl SyntaxCheck for SuperIsNotAnExpression {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KSuperIsNotAnExpression]
    }

    fn name(&self) -> &'static str {
        "KSuperIsNotAnExpression"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_SUPER_EXPR {
            return;
        }
        // Allowed as the receiver (first child) of a `super.member` access, or of
        // a `super?.member` safe access — the latter is syntactically well-formed
        // but semantically rejected by the more precise
        // [`KUnexpectedSafeCall`](vlie_common::DiagnosticKind::KUnexpectedSafeCall)
        // (K12003) in the inference walk, so this parser check defers to it rather
        // than double-reporting `super` as a non-expression.
        let ok = node
            .parent()
            .filter(|p| {
                matches!(
                    p.kind(),
                    SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
                )
            })
            .is_some_and(|access| {
                let mut parts = access.children();
                parts.next().as_ref() == Some(node)
                    && parts.any(|part| part.kind() != SyntaxKind::ERROR)
            });
        if !ok {
            out.push(Diagnostic::new(
                DiagnosticKind::KSuperIsNotAnExpression,
                node.text_range(),
            ));
        }
    }
}

/// K01065 — an assignment appears in a value-required position.
pub(super) struct AssignmentInExpressionContext;

impl SyntaxCheck for AssignmentInExpressionContext {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAssignmentInExpressionContext]
    }

    fn name(&self) -> &'static str {
        "KAssignmentInExpressionContext"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_ASSIGNMENT_STMT {
            return;
        }
        let Some(parent) = node.parent() else {
            return;
        };
        if is_value_required(node, &parent) {
            out.push(Diagnostic::new(
                DiagnosticKind::KAssignmentInExpressionContext,
                node.text_range(),
            ));
        }
    }
}

/// K01066 — the left-hand side of an assignment is parenthesized.
///
/// A warning until the file enables `ForbidParenthesizedLhsInAssignments` and
/// an error once it does, as kotlinc's `WRAPPED_LHS_IN_ASSIGNMENT` is, so
/// where it is a warning configuration can turn it off and the check counts
/// its own executions (REQ-3915, REQ-3418).
pub(super) struct WrappedLhsInAssignment;

impl SyntaxCheck for WrappedLhsInAssignment {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KWrappedLhsInAssignment]
    }

    fn name(&self) -> &'static str {
        "KWrappedLhsInAssignment"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        vlie_common::counters::record_check(DiagnosticKind::KWrappedLhsInAssignment);
        if node.kind() != SyntaxKind::KT_ASSIGNMENT_STMT {
            return;
        }
        let Some(lhs) = assignment_lhs(node) else {
            return;
        };
        if lhs.kind() == SyntaxKind::KT_PAREN_EXPR {
            out.push(Diagnostic::new(
                DiagnosticKind::KWrappedLhsInAssignment,
                lhs.text_range(),
            ));
        }
    }
}

/// True if `kind` is an expression shape that can never be an assignable
/// target. This is the sound, syntax-only subset of "not a variable": literals,
/// call results, and computed expressions are non-lvalues regardless of how any
/// name in them resolves. Assignable shapes (a bare name, a `a.b` member access,
/// an `a[i]` indexed access) are deliberately excluded, as are a parenthesized
/// LHS (K01066) and a bare `super` (K01064), which have their own diagnostics.
fn is_definitely_not_lvalue(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_LITERAL_EXPR
            | SyntaxKind::KT_STRING_TEMPLATE_EXPR
            | SyntaxKind::KT_CALL_EXPR
            | SyntaxKind::KT_BINARY_EXPR
            | SyntaxKind::KT_UNARY_EXPR
            | SyntaxKind::KT_POSTFIX_EXPR
            | SyntaxKind::KT_INFIX_EXPR
            | SyntaxKind::KT_IF_EXPR
            | SyntaxKind::KT_WHEN_EXPR
            | SyntaxKind::KT_TRY_EXPR
            | SyntaxKind::KT_LAMBDA_EXPR
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_THIS_EXPR
            | SyntaxKind::KT_IS_EXPR
            | SyntaxKind::KT_AS_EXPR
            | SyntaxKind::KT_IN_EXPR
            | SyntaxKind::KT_ELVIS_EXPR
            | SyntaxKind::KT_RANGE_EXPR
            | SyntaxKind::KT_COLLECTION_LITERAL_EXPR
    )
}

/// Returns true if `node` is a simple assignment (`=`), as opposed to an
/// augmented assignment (`+=`, `-=`, `*=`, `/=`, `%=`) which in Kotlin can
/// invoke an operator function (`plusAssign`, etc.) on any receiver expression.
fn is_simple_assignment(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_ASSIGNMENT_STMT && has_token(node, SyntaxKind::EQ)
}

/// K21003 — the left-hand side of a simple assignment (`=`) is not an
/// assignable variable.
///
/// This is the syntax-only sound subset: a left-hand side of `=` whose shape
/// can never be an lvalue (a literal, a call result, an arithmetic expression,
/// …). Augmented assignments (`+=`, `-=`, `*=`, `/=`, `%=`) are excluded here
/// because they can desugar to `plusAssign`/`minusAssign`/etc. operator calls
/// on non-variable expressions (such as `this += x` or `foo() += x`). The
/// general case — an LHS that resolves to a `val` or an augmented assignment
/// without a matching `*Assign` operator — needs resolution. A parenthesized
/// LHS (K01066) and a bare `super` (K01064) are left to their own diagnostics
/// rather than double-reported.
pub(super) struct VariableExpected;

impl SyntaxCheck for VariableExpected {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KVariableExpected]
    }

    fn name(&self) -> &'static str {
        "KVariableExpected"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if !is_simple_assignment(node) {
            return;
        }
        let Some(lhs) = assignment_lhs(node) else {
            return;
        };
        if is_definitely_not_lvalue(lhs.kind()) {
            out.push(Diagnostic::new(
                DiagnosticKind::KVariableExpected,
                lhs.text_range(),
            ));
        }
    }
}

/// K01067 — an `if` used as an expression has no `else` branch.
pub(super) struct InvalidIfAsExpression;

impl SyntaxCheck for InvalidIfAsExpression {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInvalidIfAsExpression]
    }

    fn name(&self) -> &'static str {
        "KInvalidIfAsExpression"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_IF_EXPR {
            return;
        }
        if has_token(node, SyntaxKind::KT_ELSE_KW) {
            return;
        }
        let Some(parent) = node.parent() else {
            return;
        };
        if is_value_required(node, &parent) {
            out.push(Diagnostic::new(
                DiagnosticKind::KInvalidIfAsExpression,
                node.text_range(),
            ));
        }
    }
}

/// True if `kind` is a frame boundary that an unlabeled `return` cannot cross:
/// a lambda, an anonymous function, a nested function/type/object declaration,
/// a property accessor, a secondary constructor, or an `init` block.
fn is_return_frame_boundary(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_LAMBDA_EXPR
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_OBJECT_LITERAL
            | SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_INIT_BLOCK
    )
}

/// K19007 — more than one label on a single statement (`a@ b@ for (...) {}`).
///
/// Labels nest as `KT_LABELED_EXPR` around their target, so a labeled expression
/// whose target is itself a labeled expression carries two or more labels. Only
/// the outermost such node (its parent is not a labeled expression) is flagged,
/// so one diagnostic is reported per over-labeled statement.
pub(super) struct MultipleLabelsForbidden;

impl SyntaxCheck for MultipleLabelsForbidden {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KMultipleLabelsForbidden]
    }

    fn name(&self) -> &'static str {
        "KMultipleLabelsForbidden"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_LABELED_EXPR {
            return;
        }
        if node.parent().map(|p| p.kind()) == Some(SyntaxKind::KT_LABELED_EXPR) {
            return;
        }
        let Some(inner) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_LABELED_EXPR)
        else {
            return;
        };
        let range = inner
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME)
            .map(|n| n.text_range())
            .unwrap_or_else(|| inner.text_range());
        out.push(Diagnostic::new(
            DiagnosticKind::KMultipleLabelsForbidden,
            range,
        ));
    }
}

/// K20002 — an explicit `return` inside an expression-body function
/// (`fun f() = return x`).
///
/// An expression-body function permits an unlabeled `return` when it has a
/// written return type and the corresponding Kotlin language feature is enabled.
/// Returns inside a nested lambda, anonymous function, or local function target
/// that frame instead, so the descendant walk stops at those boundaries; labeled returns
/// (`return@label`) target a named frame and are not flagged here.
pub(super) struct ReturnInFunctionWithExpressionBody;

impl SyntaxCheck for ReturnInFunctionWithExpressionBody {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KReturnInFunctionWithExpressionBody]
    }

    fn name(&self) -> &'static str {
        "KReturnInFunctionWithExpressionBody"
    }

    fn languages(&self) -> &'static [Language] {
        super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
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
        if node.kind() != SyntaxKind::KT_FUN_DECL {
            return;
        }
        if context
            .target_versions()
            .kotlin_feature_enabled("AllowReturnInExpressionBodyWithExplicitType")
            && node.children().any(|child| KtType::can_cast(child.kind()))
        {
            return;
        }
        let mut saw_eq = false;
        let mut body: Option<SyntaxNode> = None;
        for element in node.children_with_tokens() {
            match element {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ => saw_eq = true,
                rowan::NodeOrToken::Node(n) if saw_eq => {
                    body = Some(n);
                    break;
                }
                _ => {}
            }
        }
        let Some(body) = body else {
            return;
        };
        // If the whole body is itself a nested frame (a lambda / anonymous
        // function), its returns target that frame, not this function.
        if is_return_frame_boundary(body.kind()) {
            return;
        }
        collect_returns(&body, out);
    }
}

/// Returns true if `node` is an unlabeled `return` jump.
fn is_unlabeled_return(node: &SyntaxNode) -> bool {
    node.kind() == SyntaxKind::KT_JUMP_EXPR
        && node.children_with_tokens().any(|e| {
            e.as_token()
                .map(|t| t.kind() == SyntaxKind::KT_RETURN_KW)
                .unwrap_or(false)
        })
        && !node.children().any(|c| c.kind() == SyntaxKind::KT_LABEL)
}

/// Flag every unlabeled `return` in `node` and its descendants, stopping the
/// descent at nested return frames (lambdas / anonymous functions).
fn collect_returns(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if is_unlabeled_return(node) {
        out.push(Diagnostic::new(
            DiagnosticKind::KReturnInFunctionWithExpressionBody,
            node.text_range(),
        ));
    }
    for child in node.children() {
        if is_return_frame_boundary(child.kind()) {
            continue;
        }
        collect_returns(&child, out);
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use crate::parser::AstNode;
        let parse = crate::parser::parse_kotlin(source, crate::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = crate::analysis::ParentMap::build(&root);
        crate::analysis::run_checks(
            &root,
            &parent_map,
            vlie_common::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_common::TargetVersions::default(),
        )
    }

    #[test]
    fn super_as_value_detected() {
        let diags = check_kotlin("val s = super", SuperIsNotAnExpression);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KSuperIsNotAnExpression);
    }

    #[test]
    fn super_member_access_ok() {
        let diags = check_kotlin(
            "class C : B() { fun f() { super.g() } }",
            SuperIsNotAnExpression,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn super_safe_access_defers_to_unexpected_safe_call() {
        // `super?.x` is well-formed syntax; the semantic error is the more precise
        // K12003 UnexpectedSafeCall, so this parser check must not also fire.
        let diags = check_kotlin(
            "class C : B() { fun f() { super?.x } }",
            SuperIsNotAnExpression,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn assignment_in_condition_detected() {
        let diags = check_kotlin(
            "fun f(x: Int) { if (x = 1) {} }",
            AssignmentInExpressionContext,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(
            diags[0].kind,
            DiagnosticKind::KAssignmentInExpressionContext
        );
    }

    #[test]
    fn plain_assignment_statement_ok() {
        let diags = check_kotlin(
            "fun f(x: Int) { var y = 0; y = x }",
            AssignmentInExpressionContext,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn annotated_assignment_in_a_block_is_a_statement() {
        let diags = check_kotlin(
            "fun f() { var x = 0; @Suppress(\"UNUSED_VALUE\")\n x = 1 }",
            AssignmentInExpressionContext,
        );
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn wrapped_lhs_detected() {
        let diags = check_kotlin(
            "fun f(x: Int) { var y = 0; (y) = x }",
            WrappedLhsInAssignment,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KWrappedLhsInAssignment);
    }

    #[test]
    fn unwrapped_lhs_ok() {
        let diags = check_kotlin("fun f(x: Int) { var y = 0; y = x }", WrappedLhsInAssignment);
        assert!(diags.is_empty());
    }

    #[test]
    fn literal_lhs_detected() {
        let diags = check_kotlin("fun f() { 1 = 2 }", VariableExpected);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KVariableExpected);
    }

    #[test]
    fn call_lhs_detected() {
        let diags = check_kotlin("fun f() { g() = 2 }", VariableExpected);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KVariableExpected);
    }

    #[test]
    fn compound_assign_to_call_or_this_allowed_for_operator_overload() {
        assert!(check_kotlin("fun f() { g() += 2 }", VariableExpected).is_empty());
        assert!(
            check_kotlin("fun MutableList<Int>.f() { this += 1 }", VariableExpected).is_empty()
        );
    }

    #[test]
    fn name_lhs_ok() {
        let diags = check_kotlin("fun f() { var y = 0; y = 1 }", VariableExpected);
        assert!(diags.is_empty());
    }

    #[test]
    fn member_access_lhs_ok() {
        let diags = check_kotlin("fun f(a: A) { a.b = 1 }", VariableExpected);
        assert!(diags.is_empty());
    }

    #[test]
    fn indexed_lhs_ok() {
        let diags = check_kotlin("fun f(a: A) { a[0] = 1 }", VariableExpected);
        assert!(diags.is_empty());
    }

    #[test]
    fn named_argument_not_flagged() {
        // `x = 1` as a named call argument must not be read as an assignment LHS.
        let diags = check_kotlin("fun f() { g(x = 1) }", VariableExpected);
        assert!(diags.is_empty());
    }

    #[test]
    fn if_without_else_as_value_detected() {
        let diags = check_kotlin(
            "fun f(cond: Boolean) { val x = if (cond) 1 }",
            InvalidIfAsExpression,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::KInvalidIfAsExpression);
    }

    #[test]
    fn if_with_else_as_value_ok() {
        let diags = check_kotlin(
            "fun f(cond: Boolean) { val x = if (cond) 1 else 2 }",
            InvalidIfAsExpression,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn if_statement_without_else_ok() {
        let diags = check_kotlin(
            "fun f(cond: Boolean) { if (cond) doSomething() }",
            InvalidIfAsExpression,
        );
        assert!(diags.is_empty());
    }
}

#[cfg(test)]
mod cf_tests {
    use vlie_common::DiagnosticKind;

    use super::*;

    fn check(source: &str, c: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use crate::parser::AstNode;
        let parse = crate::parser::parse_kotlin(source, crate::parser::ParseMode::Full);
        let root = parse.tree().syntax().clone();
        let pm = crate::analysis::ParentMap::build(&root);
        crate::analysis::run_checks(
            &root,
            &pm,
            vlie_common::FileId::new(0),
            Language::Kotlin,
            &[Box::new(c)],
            vlie_common::TargetVersions::default(),
        )
    }

    #[test]
    fn multiple_labels_detected() {
        let d = check(
            "fun f() { a@ b@ for (i in xs) {} }",
            MultipleLabelsForbidden,
        );
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].kind, DiagnosticKind::KMultipleLabelsForbidden);
    }

    #[test]
    fn single_label_ok() {
        assert!(check("fun f() { a@ for (i in xs) {} }", MultipleLabelsForbidden).is_empty());
    }

    #[test]
    fn return_in_expression_body_detected() {
        let d = crate::analysis::test_support::check_kotlin_with_version(
            "fun f(): Int = return 5",
            ReturnInFunctionWithExpressionBody,
            vlie_common::TargetVersions {
                kotlin: vlie_common::KotlinVersion::V2_2,
                ..Default::default()
            },
        );
        assert_eq!(d.len(), 1);
        assert_eq!(
            d[0].kind,
            DiagnosticKind::KReturnInFunctionWithExpressionBody
        );
    }

    #[test]
    fn expression_body_returns_follow_explicit_type_feature() {
        use crate::analysis::test_support::check_kotlin_with_version;
        use vlie_common::{KotlinFeatures, KotlinVersion, TargetVersions};

        let source = r#"
fun testExprBodyReturn(x: Any): Boolean =
    when (x) {
        is String -> {
            val y: String = x.takeIf { it.isNotEmpty() } ?: return false
            y.isNotEmpty()
        }
        else -> true
    }

fun directBranch(flag: Boolean): Int = if (flag) return 5 else 0
fun implicitType(flag: Boolean) = if (flag) return 10 else 0
"#;
        let versions = TargetVersions {
            kotlin: KotlinVersion::V2_4,
            kotlin_features: KotlinFeatures::from_compiler_args(&[
                "-XXLanguage:+AllowReturnInExpressionBodyWithExplicitType",
            ]),
            ..TargetVersions::default()
        };
        let diagnostics = check_kotlin_with_version(
            source,
            ReturnInFunctionWithExpressionBody,
            versions,
        );
        let reported: Vec<_> = diagnostics
            .iter()
            .map(|d| (d.kind, source[d.range].trim()))
            .collect();
        assert_eq!(
            reported,
            [(DiagnosticKind::KReturnInFunctionWithExpressionBody, "return 10")]
        );
    }

    #[test]
    fn expression_body_return_feature_default_and_opt_in() {
        use crate::analysis::test_support::check_kotlin_with_version;
        use vlie_common::{KotlinFeatures, KotlinVersion, TargetVersions};

        let source = "fun f(): Int = return 42\nfun String.g(flag: Boolean) = if (flag) return 1 else 2";
        for versions in [
            TargetVersions {
                kotlin: KotlinVersion::V2_3,
                ..Default::default()
            },
            TargetVersions {
                kotlin: KotlinVersion::V2_2,
                kotlin_features: KotlinFeatures::from_compiler_args(&[
                    "-XXLanguage:+AllowReturnInExpressionBodyWithExplicitType",
                ]),
                ..Default::default()
            },
        ] {
            let diagnostics = check_kotlin_with_version(
                source,
                ReturnInFunctionWithExpressionBody,
                versions,
            );
            let reported: Vec<_> = diagnostics
                .iter()
                .map(|d| (d.kind, source[d.range].trim()))
                .collect();
            assert_eq!(
                reported,
                [(DiagnosticKind::KReturnInFunctionWithExpressionBody, "return 1")]
            );
        }
    }

    #[test]
    fn block_body_return_ok() {
        assert!(
            check(
                "fun f(): Int { return 5 }",
                ReturnInFunctionWithExpressionBody
            )
            .is_empty()
        );
    }

    #[test]
    fn return_inside_lambda_in_expression_body_ok() {
        // The return targets the lambda frame, not the expression-body function.
        assert!(
            check(
                "fun f() = listOf(1).map { return@map it }",
                ReturnInFunctionWithExpressionBody
            )
            .is_empty()
        );
    }

    #[test]
    fn return_inside_object_literal_property_getter_ok() {
        assert!(
            check(
                "fun f() = object { val x: Int get() { return 5 } }",
                ReturnInFunctionWithExpressionBody
            )
            .is_empty()
        );
    }

    #[test]
    fn nested_return_in_expression_body_detected() {
        let d = crate::analysis::test_support::check_kotlin_with_version(
            "fun f(c: Boolean): Int = if (c) return 1 else 2",
            ReturnInFunctionWithExpressionBody,
            vlie_common::TargetVersions {
                kotlin: vlie_common::KotlinVersion::V2_3,
                kotlin_features: vlie_common::KotlinFeatures::from_compiler_args(&[
                    "-XXLanguage:-AllowReturnInExpressionBodyWithExplicitType",
                ]),
                ..Default::default()
            },
        );
        assert_eq!(d.len(), 1);
    }
}
