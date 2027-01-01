// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inline values (SPC-0284): the variables a debugger shows
//! beside the code while execution is stopped.
//!
//! The service names variables and evaluates nothing: the debugger looks
//! each name up in the stopped frame. A name is offered only for a local or
//! parameter visible at the stop, declared before it, and not shadowed
//! there by an inner one of the same name, because the debugger finds a
//! name in the frame and would show the inner variable's value for the
//! outer one's use.

mod bodies;

pub use bodies::executable_bodies;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_hir_queries::{BindingId, BodyWithSourceMap, DefKind, Expr, FunctionLoc, ScopeIdx};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, VlieDatabase};

/// One variable for the debugger to look up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineLookup {
    /// The name's range in the file.
    pub range: TextRange,
    /// The variable's name.
    pub name: SmolStr,
}

/// The variable lookups of `file` inside `range`, with execution stopped at
/// `stopped`, in offset order (REQ-9853).
pub fn inline_values(
    db: &VlieDatabase,
    file: SourceFile,
    range: TextRange,
    stopped: TextRange,
) -> Vec<InlineLookup> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let line = stop_line(file.content(db), stopped);
    let Some((func, scope, at_start)) = stopped_in(db, file, &root, line) else {
        return Vec::new();
    };
    let body = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let fim = vlie_name_resolution::file_import_map(db, file);
    let is_enhanced = |switch| {
        vlie_name_resolution::ResolutionFacts::switch_is_enhanced(
            &vlie_inference_bodies::InferredFacts,
            db,
            func,
            switch,
        )
    };
    let scopes = vlie_name_resolution::completion::scopes_in_force(db, &fim, func, &body, &is_enhanced);
    let mut visible = FxHashMap::default();
    for (_, data) in scopes.enclosing(scope) {
        for &binding in &data.bindings {
            if let Some(declared) = body.source_map.binding_name_range_at(binding, body_base)
                && declared.start() < at_start
            {
                visible
                    .entry(body.body.bindings[binding].name.clone())
                    .or_insert((func, binding, declared));
            }
        }
    }
    let inference = vlie_inference_bodies::inference(db, func);
    // A captured local belongs to its enclosing function's binding arena.
    // Only offer names the inner body actually captures.
    for &expr in body.source_map.expr_sources().map(|(_, id)| id) {
        let Some(DefKind::Local {
            body_owner,
            binding,
        }) = inference.path_resolutions.get(expr).map(|d| d.kind)
        else {
            continue;
        };
        if body_owner != func {
            let outer = vlie_hir_queries::function_body(db, body_owner);
            if let Some(declared) = outer
                .source_map
                .binding_name_range_at(binding, vlie_hir_queries::body_base_offset(db, body_owner))
                && declared.start() < at_start
            {
                visible
                    .entry(outer.body.bindings[binding].name.clone())
                    .or_insert((body_owner, binding, declared));
            }
        }
    }
    let visible: FxHashMap<(FunctionLoc<'_>, BindingId<'_>), _> = visible
        .into_iter()
        .map(|(name, (owner, binding, declared))| ((owner, binding), (name, declared)))
        .collect();
    let mut found = Vec::new();
    // A declaration is where the variable is first shown.
    for (name, declared) in visible.values() {
        let declared = *declared;
        if range.contains_range(declared) {
            found.push(InlineLookup {
                range: declared,
                name: name.clone(),
            });
        }
    }
    for (ptr, &expr) in body.source_map.expr_sources() {
        let Some(name_range) = identifier(&root, ptr.file_range(body_base)) else {
            continue;
        };
        if !range.contains_range(name_range) || name_range.start() >= line.end() {
            continue;
        }
        let resolved = inference.path_resolutions.get(expr);
        let Some(DefKind::Local {
            body_owner,
            binding,
        }) = resolved.map(|d| &d.kind)
        else {
            continue;
        };
        if let Some((name, _)) = visible.get(&(*body_owner, *binding)) {
            found.push(InlineLookup {
                range: name_range,
                name: name.clone(),
            });
        }
    }
    found.sort_by_key(|lookup| lookup.range.start());
    found.dedup();
    found
}

/// The line the stopped location ends on, without its line break: the line
/// a debugger stopped at, even when the location starts in the code above
/// it (REQ-1358). A location that ends just past a line break ends on the
/// line before it.
fn stop_line(text: &str, stopped: TextRange) -> TextRange {
    let len = text.len();
    let mut end = text.floor_char_boundary(usize::from(stopped.end()).min(len));
    if end > usize::from(stopped.start()) && text[..end].ends_with('\n') {
        end -= 1;
    }
    let start = text[..end].rfind('\n').map_or(0, |n| n + 1);
    let stop = text[end..].find('\n').map_or(len, |n| end + n);
    let size = |n: usize| TextSize::from(u32::try_from(n).unwrap_or(u32::MAX));
    TextRange::new(size(start), size(stop))
}

/// Prefer the innermost declaration before comparing statement starts.
/// The scope at a closing brace is the scope after the last statement of
/// that block, since the block expression itself predates its declarations.
fn stopped_in<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    line: TextRange,
) -> Option<(FunctionLoc<'db>, ScopeIdx<'db>, TextSize)> {
    let mut best = None;
    for func in executable_bodies(db, file, root, Some(line)) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let Some(main) = body.body.body_expr else {
            continue;
        };
        let Some(span) = body.source_map.expr_source(main).and_then(Option::as_ref) else {
            continue;
        };
        if span.file_range(body_base).intersect(line).is_none() {
            continue;
        }
        if let Some((scope, start)) = stop_scope(&body, root, line, body_base) {
            let key = (span.file_range(body_base).len(), start);
            if best.is_none_or(|(old, _, _)| key < old) {
                best = Some((key, func, scope));
            }
        }
    }
    best.map(|((_, start), func, scope)| (func, scope, start))
}

fn stop_scope<'db>(
    body: &BodyWithSourceMap<'db>,
    root: &SyntaxNode,
    line: TextRange,
    body_base: TextSize,
) -> Option<(ScopeIdx<'db>, TextSize)> {
    let map = &body.source_map;
    let scopes = &body.scopes;
    let expressions = map
        .expr_sources()
        .filter(|&(_, id)| !matches!(body.body.exprs[*id], Expr::Block { .. }))
        .map(|(ptr, id)| (ptr, scopes.expr_scopes.get(id).copied()));
    let statements = map
        .stmt_sources()
        .map(|(ptr, id)| (ptr, scopes.stmt_scopes.get(id).copied()));
    let first = statements
        .chain(expressions)
        .filter_map(|(ptr, scope)| {
            let start = identifier_start(root, ptr.file_range(body_base))?;
            line.contains_inclusive(start).then_some((
                start,
                std::cmp::Reverse(ptr.file_range(body_base).len()),
                scope?,
            ))
        })
        .min_by_key(|&(start, length, _)| (start, length));
    if let Some((start, _, scope)) = first {
        return Some((scope, start));
    }

    let at = identifier_start(root, line).unwrap_or(line.end());
    map.expr_sources()
        .filter_map(|(ptr, &expr)| {
            if !ptr.file_range(body_base).contains(at) {
                return None;
            }
            let Expr::Block { stmts, tail, .. } = &body.body.exprs[expr] else {
                return None;
            };
            let last = tail
                .filter(|id| {
                    map.expr_source(*id)
                        .and_then(Option::as_ref)
                        .is_some_and(|p| p.file_range(body_base).end() <= at)
                })
                .and_then(|id| scopes.expr_scopes.get(&id))
                .or_else(|| {
                    stmts.iter().rev().find_map(|id| {
                        let ptr = map.stmt_source(*id).and_then(Option::as_ref)?;
                        (ptr.file_range(body_base).end() <= at)
                            .then(|| scopes.stmt_scopes.get(id))
                            .flatten()
                    })
                })
                .or_else(|| scopes.expr_scopes.get(&expr))?;
            Some((ptr.file_range(body_base).len(), *last))
        })
        .min_by_key(|&(length, _)| length)
        .map(|(_, scope)| (scope, at))
}

/// The range of the identifier an expression at `range` is, when it is
/// one: a node's range starts at the trivia before it.
fn identifier(root: &SyntaxNode, range: TextRange) -> Option<TextRange> {
    let start = identifier_start(root, range)?;
    let token = vlie_parse_queries::positioning::token_at_offset(root, start).right_biased()?;
    (token.text_range().end() == range.end()).then(|| token.text_range())
}

/// Where the first token of the node at `range` starts, past the trivia a
/// node's range starts with.
pub fn identifier_start(root: &SyntaxNode, range: TextRange) -> Option<TextSize> {
    let mut token =
        vlie_parse_queries::positioning::token_at_offset(root, range.start()).right_biased()?;
    while token.kind().is_trivia() {
        token = token.next_token()?;
    }
    (token.text_range().start() < range.end()).then(|| token.text_range().start())
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// The lookups of `text`, stopped on the line holding `stop`, as each
    /// name and the line it's on.
    fn lookups(db: &TestDb, file: SourceFile, text: &str, stop: &str) -> Vec<(String, usize)> {
        let at = text.find(stop).unwrap();
        let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
        let line_end = text[at..].find('\n').map_or(text.len(), |n| at + n);
        let size = |n: usize| TextSize::from(n as u32);
        let stopped = TextRange::new(size(line_start), size(line_end));
        let all = TextRange::up_to(size(text.len()));
        inline_values(db.db(), file, all, stopped)
            .into_iter()
            .map(|lookup| {
                let line = text[..usize::from(lookup.range.start())]
                    .matches('\n')
                    .count();
                (lookup.name.to_string(), line)
            })
            .collect()
    }

    /// REQ-9853: the parameters and the locals declared before the stop
    /// are named where they're declared and used, and a local declared
    /// after it isn't, in Java.
    #[test]
    fn java_names_the_variables_in_scope_at_the_stop() {
        let text = "class A {\n  int f(int a) {\n    int b = a + 1;\n    int c = b * 2;\n    int d = c;\n    return d;\n  }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = lookups(&db, file, text, "int d");
        assert_eq!(
            found,
            [
                ("a".to_owned(), 1),
                ("b".to_owned(), 2),
                ("a".to_owned(), 2),
                ("c".to_owned(), 3),
                ("b".to_owned(), 3),
                // A use on the stopped line, which the stop reaches.
                ("c".to_owned(), 4),
            ]
        );
    }

    /// REQ-9853: an inner variable that shadows an outer one is the one
    /// named, and the outer one's uses aren't, in Kotlin.
    #[test]
    fn kotlin_names_the_inner_of_two_shadowing_variables() {
        let text = "fun f(x: Int): Int {\n    val y = x\n    run {\n        val x = 2\n        val z = x\n        return z\n    }\n}\nfun run(block: () -> Unit) {}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = lookups(&db, file, text, "return z");
        let names: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"z") && names.contains(&"y"), "{found:?}");
        // The parameter `x` on lines 0 and 1 is shadowed at the stop.
        assert!(
            !found.contains(&("x".to_owned(), 0)) && !found.contains(&("x".to_owned(), 1)),
            "{found:?}"
        );
        assert!(found.contains(&("x".to_owned(), 3)), "{found:?}");
    }

    /// RES-1078 F7: a parameter declared on the stop line is named, and a
    /// stop range that starts in the method above anchors at the line it
    /// ends on (REQ-1358).
    #[test]
    fn the_stop_anchors_at_its_end_line_and_names_bindings_declared_there() {
        let text = "class A {\n  int _height;\n  int g(int a) { return a; }\n  \
                    void setHeight(int h) { _height = h; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let on_line = lookups(&db, file, text, "void setHeight");
        assert_eq!(on_line, [("h".to_owned(), 3), ("h".to_owned(), 3)]);

        let size = |n: usize| TextSize::from(n as u32);
        let from = text.find("int g").unwrap();
        let to = text.find("h; }").unwrap() + 1;
        let all = TextRange::up_to(size(text.len()));
        let names: Vec<SmolStr> =
            inline_values(db.db(), file, all, TextRange::new(size(from), size(to)))
                .into_iter()
                .map(|lookup| lookup.name)
                .collect();
        assert_eq!(names, ["h", "h"]);
    }

    #[test]
    fn statement_and_closing_brace_stops_keep_the_current_scope() {
        let text = "class A { void f(int n) {\n int x = n;\n while(true) {\n int y;\n continue;\n break;\n }\n return;\n }\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for stop in ["int y", "continue;", "break;", "return;", "}\n}"] {
            let names = lookups(&db, file, text, stop);
            assert!(names.contains(&("x".into(), 1)), "{stop}: {names:?}");
            if matches!(stop, "return;" | "}\n}" | "int y") {
                assert!(!names.contains(&("y".into(), 3)), "{stop}: {names:?}");
            }
        }
    }

    #[test]
    fn an_inner_method_names_its_captures() {
        let text =
            "class A { void f(int x) {\n class B { int g(int y) {\n return x + y;\n } }\n } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let names = lookups(&db, file, text, "return");
        assert_eq!(
            names,
            [
                ("x".into(), 0),
                ("y".into(), 1),
                ("x".into(), 2),
                ("y".into(), 2)
            ]
        );
    }

    #[test]
    fn a_stop_outside_a_body_names_nothing() {
        let text = "class A {\n  int field;\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert!(lookups(&db, file, text, "int field").is_empty());
    }
}
