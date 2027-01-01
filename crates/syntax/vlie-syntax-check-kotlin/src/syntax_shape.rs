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

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use super::{is_used_as_expression, is_value_required};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_ast_kotlin::KtType;
use vlie_syntax::parser::{AstNode, SyntaxNode};

/// Returns true if `node` has a child token of `kind`.
fn has_token(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children_with_tokens()
        .any(|e| e.as_token().map(|t| t.kind() == kind).unwrap_or(false))
}

/// The left-hand side (first child expression) of an assignment `node`.
fn assignment_lhs(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().next()
}

/// Whether `parent` calls a member on its child `operand`: a member access,
/// or an operator that stands for a call on this side.
fn is_member_receiver(parent: &SyntaxNode, operand: &SyntaxNode) -> bool {
    let mut parts = parent.children();
    let first = parts.next().as_ref() == Some(operand);
    let has_second = parts.any(|part| part.kind() != SyntaxKind::ERROR);
    match parent.kind() {
        SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR => first && has_second,
        SyntaxKind::KT_INDEX_EXPR | SyntaxKind::KT_RANGE_EXPR => first,
        SyntaxKind::KT_UNARY_EXPR => true,
        // `a in b` calls `b.contains(a)`.
        SyntaxKind::KT_IN_EXPR => !first,
        SyntaxKind::KT_BINARY_EXPR => {
            first
                && [
                    SyntaxKind::PLUS,
                    SyntaxKind::MINUS,
                    SyntaxKind::STAR,
                    SyntaxKind::SLASH,
                    SyntaxKind::PERCENT,
                    SyntaxKind::LT,
                    SyntaxKind::GT,
                    SyntaxKind::LT_EQ,
                    SyntaxKind::GT_EQ,
                ]
                .into_iter()
                .any(|operator| has_token(parent, operator))
        }
        _ => false,
    }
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
        // Allowed as the receiver of a `super.member` access, of an operator
        // that calls a member, or of a `super?.member` safe access. The last
        // is well-formed but rejected by the more precise
        // [`KUnexpectedSafeCall`](vlie_diagnostics::DiagnosticKind::KUnexpectedSafeCall)
        // (K12003) in the inference walk, so this check defers to it.
        let mut operand = node.clone();
        while let Some(paren) = operand
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_PAREN_EXPR)
        {
            operand = paren;
        }
        let ok = operand
            .parent()
            .is_some_and(|parent| is_member_receiver(&parent, &operand));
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
        vlie_runtime::counters::record_check(DiagnosticKind::KWrappedLhsInAssignment);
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

/// The operand of a `++` or `--` whose shape can never be a variable. A
/// `!!` or another unary operator around a variable is left alone.
fn incremented_value(node: &SyntaxNode) -> Option<SyntaxNode> {
    if !matches!(
        node.kind(),
        SyntaxKind::KT_UNARY_EXPR | SyntaxKind::KT_POSTFIX_EXPR
    ) || !(has_token(node, SyntaxKind::PLUS_PLUS) || has_token(node, SyntaxKind::MINUS_MINUS))
    {
        return None;
    }
    node.children().next().filter(|operand| {
        !matches!(
            operand.kind(),
            SyntaxKind::KT_UNARY_EXPR | SyntaxKind::KT_POSTFIX_EXPR
        ) && is_definitely_not_lvalue(operand.kind())
    })
}

/// K21003 — the left-hand side of a simple assignment (`=`), or the operand
/// of an increment or decrement, is not an assignable variable.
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
        if let Some(operand) = incremented_value(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KVariableExpected,
                operand.text_range(),
            ));
        }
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
        if is_used_as_expression(node) {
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
/// Labels nest as `KT_LABELED_EXPR` around their target. kotlinc reports each
/// label that another label follows, at that label, so `a@ b@ c@` gives two.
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
        if node.kind() != SyntaxKind::KT_LABELED_EXPR
            || !node
                .children()
                .any(|c| c.kind() == SyntaxKind::KT_LABELED_EXPR)
        {
            return;
        }
        let range = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME)
            .map_or_else(|| node.text_range(), |n| n.text_range());
        out.push(Diagnostic::new(
            DiagnosticKind::KMultipleLabelsForbidden,
            range,
        ));
    }
}

/// K20002 — an explicit `return` inside an expression-body function
/// (`fun f() = return x`).
///
/// Named and anonymous functions, getters and setters are checked. One with a
/// written return type, a setter included, permits a return
/// when the feature allowing it is enabled or the return is in a local property.
/// With an implicit return type, local-property returns become errors only when
/// both return-in-expression-body features are enabled. The walk stops at nested
/// return frames and ignores returns to another label. Returns that leave
/// through a lambda need to know whether it is inline, and are flow analysis's.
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
        if !matches!(
            node.kind(),
            SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
                | SyntaxKind::KT_GETTER
                | SyntaxKind::KT_SETTER
        ) {
            return;
        }
        let versions = context.target_versions();
        let allow_explicit_type =
            versions.kotlin_feature_enabled("AllowReturnInExpressionBodyWithExplicitType");
        // A getter takes the type its property writes, and a setter's return
        // type is always known.
        let has_explicit_type = node.kind() == SyntaxKind::KT_SETTER
            || writes_type(node)
            || (node.kind() == SyntaxKind::KT_GETTER
                && node.parent().is_some_and(|property| writes_type(&property)));
        if allow_explicit_type && has_explicit_type {
            return;
        }
        let forbid_edge_cases = allow_explicit_type
            && versions
                .kotlin_feature_enabled("ForbidReturnInExpressionBodyWithoutExplicitTypeEdgeCases");
        let allow_local_property_returns = has_explicit_type || !forbid_edge_cases;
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
        collect_returns(
            &body,
            function_label(node).as_deref(),
            allow_local_property_returns,
            out,
        );
    }
}

/// Whether `node` writes a type of its own, as a return or property type.
fn writes_type(node: &SyntaxNode) -> bool {
    node.children().any(|child| KtType::can_cast(child.kind()))
}

/// The label a `return` names the function `node` by: a named function's
/// name, or the label written on an anonymous function.
fn function_label(node: &SyntaxNode) -> Option<String> {
    let labeled = match node.kind() {
        SyntaxKind::KT_FUN_DECL => node.clone(),
        SyntaxKind::KT_ANONYMOUS_FUN_EXPR => node
            .parent()
            .filter(|parent| parent.kind() == SyntaxKind::KT_LABELED_EXPR)?,
        _ => return None,
    };
    labeled
        .children()
        .find(|child| matches!(child.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_LABEL))
        .map(|name| label_name(&name))
}

/// The name a `KT_NAME` or `KT_LABEL` node writes, without `@` or backticks.
fn label_name(node: &SyntaxNode) -> String {
    node.text()
        .to_string()
        .trim_matches(|c: char| c == '@' || c == '`' || c.is_whitespace())
        .to_owned()
}

/// Whether `node` is a `return` from the function labeled `function`: an
/// unlabeled one, or one that names the label.
fn is_return_to(node: &SyntaxNode, function: Option<&str>) -> bool {
    node.kind() == SyntaxKind::KT_JUMP_EXPR
        && node.children_with_tokens().any(|e| {
            e.as_token()
                .map(|t| t.kind() == SyntaxKind::KT_RETURN_KW)
                .unwrap_or(false)
        })
        && node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_LABEL)
            .is_none_or(|label| function == Some(label_name(&label).as_str()))
}

/// Visit returns in the current function frame. A local property (including a
/// when-subject variable) admits the compatibility exception for its initializer.
fn collect_returns(
    node: &SyntaxNode,
    function: Option<&str>,
    allow_local_property_returns: bool,
    out: &mut Vec<Diagnostic>,
) {
    let mut walk = node.preorder();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(node) = event else {
            continue;
        };
        if is_return_frame_boundary(node.kind())
            || (allow_local_property_returns && node.kind() == SyntaxKind::KT_PROPERTY_DECL)
        {
            walk.skip_subtree();
            continue;
        }
        if is_return_to(&node, function) {
            out.push(Diagnostic::new(
                DiagnosticKind::KReturnInFunctionWithExpressionBody,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_diagnostics::DiagnosticKind;

    use super::*;

    fn check_kotlin(source: &str, check: impl SyntaxCheck + 'static) -> Vec<Diagnostic> {
        use vlie_syntax::parser::AstNode;
        let parse = vlie_ast_kotlin::parse_kotlin(source, vlie_syntax::parser::ParseMode::Full);
        let file = parse.tree();
        let root = file.syntax().clone();
        let parent_map = vlie_syntax::analysis::ParentMap::build(&root);
        vlie_syntax::analysis::run_checks(
            &root,
            &parent_map,
            vlie_core::FileId::new(0),
            Language::Kotlin,
            &[Box::new(check)],
            vlie_core::TargetVersions::default(),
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
mod cf_tests;
