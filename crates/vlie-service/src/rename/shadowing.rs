// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shadowing and local scope-overlap checks for rename (REQ-1452).

use std::cmp::Reverse;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::FileId;
use vlie_hir::{BindingId, BodyWithSourceMap, DefKind, ScopeIdx};
use vlie_salsa::Db;

use crate::navigation::symbol_at;

/// The declaration `new_name` would hide from a simple name, or that would
/// hide `symbol` from one of its own references, which changes what the code
/// means (REQ-1452):
///
/// - a local renamed to `new_name` hides any other declaration a simple name
///   `new_name` after it in its body names, such as a field;
/// - a field or property renamed to `new_name` is hidden from each of its
///   simple-name uses that comes after a local `new_name` of the same body.
///
/// The HIR scope of each expression decides whether the binding reaches it.
pub(super) fn shadowing<'db>(
    db: &'db dyn Db,
    symbol: &DefKind<'db>,
    new_name: &str,
    ranges: &[(FileId, TextRange)],
) -> Option<SmolStr> {
    match symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir::function_body(db, *body_owner);
            let body_base = vlie_hir::body_base_offset(db, *body_owner);
            let declared = body.source_map.binding_source(*binding)?.as_ref()?;
            let end = body
                .source_map
                .expr_sources()
                .map(|(ptr, _)| ptr.file_range(body_base).end())
                .max()?;
            let source = db.lookup_file(body_owner.file(db))?;
            let root = vlie_parser::SyntaxNode::new_root(
                vlie_parser::queries::full_cst(db, source).green().clone(),
            );
            let declared_end = declared.file_range(body_base).end();
            let after = TextRange::new(declared_end, end.max(declared_end));
            let expr_index = BodyExprIndex::new(&body, body_base);
            let name_end = body
                .source_map
                .binding_name_range_at(*binding, body_base)?
                .end();
            // A method keeps its own namespace, so only a variable is hidden.
            let mut checked = 0usize;
            for token in simple_names(&root, after, new_name) {
                checked += 1;
                if checked.is_multiple_of(1024) {
                    db.unwind_if_revision_cancelled();
                }
                let range = token.text_range();
                if name_end <= range.start()
                    && expr_index
                        .scope_of(range)
                        .is_some_and(|scope| in_scope(&body, *binding, scope))
                    && let Some(named) = symbol_at(db, source, range.start())
                    && named != *symbol
                    && matches!(
                        named,
                        DefKind::Field(_) | DefKind::Property(_) | DefKind::Local { .. }
                    )
                {
                    return Some(new_name.into());
                }
            }
            None
        }
        DefKind::Field(_) | DefKind::Property(_) => {
            for group in ranges.chunk_by(|a, b| a.0 == b.0) {
                db.unwind_if_revision_cancelled();
                let file = group[0].0;
                let Some(source) = db.lookup_file(file) else {
                    continue;
                };
                let root = vlie_parser::SyntaxNode::new_root(
                    vlie_parser::queries::full_cst(db, source).green().clone(),
                );
                let mut simple = Vec::new();
                for (i, &(_, range)) in group.iter().enumerate() {
                    if i.is_multiple_of(1024) {
                        db.unwind_if_revision_cancelled();
                    }
                    if crate::navigation::identifier_at(&root, range.start())
                        .is_some_and(|token| is_simple_name(&token))
                    {
                        simple.push(range);
                    }
                }
                if simple.is_empty() {
                    continue;
                }
                for func in crate::navigation::file_bodies(db, source) {
                    db.unwind_if_revision_cancelled();
                    let body = vlie_hir::function_body(db, func);
                    let body_base = vlie_hir::body_base_offset(db, func);
                    let matching_bindings: FxHashMap<BindingId<'_>, TextSize> = body
                        .source_map
                        .binding_source_entries()
                        .filter_map(|(id, ptr)| {
                            let _ = ptr.as_ref()?;
                            if body.body.bindings[id].name != new_name {
                                return None;
                            }
                            let name = body.source_map.binding_name_range_at(id, body_base)?;
                            Some((id, name.end()))
                        })
                        .collect();
                    if matching_bindings.is_empty() {
                        continue;
                    }
                    let expr_index = BodyExprIndex::new(&body, body_base);
                    for (i, &range) in simple.iter().enumerate() {
                        if i.is_multiple_of(1024) {
                            db.unwind_if_revision_cancelled();
                        }
                        let Some(scope) = expr_index.scope_of(range) else {
                            continue;
                        };
                        let shadowed = body.scopes.enclosing(scope).any(|(_, data)| {
                            data.bindings.iter().any(|binding| {
                                matching_bindings
                                    .get(binding)
                                    .is_some_and(|&end| end <= range.start())
                            })
                        });
                        if shadowed {
                            return Some(new_name.into());
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

pub(super) fn scopes_overlap<'db>(
    body: &BodyWithSourceMap<'db>,
    a: BindingId<'db>,
    b: BindingId<'db>,
) -> bool {
    let at = |id| body.source_map.binding_name_start_in_body(id);
    let (earlier, later) = if at(a) < at(b) { (a, b) } else { (b, a) };
    body.scopes
        .iter()
        .any(|(scope, data)| data.bindings.contains(&later) && in_scope(body, earlier, scope))
}

pub(super) fn visible_in_expression<'db>(
    body: &BodyWithSourceMap<'db>,
    binding: BindingId<'db>,
    range: TextRange,
    body_base: TextSize,
) -> bool {
    body.source_map
        .binding_name_range_at(binding, body_base)
        .is_some_and(|name| name.end() <= range.start())
        && body
            .source_map
            .expr_sources()
            .filter(|(ptr, _)| ptr.file_range(body_base).contains_range(range))
            .min_by_key(|(ptr, _)| ptr.range_in_body().len())
            .and_then(|(_, expr)| body.scopes.expr_scopes.get(expr))
            .is_some_and(|&scope| in_scope(body, binding, scope))
}

fn in_scope<'db>(
    body: &BodyWithSourceMap<'db>,
    binding: BindingId<'db>,
    scope: ScopeIdx<'db>,
) -> bool {
    body.scopes
        .enclosing(scope)
        .any(|(_, data)| data.bindings.contains(&binding))
}

/// Containment tree over a body's expression spans, built once in O(E log E)
/// so each range's innermost enclosing expression scope is found in O(log E).
struct BodyExprIndex<'db> {
    nodes: Vec<ExprNode<'db>>,
    roots: Vec<usize>,
}

struct ExprNode<'db> {
    range: TextRange,
    scope: ScopeIdx<'db>,
    children: Vec<usize>,
}

impl<'db> BodyExprIndex<'db> {
    fn new(body: &BodyWithSourceMap<'db>, body_base: TextSize) -> Self {
        let mut spans: Vec<(TextRange, ScopeIdx<'db>)> = body
            .source_map
            .expr_sources()
            .filter_map(|(ptr, expr)| {
                let &scope = body.scopes.expr_scopes.get(expr)?;
                Some((ptr.file_range(body_base), scope))
            })
            .collect();
        spans.sort_by_key(|(range, _)| (range.start(), Reverse(range.end())));
        let mut nodes: Vec<ExprNode<'db>> = Vec::with_capacity(spans.len());
        let mut roots: Vec<usize> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        for (range, scope) in spans {
            while let Some(&top) = stack.last() {
                if nodes[top].range.contains_range(range) {
                    break;
                }
                stack.pop();
            }
            let index = nodes.len();
            nodes.push(ExprNode {
                range,
                scope,
                children: Vec::new(),
            });
            if let Some(&parent) = stack.last() {
                nodes[parent].children.push(index);
            } else {
                roots.push(index);
            }
            stack.push(index);
        }
        Self { nodes, roots }
    }

    fn scope_of(&self, query: TextRange) -> Option<ScopeIdx<'db>> {
        let mut current = self.find_in(&self.roots, query)?;
        while let Some(child) = self.find_in(&self.nodes[current].children, query) {
            current = child;
        }
        Some(self.nodes[current].scope)
    }

    fn find_in(&self, list: &[usize], query: TextRange) -> Option<usize> {
        let pos = list.partition_point(|&idx| self.nodes[idx].range.start() <= query.start());
        let candidate = *list.get(pos.checked_sub(1)?)?;
        self.nodes[candidate]
            .range
            .contains_range(query)
            .then_some(candidate)
    }
}

/// The identifiers spelled `name` in `range` of `root` that stand alone,
/// with no receiver or qualifier before them.
fn simple_names<'a>(
    root: &'a vlie_parser::SyntaxNode,
    range: TextRange,
    name: &'a str,
) -> impl Iterator<Item = vlie_parser::SyntaxToken> + 'a {
    root.descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(move |token| {
            token.kind() == vlie_common::SyntaxKind::IDENT
                && crate::navigation::names(token, name)
                && range.contains_range(token.text_range())
        })
        .filter(is_simple_name)
}

/// Whether `token` stands alone, with no `.`, `?.` or `::` before it, so a
/// local of its name would hide what it names.
pub(super) fn is_simple_name(token: &vlie_parser::SyntaxToken) -> bool {
    let mut before = token.prev_token();
    while let Some(previous) = before.as_ref().filter(|t| t.kind().is_trivia()) {
        before = previous.prev_token();
    }
    !before.is_some_and(|t| {
        matches!(
            t.kind(),
            vlie_common::SyntaxKind::DOT
                | vlie_common::SyntaxKind::SAFE_DOT
                | vlie_common::SyntaxKind::COLON_COLON
        )
    })
}
