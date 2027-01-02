// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin CST-to-[`FormatElement`] frontend (`SPC-0340`).
//!
//! Lowers a Kotlin `rowan` CST into language-agnostic [`FormatElement`] IR
//! with lossless comment attachment (`REQ-1421`, `REQ-8203`), verbatim `ERROR`
//! and string-template preservation (`REQ-1422`), Kotlin ASI-safe line
//! breaking (`REQ-8207`), and break-before-dot call chains (`REQ-8211`).

mod expr;

use rowan::NodeOrToken;
use vlie_syntax::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::comments::{Comments, is_verbatim, newlines_between};
use crate::cst::{
    Delimited, Frontend, Gap, ItemRules, MAX_FORMAT_DEPTH, SyntaxElement, brace_body, clause_gap,
    delimited_list, first_sig_token, format_verbatim_node, if_ladder, is_word_like, last_sig_token,
    needs_space_between_elements, wrap_comments,
};
use crate::ir::{FormatElement, expand_group, hard_line, indent, list, soft_line};

/// Lowers a Kotlin [`SyntaxKind::KT_SOURCE_FILE`] CST root into
/// [`FormatElement`] IR.
pub(crate) fn format_root(
    children: &[SyntaxElement],
    source: &str,
    comments: &Comments,
) -> FormatElement {
    let rules = ItemRules {
        newlines_end_statements: true,
        blank_between: |prev, next| {
            let import = SyntaxKind::KT_IMPORT_DIRECTIVE;
            prev == SyntaxKind::KT_PACKAGE_DIRECTIVE
                || (prev == import && next != import)
                || is_top_level_decl(prev)
                || is_top_level_decl(next)
        },
    };
    let mut out = Vec::with_capacity(children.len() * 2 + 1);
    KotlinCtx { source, comments }.push_items(children, 0, rules, &mut out);
    out.push(hard_line());
    list(out)
}

pub(super) struct KotlinCtx<'a> {
    source: &'a str,
    comments: &'a Comments,
}

impl Frontend for KotlinCtx<'_> {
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
        let delimited = |open, close| {
            delimited_list(self, self.children(node), (open, close), depth, soft_line)
        };
        let inner = match node.kind() {
            SyntaxKind::KT_CLASS_BODY | SyntaxKind::KT_BLOCK => brace_body(self, node, depth),
            SyntaxKind::KT_MODIFIER_LIST => self.format_modifier_list(node, depth),
            SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_OBJECT_LITERAL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            | SyntaxKind::KT_INIT_BLOCK
            | SyntaxKind::KT_ENUM_ENTRY
            | SyntaxKind::KT_PRIMARY_CONSTRUCTOR
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR
            | SyntaxKind::KT_PROPERTY_DECL => self.format_declaration(node, depth),
            SyntaxKind::KT_DESTRUCTURING_DECL => {
                let bracketed = self
                    .children(node)
                    .first()
                    .and_then(first_sig_token)
                    .is_some_and(|token| token.kind() == SyntaxKind::L_BRACKET);
                if bracketed {
                    delimited(SyntaxKind::L_BRACKET, SyntaxKind::R_BRACKET)
                } else {
                    delimited(SyntaxKind::L_PAREN, SyntaxKind::R_PAREN)
                }
            }
            SyntaxKind::KT_PARAM_LIST
            | SyntaxKind::KT_CLASS_PARAM_LIST
            | SyntaxKind::KT_PAREN_EXPR
            | SyntaxKind::KT_PAREN_TYPE => delimited(SyntaxKind::L_PAREN, SyntaxKind::R_PAREN),
            SyntaxKind::KT_VALUE_ARG_LIST => self.format_value_arg_list(node, depth),
            SyntaxKind::KT_TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_ARG_LIST => {
                delimited(SyntaxKind::LT, SyntaxKind::GT)
            }
            SyntaxKind::KT_COLLECTION_LITERAL_EXPR => {
                delimited(SyntaxKind::L_BRACKET, SyntaxKind::R_BRACKET)
            }
            SyntaxKind::KT_LAMBDA_EXPR => self.format_lambda(node, depth),
            SyntaxKind::KT_WHEN_EXPR => self.format_when_expr(node, depth),
            SyntaxKind::KT_WHEN_ENTRY => self.format_when_entry(node, depth),
            SyntaxKind::KT_WHEN_CONDITION => self.format_sequence(node, depth, |prev, next| {
                if is_negated_keyword(prev, next) {
                    Gap::Tight
                } else {
                    self.spacing(prev, next)
                }
            }),
            SyntaxKind::KT_IS_EXPR | SyntaxKind::KT_IN_EXPR => {
                self.format_sequence(node, depth, |prev, next| {
                    Gap::space_if(!is_negated_keyword(prev, next))
                })
            }
            SyntaxKind::KT_IF_EXPR => return if_ladder(self, node, depth, SyntaxKind::KT_ELSE_KW),
            SyntaxKind::KT_DO_WHILE_STMT => self.format_do_while(node, depth),
            SyntaxKind::KT_TRY_EXPR => {
                self.format_sequence(node, depth, |prev, next| match next.kind() {
                    SyntaxKind::KT_CATCH_CLAUSE | SyntaxKind::KT_FINALLY_CLAUSE => {
                        clause_gap(self, prev)
                    }
                    _ => self.spacing(prev, next),
                })
            }
            SyntaxKind::KT_BINARY_EXPR => return self.format_binary_chain(node, depth),
            SyntaxKind::KT_INFIX_EXPR | SyntaxKind::KT_ELVIS_EXPR => {
                self.format_spaced_infix(node, depth)
            }
            SyntaxKind::KT_DOT_EXPR
            | SyntaxKind::KT_SAFE_ACCESS_EXPR
            | SyntaxKind::KT_CALL_EXPR => return self.format_call_chain(node, depth),
            SyntaxKind::KT_INDEX_EXPR => self.format_sequence(node, depth, |prev, _| {
                Gap::space_if(prev.kind() == SyntaxKind::COMMA)
            }),
            SyntaxKind::KT_CATCH_CLAUSE => self.format_sequence(node, depth, |_, _| Gap::Space),
            SyntaxKind::KT_POSTFIX_EXPR
            | SyntaxKind::KT_SPREAD_EXPR
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_CALLABLE_REF
            | SyntaxKind::KT_LABEL
            | SyntaxKind::KT_RANGE_EXPR
            | SyntaxKind::KT_THIS_EXPR
            | SyntaxKind::KT_SUPER_EXPR
            | SyntaxKind::KT_USER_TYPE => self.format_sequence(node, depth, |_, _| Gap::Tight),
            SyntaxKind::KT_JUMP_EXPR => self.format_jump(node, depth),
            SyntaxKind::KT_LABELED_EXPR => self.format_labeled_expr(node, depth),
            SyntaxKind::KT_ANNOTATED_EXPR => self.format_annotated_expr(node, depth),
            SyntaxKind::KT_ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY => {
                self.format_annotation(node, depth)
            }
            // The colon stands apart from both its sides.
            SyntaxKind::KT_TYPE_CONSTRAINT => {
                self.format_sequence(node, depth, |prev, next| match next.kind() {
                    SyntaxKind::COLON => Gap::Space,
                    _ => self.spacing(prev, next),
                })
            }
            _ => self.format_spaced(node, depth),
        };

        wrap_comments(node, self.comments, inner)
    }
}

impl KotlinCtx<'_> {
    fn format_modifier_list(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let own_lines = modifies_declaration(node);
        let keywords = self
            .children(node)
            .iter()
            .find(|child| !is_annotation(child.kind()))
            .map_or(node.text_range().end(), |child| child.text_range().start());
        self.format_sequence(node, depth, |prev, _| {
            if own_lines && prev.text_range().start() < keywords {
                Gap::Line
            } else {
                Gap::Space
            }
        })
    }

    fn format_declaration(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let gap = |prev: &SyntaxElement, next: &SyntaxElement| {
            if self.is_annotation_list(prev) {
                Gap::Line
            } else {
                Gap::space_if(kt_declaration_needs_space(
                    node.kind(),
                    prev,
                    next,
                    self.comments,
                ))
            }
        };
        let children = self.children(node);
        // Only a property has accessors, and nothing but a `;` follows them.
        let accessors = children
            .iter()
            .position(is_accessor)
            .unwrap_or(children.len());
        let (header, accessors) = children.split_at(accessors);
        let mut out = Vec::with_capacity(children.len() * 2);
        self.push_sequence(header, depth, gap, &mut out);
        if let Some(first) = accessors.first() {
            // The first element is an accessor, so a semicolon after one
            // always has a predecessor in this slice.
            let mut prev = first;
            for element in accessors {
                let formatted = self.format_element(element, depth);
                if is_accessor(element) {
                    out.push(indent(list(vec![hard_line(), formatted])));
                } else {
                    self.push_gap(gap(prev, element), element, &mut out);
                    out.push(formatted);
                }
                prev = element;
            }
        }
        list(out)
    }

    /// Whether `element` is the modifier list of a declaration and holds only
    /// annotations.
    fn is_annotation_list(&self, element: &SyntaxElement) -> bool {
        element.as_node().is_some_and(|modifiers| {
            modifiers.kind() == SyntaxKind::KT_MODIFIER_LIST
                && modifies_declaration(modifiers)
                && self
                    .children(modifiers)
                    .iter()
                    .all(|child| is_annotation(child.kind()))
        })
    }

    fn format_when_expr(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let parts = Delimited::new(
            self.children(node),
            (SyntaxKind::L_BRACE, SyntaxKind::R_BRACE),
        );
        let Some(open) = &parts.open else {
            return self.format_spaced(node, depth);
        };
        let mut head = parts.before.clone();
        head.push(NodeOrToken::Token(open.clone()));
        let mut out = Vec::new();
        self.push_sequence(&head, depth, |_, _| Gap::Space, &mut out);
        if !parts.inner.is_empty() {
            let mut body = vec![hard_line()];
            self.push_items(&parts.inner, depth, ItemRules::preserving(false), &mut body);
            out.push(indent(list(body)));
        }
        if !parts.tail.is_empty() {
            if !parts.inner.is_empty() {
                out.push(hard_line());
            }
            parts.push_tail(self, depth, &mut out);
        }
        expand_group(list(out))
    }

    fn format_when_entry(&self, node: &SyntaxNode, depth: usize) -> FormatElement {
        let has_arrow = node
            .children_with_tokens()
            .any(|child| child.kind() == SyntaxKind::ARROW);
        self.format_sequence(node, depth, |prev, next| {
            // Without its `->`, only a line break keeps a condition apart from
            // the code below it: `f` and `()` would join into a call.
            if !has_arrow && newlines_between(prev, next, self.comments) > 0 {
                Gap::Line
            } else {
                self.spacing(prev, next)
            }
        })
    }
}

fn is_accessor(element: &SyntaxElement) -> bool {
    matches!(
        element.kind(),
        SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER | SyntaxKind::KT_BACKING_FIELD
    )
}

fn is_top_level_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
    )
}

/// Whether `mod_list` holds the modifiers of a declaration rather than those of
/// a type that the declaration writes after its keyword.
fn modifies_declaration(mod_list: &SyntaxNode) -> bool {
    mod_list
        .parent()
        .is_some_and(|parent| is_decl_modifier_parent(parent.kind()))
        && !std::iter::successors(mod_list.prev_sibling_or_token(), |element| {
            element.prev_sibling_or_token()
        })
        .any(|element| {
            element
                .as_token()
                .is_some_and(|token| !token.kind().is_trivia())
        })
}

fn is_decl_modifier_parent(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_PROPERTY_DECL
            | SyntaxKind::KT_TYPEALIAS_DECL
            | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
    )
}

fn is_annotation(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY
    )
}

/// Whether `prev` and `next` are the `!` and the keyword of `!is` or `!in`.
fn is_negated_keyword(prev: &SyntaxElement, next: &SyntaxElement) -> bool {
    prev.kind() == SyntaxKind::BANG
        && matches!(next.kind(), SyntaxKind::KT_IS_KW | SyntaxKind::KT_IN_KW)
}

fn kt_declaration_needs_space(
    parent_kind: SyntaxKind,
    prev: &SyntaxElement,
    next: &SyntaxElement,
    comments: &Comments,
) -> bool {
    if next.kind() == SyntaxKind::KT_DESTRUCTURING_DECL {
        return true;
    }
    if comments.leads(next) {
        return needs_space_between_elements(prev, next, comments);
    }
    // A supertype list owns its colon. Type annotations keep the colon tight.
    if first_sig_token(next).is_some_and(|token| token.kind() == SyntaxKind::COLON) {
        return matches!(
            parent_kind,
            SyntaxKind::KT_CLASS_DECL
                | SyntaxKind::KT_OBJECT_DECL
                | SyntaxKind::KT_OBJECT_LITERAL
                | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
        );
    }
    // No space between a name and its type parameters or parameter list, or
    // between `KT_RECEIVER_TYPE` and `.`, or between `.` and member name.
    if matches!(
        next,
        NodeOrToken::Node(n)
            if matches!(
                n.kind(),
                SyntaxKind::KT_PARAM_LIST
                    | SyntaxKind::KT_CLASS_PARAM_LIST
                    | SyntaxKind::KT_VALUE_ARG_LIST
                    | SyntaxKind::KT_TYPE_PARAM_LIST
            )
    ) {
        if matches!(
            prev,
            NodeOrToken::Node(p)
                if matches!(p.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF)
        ) {
            return false;
        }
        // `fun <T> foo()` has a space between `fun` and `<T>`.
        if matches!(prev, NodeOrToken::Token(t) if t.kind() == SyntaxKind::KT_FUN_KW)
            && matches!(next, NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        {
            return true;
        }
        // `constructor(x: Int)` has no space before `(`.
        if matches!(prev, NodeOrToken::Token(t) if t.text() == "constructor") {
            return false;
        }
    }
    // `class Foo(x: Int)` has no space between `Foo` / `<T>` and primary constructor
    // when the primary constructor has no modifiers or `constructor` keyword.
    if matches!(next, NodeOrToken::Node(n) if n.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        && first_sig_token(next).is_some_and(|t| t.kind() == SyntaxKind::L_PAREN)
    {
        return false;
    }
    // Space after `KT_TYPE_PARAM_LIST` in `fun <T> Foo<T>.bar()`.
    if parent_kind == SyntaxKind::KT_FUN_DECL
        && matches!(prev, NodeOrToken::Node(p) if p.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
    {
        let next_first = first_sig_token(next).map(|t| t.kind());
        return next_first.is_some_and(|k| is_word_like(k) || k == SyntaxKind::L_PAREN);
    }
    // Space after `KT_MODIFIER_LIST` before `(` or word.
    if matches!(prev, NodeOrToken::Node(p) if p.kind() == SyntaxKind::KT_MODIFIER_LIST) {
        return last_sig_token(prev).is_some();
    }
    needs_space_between_elements(prev, next, comments)
}
