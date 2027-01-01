// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The hints of a Kotlin lambda literal: the receiver it binds `this` to,
//! and the expression that is its value.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_hir_queries::{Expr, ExprId, InferenceResult};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeKind};

use super::{HintKind, HintPart, Hinter, InlayHint, lambda_brace_end};

impl<'db> Hinter<'_, 'db> {
    /// `this: T` after the `{` of each lambda with a receiver, and `^label`
    /// before the value of each lambda written over several lines.
    pub(super) fn lambda_hints(&self, out: &mut Vec<InlayHint>) {
        let inference = vlie_inference_bodies::inference(self.db, self.func);
        let call_labels: FxHashMap<ExprId<'db>, &SmolStr> =
            self.body.body.call_argument_labels().collect();
        for (lambda, data) in self.body.body.exprs.iter() {
            let Expr::Lambda { body, label, .. } = data else {
                continue;
            };
            let Some(ty) = inference.expr_types.get(lambda) else {
                continue;
            };
            let Some(Some(ptr)) = self.body.source_map.expr_source(lambda) else {
                continue;
            };
            // Only a lambda literal opens with its `{`; a `fun` writes its
            // receiver and returns by itself.
            let Some(brace) = lambda_brace_end(self.root, ptr.file_range(self.body_base)) else {
                continue;
            };
            self.receiver_hint(ty, brace, out);
            let Some(node) = ptr.node_in_file(self.root, self.body_base) else {
                continue;
            };
            let name = match label {
                Some(label) => Some(&self.body.body.labels[*label].name),
                None => call_labels
                    .get(&lambda)
                    .copied()
                    .filter(|_| is_call_argument(&node)),
            };
            if let Some(name) = name
                && !matches!(
                    ty.kind(self.db),
                    TypeKind::Error | TypeKind::InferVar { .. }
                )
                && !inference.discards_lambda_value(lambda)
                && self.is_value(&inference, *body)
                && node
                    .text()
                    .slice(
                        TextRange::new(brace, node.text_range().end()) - node.text_range().start(),
                    )
                    .contains_char('\n')
                && let Some(offset) = result_start(self.root, &node)
            {
                out.push(InlayHint {
                    offset,
                    kind: HintKind::Return,
                    parts: vec![HintPart {
                        text: format!("^{name}"),
                        names: None,
                    }],
                });
            }
        }
    }

    fn receiver_hint(&self, ty: Type<'db>, offset: TextSize, out: &mut Vec<InlayHint>) {
        if let TypeKind::Function {
            receiver: Some(receiver),
            ..
        } = ty.kind(self.db)
            && let Some(parts) = self.type_parts(*receiver, "this: ")
        {
            out.push(InlayHint {
                offset,
                kind: HintKind::Receiver,
                parts,
            });
        }
    }

    /// Whether the lambda body `body` ends in an expression that completes
    /// with a value: not a jump, a `throw` or a call that never returns.
    fn is_value(&self, inference: &InferenceResult<'db>, body: ExprId<'db>) -> bool {
        let Expr::Block {
            tail: Some(tail), ..
        } = &self.body.body.exprs[body]
        else {
            return false;
        };
        let jumps = matches!(
            self.body.body.exprs[*tail],
            Expr::Return { .. }
                | Expr::Throw(_)
                | Expr::Break { .. }
                | Expr::Continue { .. }
                | Expr::Missing
        );
        !jumps
            && !inference
                .expr_types
                .get(*tail)
                .is_some_and(|ty| matches!(ty.kind(self.db), TypeKind::Never))
    }
}

/// Whether the lambda `node` is written as an argument of a call, so the
/// call's name labels it. An operator such as `a[i] = { }` lowers to a call
/// the source doesn't write.
fn is_call_argument(node: &SyntaxNode) -> bool {
    node.ancestors()
        .skip(1)
        .find(|parent| {
            !matches!(
                parent.kind(),
                SyntaxKind::KT_ANNOTATED_EXPR | SyntaxKind::KT_PAREN_EXPR
            )
        })
        .is_some_and(|parent| {
            matches!(
                parent.kind(),
                SyntaxKind::KT_VALUE_ARG | SyntaxKind::KT_CALL_EXPR | SyntaxKind::KT_INFIX_EXPR
            )
        })
}

/// Where the last expression of the lambda `node`'s block starts.
fn result_start(root: &SyntaxNode, node: &SyntaxNode) -> Option<TextSize> {
    let block = node
        .children()
        .find(|child| child.kind() == SyntaxKind::KT_BLOCK)?;
    let last = block.children().last()?;
    crate::inline_values::identifier_start(root, last.text_range())
}
