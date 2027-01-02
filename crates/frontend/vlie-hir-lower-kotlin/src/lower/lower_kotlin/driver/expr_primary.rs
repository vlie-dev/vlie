// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Callable-reference, string-template, and annotated-expression lowering
//! steps for [`KtLowerDriver`].

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::{
    KtAnnotatedState, KtAnnotationEntryArgs, KtLowerDriver, KtLowerTask, KtStringTemplateState,
};
use crate::lower::lower_kotlin::expr::{generic_type_operand, named_type_operand};
use crate::lower::lower_kotlin::kind::{is_kt_type, kt_type_ref};
use crate::lower::{child_node, child_nodes, kt_value_arg_expr, node_ident_range, node_ident_text};
use crate::source_map::CstPtr;
use crate::{AnnotationRef, ClassRefTarget, Expr, ExprId, Literal, LiteralKind};

impl<'db> KtLowerDriver<'_, 'db> {
    pub(super) fn start_callable_ref(&mut self, node: SyntaxNode) {
        let is_class_ref = node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_CLASS_KW);
        if is_class_ref {
            match node.children().next() {
                Some(of) if is_kt_type(of.kind()) => {
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::ClassRef(ClassRefTarget::Type(kt_type_ref(&of))),
                        &node,
                    );
                    self.exprs.push(id);
                }
                Some(of) => match generic_type_operand(&of) {
                    Some(type_ref) => {
                        let id = self.ctx.alloc_expr_with_ptr(
                            Expr::ClassRef(ClassRefTarget::Type(type_ref)),
                            &node,
                        );
                        self.exprs.push(id);
                    }
                    None => {
                        self.tasks.push(KtLowerTask::FinishClassRef { node });
                        self.tasks.push(KtLowerTask::Expr(of));
                    }
                },
                None => {
                    let absent = self.ctx.absent_expr(&node);
                    let id = self
                        .ctx
                        .alloc_expr_with_ptr(Expr::ClassRef(ClassRefTarget::Expr(absent)), &node);
                    self.exprs.push(id);
                }
            }
            return;
        }
        let first = node
            .children()
            .next()
            .filter(|c| !matches!(c.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF));
        let type_ref = if let Some(first) = first {
            // A question mark before `::` makes the qualifier a type even
            // when its name also denotes a singleton object or other value.
            let nullable = node
                .children_with_tokens()
                .any(|child| child.kind() == SyntaxKind::QUESTION);
            if nullable {
                let ty = if is_kt_type(first.kind()) {
                    kt_type_ref(&first)
                } else {
                    generic_type_operand(&first)
                        .or_else(|| named_type_operand(&first))
                        .unwrap_or(TypeRef::Error)
                };
                Some(ty.or_nullable(vlie_type_model::Nullability::Nullable))
            } else if is_kt_type(first.kind()) {
                Some(kt_type_ref(&first))
            } else if let Some(type_ref) = generic_type_operand(&first) {
                Some(type_ref)
            } else {
                self.tasks.push(KtLowerTask::FinishMethodRef { node });
                self.tasks.push(KtLowerTask::Expr(first));
                return;
            }
        } else {
            None
        };
        let method_name =
            node_ident_text(&node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::MethodRef {
                receiver: None,
                type_ref,
                method_name,
                type_args: Box::default(),
            },
            &node,
        );
        if let Some(name) = node_ident_range(&node) {
            self.ctx.source_map.member_names.insert(id, name);
        }
        self.exprs.push(id);
    }

    pub(super) fn step_finish_method_ref(&mut self, node: &SyntaxNode) {
        let receiver = self.pop_expr();
        let method_name =
            node_ident_text(node).unwrap_or_else(|| SmolStr::new_static(crate::MISSING_NAME));
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::MethodRef {
                receiver: Some(receiver),
                type_ref: None,
                method_name,
                type_args: Box::default(),
            },
            node,
        );
        if let Some(name) = node_ident_range(node) {
            self.ctx.source_map.member_names.insert(id, name);
        }
        self.exprs.push(id);
    }

    pub(super) fn start_string_template(&mut self, node: SyntaxNode) {
        use vlie_parse_queries::lexer::kotlin_literal::kotlin_template_is_raw;
        let raw = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::STRING_TEMPLATE_START)
            .is_some_and(|t| kotlin_template_is_raw(t.text()));
        let items: Vec<_> = node.children_with_tokens().collect();
        let state = Box::new(KtStringTemplateState {
            node,
            raw,
            items,
            index: 0,
            parts: Vec::new(),
        });
        self.step_string_template_loop(state);
    }

    fn step_string_template_loop(&mut self, mut state: Box<KtStringTemplateState<'db>>) {
        use vlie_parse_queries::lexer::kotlin_literal::{
            kotlin_string_ref_name, kotlin_template_part_value,
        };
        while state.index < state.items.len() {
            let item = state.items[state.index].clone();
            state.index += 1;
            match item {
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::STRING_TEMPLATE_PART => {
                    let value = kotlin_template_part_value(t.text(), state.raw);
                    let lit = self.ctx.alloc_expr(
                        Expr::Literal(Literal {
                            kind: LiteralKind::String(value),
                        }),
                        Some(CstPtr::new(
                            t.text_range(),
                            SyntaxKind::STRING_TEMPLATE_PART,
                        )),
                    );
                    state.parts.push(lit);
                }
                rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::STRING_REF => {
                    let name = SmolStr::new(kotlin_string_ref_name(t.text()));
                    let dollars = t.text().len() - t.text().trim_start_matches('$').len();
                    let range = rowan::TextRange::new(
                        t.text_range().start() + rowan::TextSize::from(dollars as u32),
                        t.text_range().end(),
                    );
                    let read = if name == "this" {
                        Expr::This { qualifier: None }
                    } else {
                        Expr::Path(crate::Path {
                            segments: Box::new([name]),
                        })
                    };
                    let reference = self
                        .ctx
                        .alloc_expr(read, Some(CstPtr::new(range, SyntaxKind::STRING_REF)));
                    state.parts.push(reference);
                }
                rowan::NodeOrToken::Node(n) => {
                    self.tasks.push(KtLowerTask::StringTemplateAfterPart(state));
                    self.tasks.push(KtLowerTask::Expr(n));
                    return;
                }
                _ => {}
            }
        }
        let id = if state.parts.is_empty() {
            let empty = self.ctx.alloc_expr(
                Expr::Literal(Literal {
                    kind: LiteralKind::String("".into()),
                }),
                None,
            );
            self.ctx
                .alloc_expr_with_ptr(Expr::StringConcat(Box::new([empty])), &state.node)
        } else {
            self.ctx.alloc_expr_with_ptr(
                Expr::StringConcat(state.parts.into_boxed_slice()),
                &state.node,
            )
        };
        self.exprs.push(id);
    }

    pub(super) fn step_string_template_after_part(
        &mut self,
        mut state: Box<KtStringTemplateState<'db>>,
    ) {
        let expr = self.pop_expr();
        state.parts.push(expr);
        self.step_string_template_loop(state);
    }

    pub(super) fn start_annotated_expr(&mut self, node: &SyntaxNode) {
        let inner_node = node
            .children()
            .find(|c| c.kind() != SyntaxKind::KT_ANNOTATION);
        let entries: Vec<KtAnnotationEntryArgs> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_ANNOTATION)
            .flat_map(|a| child_nodes(&a, SyntaxKind::KT_ANNOTATION_ENTRY))
            .map(|entry| {
                let name =
                    node_ident_text(&entry).unwrap_or_else(|| SmolStr::new_inline("Annotation"));
                let args: Vec<(Option<SyntaxNode>, SyntaxNode)> =
                    child_node(&entry, SyntaxKind::KT_VALUE_ARG_LIST)
                        .into_iter()
                        .flat_map(|list| list.children())
                        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
                        .map(|arg| (kt_value_arg_expr(&arg), arg))
                        .collect();
                (name, args)
            })
            .collect();
        let state = Box::new(KtAnnotatedState {
            node: node.clone(),
            inner: None,
            entries,
            entry_index: 0,
            annotations: Vec::new(),
        });
        if let Some(inner) = inner_node {
            self.tasks.push(KtLowerTask::AnnotatedAfterInner(state));
            self.tasks.push(KtLowerTask::StmtOrExpr(inner));
        } else {
            let absent = self.ctx.absent_expr(node);
            self.exprs.push(absent);
            self.step_annotated_after_inner(state);
        }
    }

    pub(super) fn step_annotated_after_inner(&mut self, mut state: Box<KtAnnotatedState<'db>>) {
        state.inner = Some(self.pop_expr());
        self.step_annotated_entries(state);
    }

    fn step_annotated_entries(&mut self, mut state: Box<KtAnnotatedState<'db>>) {
        if state.entry_index < state.entries.len() {
            let (name, args) = state.entries[state.entry_index].clone();
            state.entry_index += 1;
            let arg_count = args.len();
            self.tasks.push(KtLowerTask::AnnotatedAfterEntry {
                state,
                name,
                arg_count,
            });
            for (expr_opt, arg_node) in args.into_iter().rev() {
                self.push_expr_or_absent(expr_opt, &arg_node);
            }
            return;
        }
        let inner = state
            .inner
            .expect("invariant: inner set in AnnotatedAfterInner");
        let id = if state.annotations.is_empty() {
            inner
        } else {
            self.ctx.alloc_expr_with_ptr(
                Expr::Annotated {
                    expr: inner,
                    annotations: state.annotations.into_boxed_slice(),
                },
                &state.node,
            )
        };
        self.exprs.push(id);
    }

    pub(super) fn step_annotated_after_entry(
        &mut self,
        mut state: Box<KtAnnotatedState<'db>>,
        name: SmolStr,
        arg_count: usize,
    ) {
        let start = self.exprs.len() - arg_count;
        let arguments: Box<[ExprId<'db>]> = self.exprs.drain(start..).collect();
        state.annotations.push(AnnotationRef {
            name,
            qualifier: None,
            arguments,
        });
        self.step_annotated_entries(state);
    }
}
