// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The locals, parameters and captured locals a scope lists.

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_name_completion::CompletionCandidateKind;
use vlie_name_resolution::{Namespace, ResolvedName, file_import_map};
use vlie_salsa::Language::{Java, Kotlin};
use vlie_salsa::TestDb;

use crate::common::{
    func_loc, here, innermost_block_scope, resolve_name_in_body, single, visible_here,
    visible_names_at,
};

/// The names visible at the last local of the first method of `source`.
fn visible_at_last_local(source: &str) -> Vec<String> {
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);
    visible_names_at(db.db(), func, scope, Namespace::Value, None)
        .iter()
        .map(|c| c.name.to_string())
        .collect()
}

#[test]
fn visible_names_follow_pattern_introduction() {
    // JLS 6.3.2.2: `s` is in scope after the `if` only when its then branch
    // can't complete normally.
    let abrupt = visible_at_last_local(
        "class A { void m(Object o) { if (!(o instanceof String s)) return; int k = 0; } }",
    );
    assert!(abrupt.iter().any(|n| n == "s"), "got {abrupt:?}");
    let normal = visible_at_last_local(
        "class A { void m(Object o) { if (!(o instanceof String s)) { o = null; } int k = 0; } }",
    );
    assert!(!normal.iter().any(|n| n == "s"), "got {normal:?}");
}

#[test]
fn visible_names_includes_locals_and_params() {
    let (mut db, sf) = TestDb::single_java("class A { void m(int x) { int y = 1; int z = 2; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    // Should include param x, locals y and z.
    assert!(
        names.contains(&"x"),
        "expected param x in visible names, got {names:?}"
    );
    assert!(
        names.contains(&"y"),
        "expected local y in visible names, got {names:?}"
    );
    assert!(
        names.contains(&"z"),
        "expected local z in visible names, got {names:?}"
    );
}

#[test]
fn visible_names_prefix_filter() {
    let (mut db, sf) = TestDb::single_java("class A { void m(int x, int y) { int xy = 1; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, Some("x"));
    let names: Vec<_> = result.iter().map(|c| c.name.as_str()).collect();
    assert!(
        names.contains(&"x"),
        "prefix 'x' should match x, got {names:?}"
    );
    assert!(
        names.contains(&"xy"),
        "prefix 'x' should match xy, got {names:?}"
    );
}

#[test]
fn visible_names_local_shadows_enclosing_member() {
    let (mut db, sf) = TestDb::single_java("class A { int alpha; void m() { int alpha = 2; } }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 1);
    let bws = function_body(db.db(), func);
    let scope = innermost_block_scope(&bws);

    let result = visible_names_at(db.db(), func, scope, Namespace::Value, None);
    // "alpha" should appear only once and its kind should be Local (Layer 1 wins over Layer 2/3).
    let alphas: Vec<_> = result.iter().filter(|c| c.name == "alpha").collect();
    assert_eq!(
        alphas.len(),
        1,
        "alpha should appear exactly once (deduplicated), got {alphas:?}"
    );
    assert!(
        matches!(alphas[0].kind, CompletionCandidateKind::Local(_)),
        "alpha should be local, not member"
    );
}

#[test]
fn visible_names_empty_for_empty_scope() {
    let (mut db, sf) = TestDb::single_java("class A { void m() {} }");
    db.seal_workspace();
    let func = func_loc(&db, sf, 0);
    let bws = function_body(db.db(), func);

    let result = visible_names_at(
        db.db(),
        func,
        bws.scopes.root,
        Namespace::Value,
        Some("nonexistent"),
    );
    assert!(
        result.is_empty(),
        "expected no candidates for prefix 'nonexistent'"
    );
}

#[test]
fn an_anonymous_class_method_sees_the_locals_it_captures() {
    // JLS 15.9.5: a method of an anonymous class sees the creating method's
    // locals in scope where the class is created, and no later one.
    let (mut db, sf) = TestDb::single_java(
        "interface R { void run(); }\nclass A { void f(int given) { int outer = 1; \
         R r = new R() { public void run() { int inner = 2; } }; int later = 3; } }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(1), 0);
    let run = vlie_hir_queries::inner_class_bodies(
        db.db(),
        creator,
        vlie_hir_queries::InnerClass::Anonymous(0),
    )
    .into_iter()
    .next()
    .expect("run");
    let bws = function_body(db.db(), run);
    let scope = innermost_block_scope(&bws);
    let visible = visible_names_at(db.db(), run, scope, Namespace::Value, None);
    let captured: Vec<_> = visible
        .iter()
        .filter(|c| {
            matches!(c.kind, CompletionCandidateKind::Captured { owner, .. } if owner == creator)
        })
        .map(|c| c.name.as_str())
        .collect();
    assert!(
        captured.contains(&"outer") && captured.contains(&"given"),
        "{visible:?}"
    );
    assert!(!captured.contains(&"later"), "{visible:?}");
    assert!(
        visible
            .iter()
            .any(|c| c.name == "inner" && matches!(c.kind, CompletionCandidateKind::Local(_))),
        "{visible:?}"
    );
}

#[test]
fn visible_names_follow_the_class_layer_before_captured_locals() {
    let (mut db, sf) = TestDb::single_java(
        "class Base { int inherited; } class A { void f(int own, int inherited) { \
         Base b = new Base() { int own; void run() { } }; } }",
    );
    db.seal_workspace();
    let creator = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(1), 0);
    let run = vlie_hir_queries::inner_class_bodies(
        db.db(),
        creator,
        vlie_hir_queries::InnerClass::Anonymous(0),
    )[0];
    let body = function_body(db.db(), run);
    let scope = body.scopes.root;
    let map = file_import_map(db.db(), sf);
    for name in ["own", "inherited"] {
        let lookup = resolve_name_in_body(db.db(), &map, run, &body, scope, name, Namespace::Value);
        let [
            ResolvedName::Member {
                owner,
                member_index,
            },
        ] = lookup.as_slice()
        else {
            panic!("{name}: {lookup:?}");
        };
        let visible = visible_names_at(db.db(), run, scope, Namespace::Value, Some(name));
        assert_eq!(visible.len(), 1, "{name}: {visible:?}");
        assert_eq!(
            visible[0].kind,
            CompletionCandidateKind::Member {
                owner: *owner,
                member_index: *member_index
            }
        );
    }
}

/// JLS 6.3, 6.4: what each place of a body has in scope, the nearest first.
#[test]
fn a_scope_lists_the_locals_declared_before_it() {
    for (case, language, source, expected) in [
        (
            "nothing of a later statement or an ended block",
            Java,
            "class A { void f(int p) { int a; { int b; } for (int c : x) {} here(); int d; } }",
            &["local a#0", "local p#0"][..],
        ),
        (
            "a loop's variable and its body's",
            Java,
            "class A { void f() { for (int i = 0; ; ) { int b; here(); } } }",
            &["local b#0", "local i#0"],
        ),
        (
            "a lambda's parameters ahead of the method's",
            Java,
            "class A { void f(int p) { Fn g = (x, y) -> { int z; here(); }; } }",
            &[
                "local z#0",
                "local y#0",
                "local x#0",
                "local g#0",
                "local p#0",
            ],
        ),
        (
            "a catch parameter",
            Java,
            "class A { void f() { try { int t; } catch (Exception e) { here(); } } }",
            &["local e#0"],
        ),
        (
            "a resource in the block and not in the catch",
            Java,
            "class A { void f() { try (R r = open()) { here(); } catch (Exception e) {} } }",
            &["local r#0"],
        ),
        (
            "a pattern of the condition",
            Java,
            "class A { void f(Object o) { if (o instanceof String s) { here(); } } }",
            &["local s#0", "local o#0"],
        ),
        (
            "the later of two Kotlin locals of a name",
            Kotlin,
            "class A { fun f(x: Int) { val x = 1; run { val x = 2; here() } } }",
            &["local x#2"],
        ),
        (
            "a Kotlin destructuring and loop variable",
            Kotlin,
            "class A { fun f(p: P) { for (i in p) { val (a, b) = p; here() } } }",
            &["local b#0", "local a#0", "local i#0", "local p#0"],
        ),
        (
            "a Kotlin local function",
            Kotlin,
            "class A { fun f() { fun g(q: Int) {}; here() } }",
            &["local g#0"],
        ),
    ] {
        let (db, sf) = single(language, source);
        let mut found = visible_here(&db, sf, Namespace::Value);
        found.retain(|name| name.starts_with("local"));
        assert_eq!(found, expected, "{case}");
        assert!(
            visible_here(&db, sf, Namespace::Type)
                .iter()
                .all(|name| name.starts_with("type ")),
            "{case}: a local is no type"
        );
    }
}

/// A switch no label of which shows that it is enhanced ends a pattern's
/// statement normally, unless the caller's facts say otherwise (JLS 14.22).
#[test]
fn the_callers_facts_decide_a_pattern_a_switch_introduces() {
    let source = "class A { void f(Object o, Kind k) { \
         if (!(o instanceof String s)) { switch (k) { case ONE -> { return; } } } here(); } } \
         sealed interface Kind permits E {} enum E implements Kind { ONE }";
    let (db, sf) = single(Java, source);
    let (func, scope) = here(&db, sf);
    for (enhanced, listed) in [(true, true), (false, false)] {
        let judge = move |_: vlie_hir_queries::ExprId<'_>| enhanced;
        let facts = vlie_name_resolution::SwitchFacts::new(func, &judge);
        let names = vlie_name_completion::visible_names_at(
            db.db(),
            func,
            scope,
            Namespace::Value,
            None,
            &facts,
        );
        assert_eq!(names.iter().any(|c| c.name == "s"), listed, "{enhanced}");
    }
}
