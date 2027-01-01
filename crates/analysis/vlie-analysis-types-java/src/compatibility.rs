// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type compatibility checks of the syntax a value or type is written in
//! (theme `J08`), and the class-file limits a declaration must stay within
//! (themes `J08` and `J11`).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::source_text;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J08032 — an assignment, compound assignment, increment or decrement whose
/// operand is a value, not a variable (JLS 15.26, 15.14.2, 15.15.1): a
/// literal, an invocation or an operator's result, `5 = x`, `m() = 2`,
/// `(x + 1)++`.
pub struct NotAVariableCheck;

impl SemanticCheck for NotAVariableCheck {
    fn name(&self) -> &'static str {
        "NotAVariableCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::VariableRequired]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NotAVariableVisitor)
    }
}

struct NotAVariableVisitor;

impl SemanticVisitor for NotAVariableVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::ASSIGN_EXPR,
            SyntaxKind::POSTFIX_EXPR,
            SyntaxKind::UNARY_EXPR,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::UNARY_EXPR
            && !node
                .children_with_tokens()
                .any(|t| matches!(t.kind(), SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS))
        {
            return;
        }
        let Some(mut operand) = node.children().next() else {
            return;
        };
        while operand.kind() == SyntaxKind::PAREN_EXPR {
            let Some(inner) = operand.children().next() else {
                return;
            };
            operand = inner;
        }
        let value = matches!(
            operand.kind(),
            SyntaxKind::LITERAL_EXPR
                | SyntaxKind::CALL_EXPR
                | SyntaxKind::BINARY_EXPR
                | SyntaxKind::UNARY_EXPR
                | SyntaxKind::POSTFIX_EXPR
                | SyntaxKind::ASSIGN_EXPR
                | SyntaxKind::TERNARY_EXPR
                | SyntaxKind::NEW_EXPR
                | SyntaxKind::NEW_ARRAY_EXPR
                | SyntaxKind::CAST_EXPR
                | SyntaxKind::INSTANCEOF_EXPR
                | SyntaxKind::CLASS_LITERAL_EXPR
                | SyntaxKind::SWITCH_EXPR
        );
        if value {
            out.push(Diagnostic::new(
                DiagnosticKind::VariableRequired,
                operand.text_range(),
            ));
        }
    }
}

/// The most dimensions an array type may have, and the most parameter slots
/// a method descriptor may take (JVMS 4.3.2, 4.3.3).
const CLASS_FILE_LIMIT: usize = 255;

/// J08033 and J11013 — a type of more than 255 array dimensions, and a method
/// or constructor whose parameters take more than 255 slots, counting a
/// `long` or `double` twice and the instance and the enclosing instance an
/// instance method or inner class constructor receives (JVMS 4.3.3, 4.11).
/// javac reports both while it writes the class file.
pub struct ClassFileLimitsCheck;

impl SemanticCheck for ClassFileLimitsCheck {
    fn name(&self) -> &'static str {
        "ClassFileLimitsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::TooManyArrayDimensions,
            DiagnosticKind::TooManyParameters,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ClassFileLimitsVisitor)
    }
}

struct ClassFileLimitsVisitor;

impl SemanticVisitor for ClassFileLimitsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::FIELD_DECL,
            SyntaxKind::LOCAL_VAR_DECL,
            SyntaxKind::PARAM,
            SyntaxKind::NEW_ARRAY_EXPR,
            SyntaxKind::METHOD_DECL,
            SyntaxKind::CONSTRUCTOR_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        match node.kind() {
            SyntaxKind::FIELD_DECL | SyntaxKind::LOCAL_VAR_DECL => {
                let type_dims = node
                    .children()
                    .find(|c| is_type_node(c.kind()))
                    .map_or(0, |t| dimensions(&t));
                for declarator in node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                {
                    if type_dims + own_dimensions(&declarator) > CLASS_FILE_LIMIT {
                        report_dimensions(&declarator, out);
                    }
                }
            }
            SyntaxKind::PARAM | SyntaxKind::NEW_ARRAY_EXPR => {
                if dimensions(node) > CLASS_FILE_LIMIT {
                    report_dimensions(node, out);
                }
            }
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL => {
                let Some(list) = node.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST)
                else {
                    return;
                };
                let Some(implicit) = implicit_slots(node) else {
                    return;
                };
                let slots = implicit
                    + list
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::PARAM)
                        .filter(|p| !is_receiver(p))
                        .map(|p| param_slots(&p))
                        .sum::<usize>();
                if slots > CLASS_FILE_LIMIT {
                    report_parameters(node, out);
                }
            }
            SyntaxKind::RECORD_DECL => {
                // The canonical constructor takes one parameter per
                // component, which the record declares implicitly unless its
                // body declares one, which is weighed as a constructor.
                if record_declares_canonical(node) || is_local(node) {
                    return;
                }
                let slots = 1 + vlie_parse_queries::ast::java::RecordDecl::cast(node.clone())
                    .into_iter()
                    .flat_map(|record| record.components())
                    .map(|c| param_slots(&c))
                    .sum::<usize>();
                if slots > CLASS_FILE_LIMIT {
                    report_parameters(node, out);
                }
            }
            _ => {}
        }
    }
}

fn report_dimensions(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    out.push(Diagnostic::new(
        DiagnosticKind::TooManyArrayDimensions,
        node.text_range(),
    ));
}

fn report_parameters(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let at = node
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map_or_else(|| node.text_range(), |n| n.text_range());
    let name = node
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map(|n| SmolStr::new(source_text(&n)))
        .unwrap_or_default();
    out.push(Diagnostic::with_args(
        DiagnosticKind::TooManyParameters,
        at,
        [name],
    ));
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::ARRAY_TYPE
            | SyntaxKind::CLASS_TYPE
            | SyntaxKind::PRIMITIVE_TYPE
            | SyntaxKind::VAR_TYPE
    )
}

/// The array dimensions `node` writes: its `[` and a varargs `...`, outside
/// its type arguments and the expressions it holds.
fn dimensions(node: &SyntaxNode) -> usize {
    let mut count = 0;
    let mut stack: Vec<SyntaxNode> = vec![node.clone()];
    while let Some(current) = stack.pop() {
        for element in current.children_with_tokens() {
            match element {
                rowan::NodeOrToken::Token(t) => {
                    if matches!(t.kind(), SyntaxKind::L_BRACKET | SyntaxKind::ELLIPSIS) {
                        count += 1;
                    }
                }
                rowan::NodeOrToken::Node(n) => {
                    let skipped = n.kind() == SyntaxKind::TYPE_ARG_LIST
                        || n.kind() == SyntaxKind::ANNOTATION
                        || (n.kind() != SyntaxKind::NEW_ARRAY_EXPR && is_expression(n.kind()));
                    if !skipped {
                        stack.push(n);
                    }
                }
            }
        }
    }
    count
}

/// The dimensions a declarator adds after its name, `int a[][]`.
fn own_dimensions(declarator: &SyntaxNode) -> usize {
    let mut count = 0;
    for element in declarator.children_with_tokens() {
        match element {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::L_BRACKET => count += 1,
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::DIMENSIONS => {
                count += dimensions(&n);
            }
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::EQ => break,
            _ => {}
        }
    }
    count
}

fn is_expression(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BINARY_EXPR
            | SyntaxKind::UNARY_EXPR
            | SyntaxKind::POSTFIX_EXPR
            | SyntaxKind::CAST_EXPR
            | SyntaxKind::TERNARY_EXPR
            | SyntaxKind::ASSIGN_EXPR
            | SyntaxKind::CALL_EXPR
            | SyntaxKind::FIELD_ACCESS_EXPR
            | SyntaxKind::ARRAY_ACCESS_EXPR
            | SyntaxKind::NEW_EXPR
            | SyntaxKind::NEW_ARRAY_EXPR
            | SyntaxKind::LAMBDA_EXPR
            | SyntaxKind::METHOD_REF_EXPR
            | SyntaxKind::INSTANCEOF_EXPR
            | SyntaxKind::SWITCH_EXPR
            | SyntaxKind::LITERAL_EXPR
            | SyntaxKind::NAME_EXPR
            | SyntaxKind::PAREN_EXPR
            | SyntaxKind::THIS_EXPR
            | SyntaxKind::SUPER_EXPR
            | SyntaxKind::CLASS_LITERAL_EXPR
            | SyntaxKind::ARRAY_INIT_EXPR
    )
}

/// The slots a parameter or record component takes: two for a `long` or a
/// `double`, one for anything else, an array included.
fn param_slots(param: &SyntaxNode) -> usize {
    let wide = param.children().any(|c| {
        c.kind() == SyntaxKind::PRIMITIVE_TYPE
            && matches!(source_text(&c).as_str(), "long" | "double")
    });
    if wide && dimensions(param) == 0 { 2 } else { 1 }
}

/// Whether the parameter `param` is a receiver parameter, `C this`, which
/// takes no slot.
fn is_receiver(param: &SyntaxNode) -> bool {
    param
        .descendants_with_tokens()
        .any(|t| t.kind() == SyntaxKind::THIS_KW)
}

/// Whether `node` is declared inside a method body, where a local class's
/// constructor takes the variables it captures as well.
fn is_local(node: &SyntaxNode) -> bool {
    node.ancestors().skip(1).any(|a| {
        matches!(
            a.kind(),
            SyntaxKind::BLOCK | SyntaxKind::NEW_EXPR | SyntaxKind::LAMBDA_EXPR
        )
    })
}

/// The slots a method or constructor takes before its declared parameters:
/// one for the instance of an instance method or a constructor, and one more
/// for the enclosing instance of an inner member class's constructor. `None`
/// for a constructor whose class also takes synthetic parameters Vlie
/// doesn't count, an enum's or a local or anonymous class's.
fn implicit_slots(decl: &SyntaxNode) -> Option<usize> {
    let is_static = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|m| {
            m.children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::STATIC_KW)
        });
    if decl.kind() == SyntaxKind::METHOD_DECL {
        return Some(usize::from(!is_static));
    }
    let class = decl.ancestors().find(|a| {
        matches!(
            a.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::INTERFACE_DECL
        )
    })?;
    if class.kind() == SyntaxKind::ENUM_DECL || is_local(&class) {
        return None;
    }
    // A class nested in another class without `static` is inner and takes
    // its enclosing instance; one nested in an interface, and a record, is
    // implicitly static (JLS 8.10, 9.5).
    let outer = class.ancestors().skip(1).find(|a| {
        matches!(
            a.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ANNOTATION_DECL
        )
    });
    let class_static = class
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|m| {
            m.children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::STATIC_KW)
        });
    let inner = class.kind() == SyntaxKind::CLASS_DECL
        && !class_static
        && outer.is_some_and(|o| {
            matches!(
                o.kind(),
                SyntaxKind::CLASS_DECL | SyntaxKind::ENUM_DECL | SyntaxKind::RECORD_DECL
            )
        });
    Some(1 + usize::from(inner))
}

/// Whether the record `record` declares its canonical constructor in its
/// body, in the compact form or with the components' parameters.
fn record_declares_canonical(record: &SyntaxNode) -> bool {
    record
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
        .is_some_and(|body| {
            body.children()
                .any(|m| m.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        })
}
