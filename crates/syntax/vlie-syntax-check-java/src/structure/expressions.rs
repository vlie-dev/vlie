// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Expression-level structural checks owned by `StructureCheck`: instance and
//! array creations, class literals, primitive constructor references, bare
//! type names in expression position, annotation elements, and calls.

use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_java::CallExpr;
use vlie_syntax::analysis::{checked_after_construct, reported_after_construct};
use vlie_syntax::parser::{AstNode, SyntaxNode, SyntaxToken};

/// `new T` needs `(...)`; anonymous classes (`new T() {}`) also require `(...)`
/// before `{}`.
pub(super) fn new_expr(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let has_args = node.children().any(|c| c.kind() == ARG_LIST);
    if !has_args {
        let body = node.children().find(|c| c.kind() == CLASS_BODY);
        let range = node.text_range();
        let reported = body
            .and_then(|b| b.children_with_tokens().find(|e| !e.kind().is_trivia()))
            .map_or(range.end(), |e| e.text_range().start());
        out.push(
            Diagnostic::new(DiagnosticKind::JCreationArgumentsExpected, range)
                .with_reported_at(reported),
        );
    }
}

/// An annotated class literal, reported once javac reads `.class`.
pub(super) fn class_literal(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if let Some(annotation) = node
        .descendants()
        .find(|d| d.kind() == SyntaxKind::ANNOTATION)
    {
        out.push(reported_after_construct(
            Diagnostic::new(
                DiagnosticKind::JAnnotationOnClassLiteral,
                annotation.text_range(),
            ),
            &node.clone().into(),
        ));
    }
}

/// A constructor reference on a primitive type (`int::new`).
pub(super) fn method_ref_constructor(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    if let Some(operand) = node
        .children()
        .next()
        .filter(|n| n.kind() == PRIMITIVE_TYPE)
        && let Some(primitive) = primitive_keyword_token(&operand)
        && node.children_with_tokens().any(|e| e.kind() == NEW_KW)
    {
        out.push(
            Diagnostic::with_args(
                DiagnosticKind::ReferenceTypeRequired,
                primitive.text_range(),
                [smol_str::SmolStr::new(primitive.text())],
            )
            .with_javac_stage(JavacStage::Attribution),
        );
    }
}

/// A primitive or reference array type standing where an expression is
/// required, without `.class`.
pub(super) fn type_name_expr(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let not_class_or_mref = node
        .parent()
        .is_some_and(|p| !matches!(p.kind(), CLASS_LITERAL_EXPR | METHOD_REF_EXPR));
    if !not_class_or_mref {
        return;
    }
    if let Some(primitive) = primitive_keyword_token(node) {
        let significant = |t: &SyntaxToken| {
            std::iter::successors(t.next_token(), |n| n.next_token())
                .find(|n| !n.kind().is_trivia())
        };
        let mut last = primitive.clone();
        let mut written = String::from(primitive.text());
        while let Some(open) = significant(&last).filter(|t| t.kind() == L_BRACKET)
            && let Some(close) = significant(&open).filter(|t| t.kind() == R_BRACKET)
        {
            last = close;
            written.push_str("[]");
        }
        let range = rowan::TextRange::new(primitive.text_range().start(), last.text_range().end());
        let type_at = significant(&primitive)
            .filter(|t| t.kind() == L_BRACKET)
            .unwrap_or_else(|| primitive.clone());
        out.push(reported_after_construct(
            Diagnostic::new(DiagnosticKind::JDotClassExpected, range),
            &last.into(),
        ));
        out.push(
            Diagnostic::with_args(
                DiagnosticKind::UnexpectedType,
                range,
                [smol_str::SmolStr::new(written)],
            )
            .with_reported_at(type_at.text_range().start())
            .with_javac_stage(JavacStage::Attribution),
        );
    }
    if let Some(array) = node.children().next().filter(|c| c.kind() == ARRAY_TYPE) {
        let range = array.text_range();
        let written = vlie_syntax::positioning::type_text(&array);
        out.push(reported_after_construct(
            Diagnostic::new(DiagnosticKind::JDotClassExpected, range),
            &array.clone().into(),
        ));
        out.push(
            Diagnostic::with_args(
                DiagnosticKind::UnexpectedType,
                range,
                [smol_str::SmolStr::new(written)],
            )
            .with_reported_at(vlie_syntax::positioning::javac_expression_position(&array))
            .with_javac_stage(JavacStage::Attribution),
        );
    }
}

/// Unqualified `yield(...)` calls from Java 14 on, and explicit type arguments
/// on an unqualified call that is neither `this(...)` nor `super(...)`.
pub(super) fn call_expr(
    node: &SyntaxNode,
    release: vlie_core::JavaVersion,
    out: &mut Vec<Diagnostic>,
) {
    use SyntaxKind::*;
    if release >= vlie_core::JavaVersion(14)
        && let Some(callee) = unqualified_yield_callee(node)
    {
        out.push(Diagnostic::new(DiagnosticKind::JInvalidYield, callee));
    }
    if node
        .children_with_tokens()
        .find(|e| !e.kind().is_trivia())
        .is_some_and(|e| e.kind() == TYPE_ARG_LIST)
        && CallExpr::cast(node.clone())
            .and_then(|call| call.constructor_invocation_keyword())
            .is_none()
        && let Some(args) = node.children().find(|c| c.kind() == TYPE_ARG_LIST)
    {
        out.push(reported_after_construct(
            Diagnostic::new(
                DiagnosticKind::JTypeArgumentsWithoutQualifier,
                args.text_range(),
            ),
            &args.into(),
        ));
    }
}

/// The `yield` of a call `yield(...)` with no qualifier, which from Java 14
/// on reads as no method call: a method named `yield` is called qualified,
/// as `this.yield(...)` (JLS 3.9).
pub(crate) fn unqualified_yield_callee(call: &SyntaxNode) -> Option<rowan::TextRange> {
    let callee = call.children().next()?;
    if callee.kind() != SyntaxKind::NAME_EXPR {
        return None;
    }
    let mut tokens = callee
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let name = tokens.next()?;
    (name.text() == "yield" && tokens.next().is_none()).then(|| name.text_range())
}

/// JLS 9.7.1: in an annotation with more than one element, each is a
/// `name = value` pair. javac checks it while it attributes the annotation,
/// and reports each element that isn't one.
pub(super) fn annotation_elements(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let elements: Vec<SyntaxNode> = node
        .children()
        .filter(|c| c.kind() == ANNOTATION_ELEM)
        .collect();
    let after_a_comma = node
        .children_with_tokens()
        .any(|child| child.kind() == COMMA);
    if elements.len() < 2 && !after_a_comma {
        return;
    }
    for element in &elements {
        if !element.text_range().is_empty() && !element.children().any(|c| c.kind() == NAME_REF) {
            let diagnostic = Diagnostic::new(
                DiagnosticKind::JAnnotationValueMustBeNameValue,
                element.text_range(),
            );
            out.push(match element.children().next() {
                Some(value) => diagnostic
                    .with_reported_at(vlie_syntax::positioning::javac_expression_position(&value)),
                None => diagnostic,
            });
        }
    }
}

/// `new T[...]...{...}`: each bracket pair either holds a dimension or is
/// empty, and empty ones come last (JLS 15.10.1).
pub(super) fn array_creation(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let mut dimensions: Vec<Option<rowan::TextRange>> = Vec::new();
    let mut in_bracket = false;
    let mut expr = None;
    for element in node.children_with_tokens() {
        match element.kind() {
            L_BRACKET => {
                in_bracket = true;
                expr = None;
            }
            R_BRACKET if in_bracket => {
                dimensions.push(expr);
                in_bracket = false;
            }
            k if in_bracket && !k.is_trivia() => {
                expr.get_or_insert(element.text_range());
            }
            _ => {}
        }
    }
    if !node.children_with_tokens().any(|e| e.kind() == L_BRACKET) {
        let range = node.text_range();
        out.push(
            Diagnostic::new(DiagnosticKind::JCreationArgumentsExpected, range)
                .with_reported_at(range.end()),
        );
        return;
    }
    let initializer = node.children().find(|c| c.kind() == ARRAY_INIT_EXPR);
    let any_dimension = dimensions.iter().any(Option::is_some);
    if any_dimension && let Some(init) = &initializer {
        out.push(checked_after_construct(
            Diagnostic::new(
                DiagnosticKind::JArrayCreationDimensionAndInitializer,
                init.text_range(),
            ),
            &node.clone().into(),
        ));
    } else if !any_dimension && initializer.is_none() && !dimensions.is_empty() {
        out.push(reported_after_construct(
            Diagnostic::new(DiagnosticKind::JArrayDimensionMissing, node.text_range()),
            &node.clone().into(),
        ));
    }
    if let Some(first_empty) = dimensions.iter().position(Option::is_none)
        && let Some(size) = dimensions[first_empty..].iter().find_map(|d| *d)
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JDimensionAfterEmptyBrackets,
            size,
        ));
    }
    diamond_in_array_type(node, out);
}

/// A diamond on the element type of an array creation, `new List<>[3]` or
/// `new Outer<String>.Inner<>[3]`.
fn diamond_in_array_type(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let diamond = node
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        .and_then(|t| {
            t.children().find(|c| {
                c.kind() == SyntaxKind::TYPE_ARG_LIST
                    && !c.children().any(|a| a.kind() == SyntaxKind::TYPE_ARG)
            })
        });
    if let Some(diamond) = diamond {
        out.push(checked_after_construct(
            Diagnostic::new(
                DiagnosticKind::JArrayCreationWithDiamond,
                diamond.text_range(),
            ),
            &node.clone().into(),
        ));
    }
}

fn is_primitive_keyword(kind: SyntaxKind) -> bool {
    use SyntaxKind::*;
    matches!(
        kind,
        BOOLEAN_KW | BYTE_KW | SHORT_KW | INT_KW | LONG_KW | CHAR_KW | FLOAT_KW | DOUBLE_KW
    )
}

fn primitive_keyword_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| is_primitive_keyword(t.kind()))
        .or_else(|| {
            node.children()
                .filter(|c| c.kind() == SyntaxKind::ERROR)
                .flat_map(|err| err.children_with_tokens())
                .filter_map(|e| e.into_token())
                .find(|t| is_primitive_keyword(t.kind()))
        })
}
