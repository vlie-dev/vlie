// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java CST-to-[`FormatElement`] frontend (`SPC-0340`).
//!
//! Lowers a Java `rowan` CST into language-agnostic [`FormatElement`] IR with
//! lossless comment attachment (`REQ-1421`, `REQ-8203`), verbatim `ERROR` and
//! text-block preservation (`REQ-1422`), group line-width breaking
//! (`REQ-8207`), and break-before-dot call chains (`REQ-8211`).

mod expr;

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

use crate::comments::{Comments, is_verbatim};
use crate::cst::{
    Frontend, Gap, ItemRules, MAX_FORMAT_DEPTH, SyntaxElement, brace_body, clause_gap,
    delimited_list, first_sig_token, format_verbatim_node, if_ladder, is_word_like,
    needs_space_between_elements, wrap_comments,
};
use crate::ir::{FormatElement, hard_line, indent, list, soft_line};

/// Lowers a Java [`SyntaxKind::SOURCE_FILE`] CST root into [`FormatElement`] IR.
pub(crate) fn format_root(
    children: &[SyntaxElement],
    source: &str,
    comments: &Comments,
) -> FormatElement {
    let rules = ItemRules {
        newlines_end_statements: false,
        blank_between: |prev, next| {
            prev == SyntaxKind::PACKAGE_DECL
                || (is_import(prev) && !is_import(next))
                || is_type_or_module_decl(prev)
                || is_type_or_module_decl(next)
        },
    };
    let mut out = Vec::with_capacity(children.len() * 2 + 1);
    JavaCtx { source, comments }.push_items(children, 0, rules, &mut out);
    out.push(hard_line());
    list(out)
}

pub(super) struct JavaCtx<'a> {
    source: &'a str,
    comments: &'a Comments,
}

impl Frontend for JavaCtx<'_> {
    fn source(&self) -> &str {
        self.source
    }

    fn comments(&self) -> &Comments {
        self.comments
    }

    fn format_node(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        if depth >= MAX_FORMAT_DEPTH || is_verbatim(node) {
            return format_verbatim_node(node, self.source, self.comments);
        }

        let depth = depth + 1;
        let delimited =
            |open, close| delimited_list(self, self.children(node), (open, close), depth, soft_line);
        let inner = match node.kind() {
            SyntaxKind::ENUM_BODY
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::MODULE_BODY
            | SyntaxKind::BLOCK
            | SyntaxKind::SWITCH_BODY => brace_body(self, node, depth),
            SyntaxKind::SWITCH_CASE => self.format_switch_case(node, depth),
            SyntaxKind::MODIFIER_LIST => self.format_modifier_list(node, depth),
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::INITIALIZER_BLOCK
            | SyntaxKind::MODULE_DECL
            | SyntaxKind::ENUM_CONSTANT => self.format_declaration(node, depth),
            SyntaxKind::PARAM_LIST | SyntaxKind::RESOURCE_LIST | SyntaxKind::PAREN_EXPR => {
                delimited(SyntaxKind::L_PAREN, SyntaxKind::R_PAREN)
            }
            SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::TYPE_ARG_LIST => {
                delimited(SyntaxKind::LT, SyntaxKind::GT)
            }
            SyntaxKind::ARG_LIST => self.format_arg_list(node, depth),
            SyntaxKind::ARRAY_INIT_EXPR => self.format_array_init(node, depth),
            SyntaxKind::IF_STMT => return if_ladder(self, node, depth, SyntaxKind::ELSE_KW),
            // The colon stands apart from both its sides.
            SyntaxKind::FOR_EACH_STMT | SyntaxKind::ASSERT_STMT => {
                self.format_sequence(node, depth, |prev, next| match next.kind() {
                    SyntaxKind::COLON => Gap::Space,
                    _ => self.spacing(prev, next),
                })
            }
            SyntaxKind::DO_WHILE_STMT => {
                self.format_sequence(node, depth, |prev, next| match next.kind() {
                    SyntaxKind::WHILE_KW => clause_gap(self, prev),
                    _ => self.spacing(prev, next),
                })
            }
            SyntaxKind::TRY_STMT => {
                self.format_sequence(node, depth, |prev, next| match next.kind() {
                    SyntaxKind::CATCH_CLAUSE | SyntaxKind::FINALLY_CLAUSE => clause_gap(self, prev),
                    _ => self.spacing(prev, next),
                })
            }
            SyntaxKind::LABELED_STMT => {
                self.format_sequence(node, depth, |prev, _| match prev.kind() {
                    SyntaxKind::COLON => Gap::Line,
                    _ => Gap::Tight,
                })
            }
            SyntaxKind::YIELD_STMT => self.format_sequence(node, depth, |_, next| {
                Gap::space_if(next.kind() != SyntaxKind::SEMICOLON)
            }),
            SyntaxKind::BINARY_EXPR => return self.format_binary_chain(node, depth),
            SyntaxKind::TERNARY_EXPR => self.format_ternary_expr(node, depth),
            SyntaxKind::POSTFIX_EXPR => self.format_sequence(node, depth, |_, _| Gap::Tight),
            SyntaxKind::CALL_EXPR | SyntaxKind::FIELD_ACCESS_EXPR => {
                return self.format_call_chain(node, depth);
            }
            SyntaxKind::ANNOTATION => self.format_annotation(node, depth),
            SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE | SyntaxKind::METHOD_REF_EXPR => {
                self.format_tight_type_or_ref(node, depth)
            }
            _ => self.format_spaced(node, depth),
        };

        wrap_comments(node, self.comments, inner)
    }
}

impl JavaCtx<'_> {
    fn format_modifier_list(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let own_lines = node
            .parent()
            .is_some_and(|parent| is_declaration_modifier_parent(parent.kind()));
        let keywords = self
            .children(node)
            .iter()
            .find(|child| child.kind() != SyntaxKind::ANNOTATION)
            .map_or(node.text_range().end(), |child| child.text_range().start());
        self.format_sequence(node, depth, |prev, next| {
            if own_lines && prev.text_range().start() < keywords {
                Gap::Line
            } else {
                // A minus joins the two halves of `non-sealed`.
                Gap::space_if(prev.kind() != SyntaxKind::MINUS && next.kind() != SyntaxKind::MINUS)
            }
        })
    }

    fn format_declaration(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let own_lines = is_declaration_modifier_parent(node.kind());
        self.format_sequence(node, depth, |prev, next| {
            if own_lines && self.is_annotation_list(prev) {
                Gap::Line
            } else {
                Gap::space_if(declaration_needs_space(
                    node.kind(),
                    prev,
                    next,
                    self.comments,
                ))
            }
        })
    }

    /// Whether `element` is a modifier list that holds only annotations.
    fn is_annotation_list(&self, element: &SyntaxElement) -> bool {
        element.as_node().is_some_and(|modifiers| {
            modifiers.kind() == SyntaxKind::MODIFIER_LIST
                && self
                    .children(modifiers)
                    .iter()
                    .all(|child| child.kind() == SyntaxKind::ANNOTATION)
        })
    }

    fn format_switch_case(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let children = self.children(node);
        let label = children
            .iter()
            .position(|child| child.kind() == SyntaxKind::COLON)
            .map_or(children.len(), |colon| colon + 1);
        let (label, statements) = children.split_at(label);

        let mut out = Vec::new();
        self.push_sequence(
            label,
            depth,
            |prev, next| match next.kind() {
                SyntaxKind::COLON => Gap::Tight,
                _ => self.spacing(prev, next),
            },
            &mut out,
        );
        if !statements.is_empty() {
            let mut body = vec![hard_line()];
            self.push_items(statements, depth, ItemRules::preserving(false), &mut body);
            out.push(indent(list(body)));
        }
        list(out)
    }
}

fn is_import(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::IMPORT_DECL | SyntaxKind::IMPORT_MODULE_DECL
    )
}

fn is_type_or_module_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::MODULE_DECL
    )
}

fn is_declaration_modifier_parent(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::FIELD_DECL
            | SyntaxKind::ENUM_CONSTANT
            | SyntaxKind::MODULE_DECL
    )
}

fn declaration_needs_space(
    parent_kind: SyntaxKind,
    prev: &SyntaxElement,
    next: &SyntaxElement,
    comments: &Comments,
) -> bool {
    // `@interface` has no space between `@` and `interface`.
    if parent_kind == SyntaxKind::ANNOTATION_DECL
        && matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::AT)
    {
        return false;
    }
    // No space between a type/record/method/constructor name and `<...>` or `(...)`.
    if matches!(
        next,
        NodeOrToken::Node(n)
            if matches!(
                n.kind(),
                SyntaxKind::PARAM_LIST | SyntaxKind::ARG_LIST | SyntaxKind::TYPE_PARAM_LIST
            )
    ) && matches!(
        prev,
        NodeOrToken::Node(p) if matches!(p.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF)
    ) {
        return false;
    }
    // Space after `TYPE_PARAM_LIST` in generic methods (`<T> void f()`).
    if matches!(prev, NodeOrToken::Node(p) if p.kind() == SyntaxKind::TYPE_PARAM_LIST) {
        let next_first = first_sig_token(next).map(|t| t.kind());
        return next_first
            .is_some_and(|k| is_word_like(k) || k == SyntaxKind::L_BRACE || k == SyntaxKind::AT);
    }
    needs_space_between_elements(prev, next, comments)
}
