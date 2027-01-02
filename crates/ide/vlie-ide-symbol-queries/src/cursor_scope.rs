// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The body and the scope of it a cursor sits in, so an editor feature asks
//! name resolution what is visible there instead of judging each binding of
//! the file against the syntax tree around the cursor.

mod meaning;

pub use meaning::NamePlace;
pub use vlie_analysis_symbols::body_owners::{bodies_around, bodies_at};

use std::cmp::Ordering;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use vlie_hir_queries::{BodyWithSourceMap, Expr, FunctionLoc, ScopeIdx, ScopeKind};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

/// The body of `file` the cursor at `at` sits in and the scope of that body
/// in force there: the scope a name typed at `at` resolves in.
pub struct CursorScope<'db> {
    /// The body's address.
    pub func: FunctionLoc<'db>,
    /// The body [`vlie_hir_queries::function_body`]`(func)` lowered.
    pub body: Arc<BodyWithSourceMap<'db>>,
    /// The scope of `body` in force at the cursor.
    pub scope: ScopeIdx<'db>,
}

/// The innermost body of `file` at the cursor and the scope in force there.
/// The gap runs from the preceding code token's end to the cursor. Leading
/// trivia can belong to the next expression, even before a lambda's opening
/// brace. Return `None` where no body's expression holds the cursor,
/// as in a class body between members.
///
/// The cursor sits in the innermost expression whose range holds it, its end
/// included, as the end of a name being typed is. A body or a block without
/// its closing brace holds everything after it. Between nodes, use the
/// scope before the next node opens its own scopes, or the scope left open
/// after the last node (JLS 6.3, 6.3.2 and Kotlin statement scopes).
pub fn cursor_scope<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    gap: TextRange,
) -> Option<CursorScope<'db>> {
    let at = gap.end();
    let mut best: Option<(TextRange, CursorScope<'db>)> = None;
    let token =
        vlie_parse_queries::positioning::token_at_offset(root, gap.start()).left_biased()?;
    let site = token.parent()?;
    let unclosed: Vec<TextRange> = unclosed_around(&token)
        .map(|node| node.text_range())
        .collect();
    let empty_initializer = empty_initializer_name(&token);
    // The parser puts a lambda's closing brace and preceding trivia in the
    // lambda expression, outside its unbraced KT_BLOCK child. A gap after
    // the body's last token still belongs to that block, including its
    // last local declaration.
    let trailing_lambda_block = site.ancestors().find_map(|node| {
        if node.kind() != SyntaxKind::KT_BLOCK {
            return None;
        }
        let parent = node.parent()?;
        if parent.kind() != SyntaxKind::KT_LAMBDA_EXPR {
            return None;
        }
        let before_close = parent.last_token().is_some_and(|close| {
            close.kind() == SyntaxKind::R_BRACE && at <= close.text_range().start()
        });
        (before_close || unclosed.contains(&parent.text_range())).then(|| node.text_range())
    });
    let holds = |range: TextRange| {
        holds(range, at)
            || trailing_lambda_block == Some(range)
            || unclosed.iter().any(|open| range.contains_range(*open))
    };
    for func in bodies_at(db, file, &site) {
        if func.owner(db) == vlie_hir_queries::BodyOwner::ClassInit
            && token.kind() != SyntaxKind::EQ
            && !site.ancestors().any(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::KT_PROPERTY_DECL
                        | SyntaxKind::KT_INIT_BLOCK
                        | SyntaxKind::KT_CLASS_PARAM
                        | SyntaxKind::KT_DELEGATION_SPECIFIER
                ) && holds(node.text_range())
            })
        {
            continue;
        }
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let root_range = body
            .body
            .body_expr
            .and_then(|root| body.source_map.expr_source(root))
            .and_then(Option::as_ref)
            .map(|ptr| ptr.file_range(body_base));
        if root_range.is_some_and(|range| !holds(range)) {
            continue;
        }
        let innermost = body
            .source_map
            .expr_sources()
            .filter(|(ptr, expr)| {
                holds(ptr.file_range(body_base))
                    && (ptr.file_range(body_base).start() < gap.start()
                        || Some(**expr) == body.body.body_expr)
            })
            .filter_map(|(ptr, expr)| {
                Some((
                    ptr.file_range(body_base),
                    *body.scopes.expr_scopes.get(expr)?,
                ))
            })
            .reduce(|a, b| if inner(&body, b, a) { b } else { a });
        let Some((range, scope)) = innermost else {
            continue;
        };
        if best
            .as_ref()
            .is_some_and(|(best_range, _)| best_range.len() <= range.len())
        {
            continue;
        }
        let mut scope = scope_in(&body, (range, scope), root, gap, body_base);
        // A desugared for or switch declaration can map its whole expression
        // to the last declarator's scope. Even if that is the outer range
        // selected above, earlier cursor positions cannot see later names.
        while let Some(data) = body.scopes.get(scope)
            && data.kind == ScopeKind::Declaration
            && !data.bindings.is_empty()
            && data.bindings.iter().all(|&binding| {
                body.source_map
                    .binding_name_range_at(binding, body_base)
                    .is_some_and(|name| at <= name.start())
            })
            && let Some(parent) = data.parent()
        {
            scope = parent;
        }
        if let Some(name) = empty_initializer {
            let mut enclosing = Some(scope);
            while let Some(data) = enclosing.and_then(|scope| body.scopes.get(scope)) {
                enclosing = data.parent();
                if data.bindings.iter().any(|&binding| {
                    body.source_map.binding_name_range_at(binding, body_base) == Some(name)
                }) {
                    scope = enclosing.unwrap_or(scope);
                    break;
                }
            }
        }
        best = Some((range, CursorScope { func, body, scope }));
    }
    best.map(|(_, found)| found)
}

/// The binding whose assignment token immediately precedes the gap and
/// belongs to a declaration without an initializer expression. Recovery can
/// have allocated its binding already, though completion must hide it here.
fn empty_initializer_name(token: &SyntaxToken) -> Option<TextRange> {
    if token.kind() != SyntaxKind::EQ {
        return None;
    }
    let declaration = token.parent()?;
    if !matches!(
        declaration.kind(),
        SyntaxKind::DECLARATOR
            | SyntaxKind::LOCAL_VAR_DECL
            | SyntaxKind::KT_PROPERTY_DECL
            | SyntaxKind::KT_DESTRUCTURING_DECL
    ) {
        return None;
    }
    let has_value = declaration
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|following| following.text_range().start() >= token.text_range().end())
        .any(|following| {
            !following.kind().is_trivia()
                && !matches!(
                    following.kind(),
                    SyntaxKind::SEMICOLON | SyntaxKind::COMMA | SyntaxKind::R_BRACE
                )
        });
    if has_value {
        return None;
    }
    Some(crate::navigation::header_name(&declaration)?.text_range())
}

/// The nodes around `last` that end with it though their `{` has no `}`. What
/// is typed after `last` is still in each of them.
pub fn unclosed_around(last: &SyntaxToken) -> impl Iterator<Item = SyntaxNode> {
    let end = last.text_range().end();
    last.parent_ancestors()
        .take_while(move |node| node.text_range().end() == end)
        .filter(|node| {
            let has = |kind| {
                node.children_with_tokens()
                    .any(|child| child.as_token().is_some_and(|token| token.kind() == kind))
            };
            has(SyntaxKind::L_BRACE) && !has(SyntaxKind::R_BRACE)
        })
}

/// Whether `range` holds the cursor at `at`, its end included.
fn holds(range: TextRange, at: TextSize) -> bool {
    range.start() <= at && at <= range.end()
}

/// Whether the expression `candidate` sits in more tightly than `current`:
/// a narrower range, or the same range lowered in a deeper scope, as a
/// lambda and the block that is its body share one range.
fn inner<'db>(
    body: &BodyWithSourceMap<'db>,
    candidate: (TextRange, ScopeIdx<'db>),
    current: (TextRange, ScopeIdx<'db>),
) -> bool {
    candidate
        .0
        .len()
        .cmp(&current.0.len())
        .then_with(|| scope_order(body, current.1, candidate.1))
        .is_lt()
}

/// Outer scopes sort first. Unrelated scopes on a recovered range use
/// stable arena order so a source map's iteration order never breaks ties.
fn scope_order<'db>(body: &BodyWithSourceMap<'db>, a: ScopeIdx<'db>, b: ScopeIdx<'db>) -> Ordering {
    if a == b {
        Ordering::Equal
    } else if body.scopes.encloses(a, b) {
        Ordering::Less
    } else if body.scopes.encloses(b, a) {
        Ordering::Greater
    } else {
        a.cmp(&b)
    }
}

/// Arms have no expression pointer of their own. Trivia before the next
/// label can already belong to it, so follow the token *before* the gap.
fn enclosing_arm(root: &SyntaxNode, outer: TextRange, before: TextSize) -> Option<SyntaxNode> {
    vlie_parse_queries::positioning::token_at_offset(root, before)
        .left_biased()?
        .parent_ancestors()
        .take_while(|node| outer.contains_range(node.text_range()))
        .find(|node| {
            matches!(
                node.kind(),
                SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE | SyntaxKind::KT_WHEN_ENTRY
            )
        })
}

/// The scope in force in the gap inside the enclosing expression.
fn scope_in<'db>(
    body: &BodyWithSourceMap<'db>,
    (outer, outer_scope): (TextRange, ScopeIdx<'db>),
    root: &SyntaxNode,
    gap: TextRange,
    body_base: TextSize,
) -> ScopeIdx<'db> {
    let at = gap.end();
    let arm = enclosing_arm(root, outer, gap.start());
    let bounds = arm.as_ref().map_or(outer, SyntaxNode::text_range);
    let inside = |range: TextRange| bounds.contains_range(range) && range != outer;
    let nodes = || {
        let exprs = body.source_map.expr_sources().filter_map(|(ptr, expr)| {
            Some((
                ptr.file_range(body_base),
                *body.scopes.expr_scopes.get(expr)?,
            ))
        });
        let stmts = body.source_map.stmt_sources().filter_map(|(ptr, stmt)| {
            Some((
                ptr.file_range(body_base),
                *body.scopes.stmt_scopes.get(stmt)?,
            ))
        });
        exprs.chain(stmts).filter(move |(range, _)| inside(*range))
    };
    // At a shared start, take the widest node and its outermost scope.
    let next = nodes()
        .filter(|(range, _)| range.start() >= gap.start())
        .min_by(|(a, x), (b, y)| {
            a.start()
                .cmp(&b.start())
                .then_with(|| b.len().cmp(&a.len()))
                .then_with(|| scope_order(body, *x, *y))
        });
    if let Some((range, scope)) = next {
        return scope_before(body, outer_scope, scope, range, at, body_base);
    }
    // Labels are lowered before the switch statements. A label constant
    // alone therefore cannot tell us which declarations reached this case.
    let carried = arm
        .as_ref()
        .filter(|node| node.kind() == SyntaxKind::SWITCH_CASE)
        .and_then(|case| carried_declarations(body, case, body_base));
    let declared = declaring_scopes(body);
    // The last node before it, the outermost of those ending together; a
    // binding counts as a node lowered in the scope that declares it.
    let bindings = body
        .source_map
        .binding_name_ranges_at(body_base)
        .filter_map(|(binding, range)| {
            Some((range, *declared.get(&binding)?)).filter(|(range, _)| inside(*range))
        });
    let last = nodes()
        .chain(bindings)
        .filter(|(range, scope)| {
            range.end() <= at && carried.is_none_or(|outer| body.scopes.encloses(outer, *scope))
        })
        .max_by(|(a, x), (b, y)| {
            (a.end(), a.len())
                .cmp(&(b.end(), b.len()))
                // The statement records the scope outside a completed block.
                .then_with(|| scope_order(body, *y, *x))
        });
    match last {
        Some((range, scope)) => {
            // A label can be all that has been typed. Its own pattern
            // scope already holds the names available after the label.
            if arm.is_some()
                && let Some(data) = body.scopes.get(scope)
                && data.kind == ScopeKind::Pattern
                && data
                    .bindings
                    .iter()
                    .any(|&id| body.source_map.binding_name_range_at(id, body_base) == Some(range))
            {
                return scope;
            }
            // A Kotlin destructuring declaration maps each component to a
            // separate Let. Its initializer ends last, in the preceding scope.
            let declaration = root
                .covering_element(range)
                .ancestors()
                .find(|n| {
                    matches!(
                        n.kind(),
                        SyntaxKind::KT_PROPERTY_DECL
                            | SyntaxKind::KT_DESTRUCTURING_DECL
                            | SyntaxKind::KT_FUN_DECL
                    )
                })
                .map(|n| n.text_range())
                .filter(|r| inside(*r) && r.end() <= at);
            let before = scope_before(body, outer_scope, scope, range, at, body_base);
            scope_after(body, before, range, declaration, body_base)
        }
        None => carried.unwrap_or(outer_scope),
    }
}

/// Lowering records each colon group's synthetic block after popping
/// patterns and carrying declarations forward (JLS 6.3 and 6.3.3). Several
/// labels can share that block. Only locals of earlier groups are in scope.
fn carried_declarations<'db>(
    body: &BodyWithSourceMap<'db>,
    case: &SyntaxNode,
    body_base: TextSize,
) -> Option<ScopeIdx<'db>> {
    let switch = case.parent()?.parent()?;
    let expr = body.source_map.expr_for_node(&switch, body_base)?;
    let Expr::Match { arms, .. } = &body.body.exprs[expr] else {
        return None;
    };
    arms.iter().rev().find_map(|arm| {
        let keyword = body.source_map.statement_keyword_at(&arm.body, body_base)?;
        if keyword.start() >= case.text_range().start() {
            return None;
        }
        let scope = *body.scopes.expr_scopes.get(&arm.body)?;
        let data = body.scopes.get(scope)?;
        (data.kind == ScopeKind::Declaration
            && data.bindings.iter().any(|&id| {
                body.source_map
                    .binding_name_range_at(id, body_base)
                    .is_some_and(|name| name.end() <= case.text_range().start())
            }))
        .then_some(scope)
    })
}

/// Lowering records some nodes inside the scopes they open. Walk back
/// only through those scopes, keeping earlier declarations in the block
/// (including an earlier declarator of the same Java statement).
fn scope_before<'db>(
    body: &BodyWithSourceMap<'db>,
    outer: ScopeIdx<'db>,
    mut scope: ScopeIdx<'db>,
    node: TextRange,
    at: TextSize,
    body_base: TextSize,
) -> ScopeIdx<'db> {
    while scope != outer
        && body.scopes.encloses(outer, scope)
        && let Some(data) = body.scopes.get(scope)
        && let Some(parent) = data.parent()
    {
        // A construct's scope ends with it, even if it has no named
        // bindings (an empty for initializer or a destructuring lambda).
        if matches!(
            data.kind,
            ScopeKind::For
                | ScopeKind::Lambda
                | ScopeKind::Catch
                | ScopeKind::TryResource
                | ScopeKind::When
        ) {
            scope = parent;
            continue;
        }
        let first = data
            .bindings
            .iter()
            .filter_map(|&id| body.source_map.binding_name_range_at(id, body_base))
            .min_by_key(|name| name.start());
        // An initializer may have its declarator's narrower scope even when
        // the cursor is still before that declarator's name (e.g. after the
        // comma of a Java declaration with several variables).
        if !first.is_some_and(|name| node.contains_range(name) || at <= name.start()) {
            break;
        }
        scope = parent;
    }
    scope
}

/// The scope in force after the node at `node`, lowered in `scope`: `scope`,
/// or the scope `node` opens for the rest of its block, a local's
/// declaration scope or a pattern's introduction, and then any such scope
/// it opens in turn, as `int a = 1, b = 2;` opens one per local.
fn scope_after<'db>(
    body: &BodyWithSourceMap<'db>,
    mut scope: ScopeIdx<'db>,
    node: TextRange,
    declaration: Option<TextRange>,
    body_base: TextSize,
) -> ScopeIdx<'db> {
    while let Some((opened, _)) = body.scopes.iter().find(|(_, data)| {
        if data.parent() != Some(scope) {
            return false;
        }
        let range = match data.kind {
            ScopeKind::Declaration => node,
            ScopeKind::Pattern if data.introduced_by.is_some() => node,
            ScopeKind::Block if let Some(range) = declaration => range,
            _ => return false,
        };
        data.bindings.iter().any(|&binding| {
            body.source_map
                .binding_name_range_at(binding, body_base)
                .is_some_and(|name| range.contains_range(name))
        })
    }) {
        scope = opened;
    }
    scope
}

/// The scope that declares each binding of `body`.
fn declaring_scopes<'db>(
    body: &BodyWithSourceMap<'db>,
) -> FxHashMap<vlie_hir_queries::BindingId<'db>, ScopeIdx<'db>> {
    let mut declared = FxHashMap::default();
    for (scope, data) in body.scopes.iter() {
        for &binding in &data.bindings {
            declared.entry(binding).or_insert(scope);
        }
    }
    declared
}
