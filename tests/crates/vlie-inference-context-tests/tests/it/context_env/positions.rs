// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where the expressions, statements and patterns of a body stand, and where a
//! diagnostic about each is reported.

use rowan::TextRange;
use vlie_hir_queries::{Expr, ExprId, PatId, body_base_offset};
use vlie_inference_context::InferenceContext;

use crate::support::{at, call_of, context, expr_where, java, kotlin, written};

/// The source of `range`, which is relative to the body.
fn text(ctx: &InferenceContext<'_>, range: TextRange) -> String {
    let file = ctx.db.lookup_file(ctx.file).expect("the file of the body");
    let range = range + body_base_offset(ctx.db, ctx.func);
    file.content(ctx.db)[range].trim().to_string()
}

/// The pattern that declares the local `name`.
fn pattern<'db>(ctx: &InferenceContext<'db>, name: &str) -> PatId<'db> {
    let body = &ctx.bwsm.body;
    let mut patterns = body.pats.iter();
    patterns
        .find_map(|(id, pat)| match pat {
            vlie_hir_queries::Pat::Bind { binding, .. } if body.bindings[*binding].name == name => {
                Some(id)
            }
            _ => None,
        })
        .expect("the pattern")
}

/// The calls a loop makes of its iterable, which the source doesn't write.
fn synthetic<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    let mut exprs = ctx.bwsm.body.exprs.iter();
    exprs
        .find_map(|(id, expr)| {
            (matches!(expr, Expr::ForEach { .. }) && ctx.expr_range(id).is_empty()).then_some(id)
        })
        .expect("a step of the loop")
}

const LOOP: &str = "class A { void f(A[] all) { for (A one : all) { one.f(all); } } }";

/// A body moves as a whole when the text before it changes, so its positions
/// are relative to it.
#[test]
fn a_position_is_relative_to_the_body() {
    let positions = ["fun e() {}", "fun e() { e(); e() }"].map(|before| {
        let (db, file) = kotlin(&format!("{before}\nfun f() {{ g(1) }}"));
        let ctx = context(&*db, file, 1);
        let call = at(&ctx, "g(1)");
        assert_eq!(text(&ctx, ctx.expr_range(call)), "g(1)");
        (
            ctx.expr_range(call),
            ctx.expr_position(call),
            ctx.expr_position(at(&ctx, "1")),
        )
    });
    assert_eq!(positions[0], positions[1]);
    let (range, position, argument) = positions[0];
    assert_eq!(position, Some(range.start()));
    assert!(argument > position);
}

/// An expression with no source stands nowhere. A diagnostic about it is
/// reported where the source asks for it.
#[test]
fn a_lowered_expression_has_no_range_but_a_place_to_report() {
    let (db, file) = java(LOOP);
    let ctx = context(&*db, file, 0);
    let step = synthetic(&ctx);
    assert_eq!(ctx.expr_range(step), TextRange::default());
    assert_eq!(ctx.expr_position(step), None);
    assert_eq!(text(&ctx, ctx.expr_diagnostic_range(step)), "all");
}

#[test]
fn a_pattern_stands_at_its_declarator() {
    let (db, file) = java("class A { void f() { final int x = 1; } }");
    let ctx = context(&*db, file, 0);
    let x = pattern(&ctx, "x");
    assert_eq!(text(&ctx, ctx.pat_range(x)), "x = 1");
    assert_eq!(ctx.pat_position(x), Some(ctx.pat_range(x).start()));
}

/// The patterns that lowering makes, such as the iterator of a loop, stand
/// nowhere.
#[test]
fn a_lowered_pattern_has_no_position() {
    let (db, file) = java(LOOP);
    let ctx = context(&*db, file, 0);
    let without_source: Vec<_> = ctx
        .bwsm
        .body
        .pats
        .iter()
        .map(|(id, _)| id)
        .filter(|&pat| ctx.pat_range(pat).is_empty())
        .collect();
    assert!(!without_source.is_empty());
    for pat in without_source {
        assert_eq!(ctx.pat_position(pat), None);
    }
}

/// Each written statement stands at its first token. One that lowering makes
/// stands nowhere.
#[test]
fn a_statement_stands_where_it_starts() {
    let (db, file) = java(LOOP);
    let ctx = context(&*db, file, 0);
    let mut written = 0;
    let mut lowered = 0;
    for (id, _) in ctx.bwsm.body.stmts.iter() {
        let source = ctx.bwsm.source_map.stmt_source(id).and_then(Option::as_ref);
        let position = ctx.stmt_position(id);
        assert_eq!(
            position,
            source.map(|source| source.range_in_body().start())
        );
        if source.is_some() {
            written += 1;
        } else {
            lowered += 1;
        }
    }
    assert!(
        written > 0 && lowered > 0,
        "{written} written, {lowered} lowered"
    );
}

/// A call around its argument encloses it, and not the other way around.
#[test]
fn an_expression_encloses_what_is_written_in_it() {
    let (db, file) = kotlin("fun f() { g(h(1)); i(2) }");
    let ctx = context(&*db, file, 0);
    for (outer, inner, encloses) in [
        ("g(h(1))", "h(1)", true),
        ("g(h(1))", "1", true),
        ("h(1)", "g(h(1))", false),
        ("g(h(1))", "g(h(1))", true),
        ("g(h(1))", "2", false),
    ] {
        let found = ctx.encloses(at(&ctx, outer), at(&ctx, inner));
        assert_eq!(found, encloses, "{inner} in {outer}");
    }
}

/// The access inside `a?.g()` stands where the whole safe call does.
#[test]
fn the_access_of_a_safe_call_stands_where_the_safe_call_does() {
    let (db, file) = kotlin("fun f(a: A?) { h(a?.g(1)) }");
    let ctx = context(&*db, file, 0);
    let (&inner, &outer) = ctx.safe_call_inner.iter().next().expect("the safe call");
    assert!(ctx.encloses(inner, outer) && ctx.encloses(outer, inner));
    assert!(ctx.encloses(at(&ctx, "h(a?.g(1))"), inner));
    assert!(ctx.encloses(inner, at(&ctx, "a")));
}

/// A step of a loop stands at the iterable.
#[test]
fn a_lowered_expression_stands_at_its_origin() {
    let (db, file) = java(LOOP);
    let ctx = context(&*db, file, 0);
    let step = synthetic(&ctx);
    let iterable = at(&ctx, "all");
    assert!(ctx.encloses(iterable, step));
    assert!(!ctx.encloses(at(&ctx, "one.f(all)"), step));
}

/// What lowering adds without any syntax behind it, such as the read of the
/// iterator of a loop, is written in nothing.
#[test]
fn an_expression_without_any_source_is_in_no_other() {
    let (db, file) = java(LOOP);
    let ctx = context(&*db, file, 0);
    let exprs = || ctx.bwsm.body.exprs.iter().map(|(id, _)| id);
    let nowhere: Vec<_> = exprs()
        .filter(|&expr| ctx.expr_diagnostic_range(expr).is_empty())
        .collect();
    assert!(!nowhere.is_empty());
    for inner in nowhere {
        assert!(exprs().all(|outer| !ctx.encloses(outer, inner)));
    }
}

/// javac reports an error about a selected member from the `.` on, with the
/// explicit type arguments (`TreeInfo.diagnosticPositionFor`).
#[test]
fn a_java_member_is_selected_from_its_dot() {
    let source = "class A { int x; <T> A f() { this.f().<String>f(); f(); return this.x; } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (expr, selection) in [
        ("this.f()", Some(".f")),
        ("this.f().<String>f()", Some(".<String>f")),
        ("f()", Some("f")),
        ("this.x", Some(".x")),
        ("this", None),
    ] {
        let range = ctx.member_selection_range(at(&ctx, expr));
        assert_eq!(
            range.map(|range| text(&ctx, range)).as_deref(),
            selection,
            "{expr}"
        );
    }
}

/// kotlinc reports an inaccessible declaration at its name, javac at the whole
/// expression.
#[test]
fn an_access_is_reported_as_its_compiler_does() {
    let (db, file) = kotlin("fun f(a: A) { a.g(1); 2 }");
    let ctx = context(&*db, file, 0);
    for (expr, name) in [("a.g(1)", "g"), ("2", "2")] {
        let expr = at(&ctx, expr);
        assert_eq!(text(&ctx, ctx.selected_name_range(expr)), name);
        assert_eq!(text(&ctx, ctx.access_range(expr)), name);
    }
    let (db, file) = java("class A { void f(A a) { a.f(a); } }");
    let ctx = context(&*db, file, 0);
    let call = at(&ctx, "a.f(a)");
    assert_eq!(text(&ctx, ctx.access_range(call)), "a.f(a)");
}

/// javac reports an inapplicable method from the selection through the
/// arguments. A creation has no selected name.
#[test]
fn an_invocation_is_reported_from_its_selection() {
    let source = "class A { A f(int x) { this.f(1).f(2); f(3); return new A(); } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (call, reported) in [
        ("this.f(1)", ".f(1)"),
        ("this.f(1).f(2)", ".f(2)"),
        ("f(3)", "f(3)"),
        ("new A()", "new A()"),
    ] {
        assert_eq!(
            text(&ctx, ctx.invocation_range(at(&ctx, call))),
            reported,
            "{call}"
        );
    }
}

/// javac reports an error about a creation at its `new`. The body of an
/// anonymous class is never part of it, and the outer instance of a qualified
/// creation is part of the whole expression only.
#[test]
fn a_creation_is_reported_without_its_class_body() {
    let source = "class A {
        void f(A a) { new A(1); a.new I(); new A(2) { void g() {} }; }
        class I {}
    }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (creation, whole, head) in [
        ("new A(1)", "new A(1)", "new A(1)"),
        ("a.new I()", "a.new I()", "new I()"),
        ("new A(2) { void g() {} }", "new A(2)", "new A(2)"),
    ] {
        let expr = at(&ctx, creation);
        assert_eq!(text(&ctx, ctx.creation_range(expr)), whole, "{creation}");
        assert_eq!(
            text(&ctx, ctx.creation_head_range(expr)),
            head,
            "{creation}"
        );
    }
}

/// An array creation and any other expression have no head of their own.
#[test]
fn what_creates_no_class_instance_is_reported_whole() {
    let (db, file) = java("class A { void f() { g(new int[1], 2); } }");
    let ctx = context(&*db, file, 0);
    for source in ["new int[1]", "2"] {
        let expr = at(&ctx, source);
        assert_eq!(text(&ctx, ctx.creation_range(expr)), source);
        assert_eq!(text(&ctx, ctx.creation_head_range(expr)), source);
    }
}

/// A creation the parser recovers without its arguments ends at its type.
#[test]
fn a_creation_without_arguments_ends_at_its_type() {
    let (db, file) = java("class A { void f() { A a = new A; } }");
    let ctx = context(&*db, file, 0);
    let creation = expr_where(&ctx, |expr| matches!(expr, Expr::New { .. }));
    assert_eq!(text(&ctx, ctx.creation_range(creation)), "new A");
    assert_eq!(text(&ctx, ctx.creation_head_range(creation)), "new");
}

/// An error about a local covers its declaration, from the first modifier or
/// the type through the declarator. A later declarator starts at the type too.
#[test]
fn a_local_is_reported_with_its_whole_declaration() {
    let source = "class A { void f(int p) { final int x = 1; var y = 2; int z, w; } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (name, header) in [
        ("x", "final int x = 1"),
        ("y", "var y = 2"),
        ("z", "int z"),
        ("w", "int z, w"),
        ("p", "int p"),
    ] {
        let range = ctx.local_header_range(pattern(&ctx, name));
        assert_eq!(text(&ctx, range), header, "{name}");
    }
}

/// The qualifier of a call, of a field access and of a method reference can be
/// the name of a type.
#[test]
fn a_qualifier_is_known_as_a_receiver() {
    let source = "class A { int x; void f(A a, A b, A c, A d) { a.f(d, d, d, d); g(b.x, c::f); } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (name, receiver) in [("a", true), ("b", true), ("c", true), ("d", false)] {
        assert_eq!(ctx.is_receiver(at(&ctx, name)), receiver, "{name}");
    }
    assert!(!ctx.is_receiver(call_of(&ctx, "g")));
}

/// JLS 14.11.1: the constant of a label stands where a pattern may. What the
/// case runs doesn't.
#[test]
fn the_constant_of_a_label_is_known() {
    let source = "class A { void f(int k) { switch (k) { case 1: g(2); break; case 3, 4: } } }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    for (source, constant) in [
        ("1", true),
        ("2", false),
        ("3", true),
        ("4", true),
        ("k", false),
    ] {
        assert_eq!(ctx.is_case_constant(at(&ctx, source)), constant, "{source}");
    }
}

/// The sites of a body are recorded once, with the syntax of its own language.
#[test]
fn the_sites_of_a_body_are_recorded_once() {
    let (db, file) = kotlin("fun f() { g { it } }");
    let ctx = context(&*db, file, 0);
    assert!(
        ctx.sites.get().is_none(),
        "a walk that asks for none records none"
    );
    let it = at(&ctx, "it");
    assert!(ctx.kotlin_sites().implicit_it.contains_key(&it));
    let recorded = ctx.sites.get().expect("the recorded sites").clone();
    assert!(std::sync::Arc::ptr_eq(ctx.sites(), &recorded));
    assert!(ctx.java_sites().creations.is_empty());

    let (db, file) = java("class A { void f() { new A(); } }");
    let ctx = context(&*db, file, 0);
    let creation = at(&ctx, "new A()");
    assert!(ctx.java_sites().creation(&creation).is_some());
    assert_eq!(written(&ctx, creation), "new A()");
}
