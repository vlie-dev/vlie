// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_hir_queries::*;

#[test]
fn class_init_body_lowers_properties_and_init_blocks() {
    // A primary-ctor param, two properties (one initialized, one assigned in an
    // init block), and an init block. The init body should carry the ctor param
    // as a param and lower the properties + init-block statements into one block.
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(
        "class C(val a: Int) {\n  val b: Int = a\n  var c: Int\n  init { c = a }\n}",
    );
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let result = function_body(db.db(), func);
    let body = &result.body;

    // Primary-constructor parameter `a` is a param binding.
    assert_eq!(body.params.len(), 1, "one primary-constructor parameter");

    // Property bindings `b` and `c` exist.
    let names: Vec<&str> = body.bindings.iter().map(|(_, b)| b.name.as_str()).collect();
    assert!(names.contains(&"a"), "ctor param `a` bound: {names:?}");
    assert!(names.contains(&"b"), "property `b` bound: {names:?}");
    assert!(names.contains(&"c"), "property `c` bound: {names:?}");

    // The body is a single block with at least three statements: two property
    // `let`s and the init-block assignment.
    let body_expr = body.body_expr.expect("init body present");
    let Expr::Block { stmts, .. } = &body.exprs[body_expr] else {
        panic!("init body must be a block");
    };
    assert!(
        stmts.len() >= 3,
        "block has property lets + init statement, got {}",
        stmts.len()
    );
    let arena_ok = validate_body(body);
    assert!(
        arena_ok.is_empty(),
        "init body arena-consistent: {arena_ok:?}"
    );
}

/// An `init` block is a block of its own in the class's initialization body
/// and records its `{`, which a report on the block's value names.
/// The properties a class initializes are found by name and by binding
/// whatever order they are declared in, and a local isn't one of them.
#[test]
fn class_init_properties_are_found_by_name() {
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(
        "class C {\n    val m = 1\n    val z = 2\n    val a = 3\n    \
         init { val local = m }\n}\n",
    );
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let lowered = function_body(db.db(), func);
    let body = &lowered.body;
    assert_eq!(body.properties.len(), 3);
    for name in ["a", "m", "z"] {
        let binding = body.property_named(name).expect(name);
        assert_eq!(body.bindings[binding].name, name);
        assert!(body.is_property(binding), "{name}");
    }
    for name in ["", "b", "local", "zz"] {
        assert_eq!(body.property_named(name), None, "{name}");
    }
    let (local, _) = body
        .bindings
        .iter()
        .find(|(_, binding)| binding.name == "local")
        .unwrap();
    assert!(!body.is_property(local));
}

#[test]
fn class_init_body_keeps_each_init_block_a_block() {
    let text = "class C {\n  init { 1 }\n  init { 2 }\n}";
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(text);
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let result = function_body(db.db(), func);
    let Some(Expr::Block { stmts, tail, .. }) =
        result.body.body_expr.map(|e| &result.body.exprs[e])
    else {
        panic!("a block");
    };
    assert!(tail.is_none());
    let braces: Vec<usize> = stmts
        .iter()
        .map(|stmt| {
            let Stmt::Expr(block) = &result.body.stmts[*stmt] else {
                panic!("an expression statement");
            };
            assert!(matches!(result.body.exprs[*block], Expr::Block { .. }));
            (*result
                .source_map
                .block_brace_in_body(block)
                .expect("the block brace")
                + body_base_offset(db.db(), func))
            .into()
        })
        .collect();
    let expected: Vec<usize> = text
        .match_indices("init {")
        .map(|(at, _)| at + "init ".len())
        .collect();
    assert_eq!(braces, expected);
}

/// Each accessor with a body is a body of its own, at any depth, and a
/// declaration's default values are part of the declaration's own body, each
/// beside the parameter it belongs to.
#[test]
fn kotlin_default_values_and_accessors_are_lowered() {
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(
        "fun f(p: Int = 1, q: Int = p, r: Int) {}\nfun none(p: Int) {}\n\
         class C {\n  constructor(b: Int, c: Int = b)\n  \
         class N { var x: Int\n    get() = 3\n    set(v) { v } }\n}\n",
    );
    db.seal_workspace();
    let mut accessors = Vec::new();
    let mut defaults = Vec::new();
    for func in file_functions(db.db(), sf) {
        let body = &function_body(db.db(), func).body;
        assert!(validate_body(body).is_empty());
        let named = |pat: PatId<'_>| match &body.pats[pat] {
            Pat::Bind { binding, .. } => body.bindings[*binding].name.clone(),
            _ => SmolStr::default(),
        };
        if let BodyOwner::Accessor { setter, .. } = func.owner(db.db()) {
            let params: Vec<SmolStr> = body.params.iter().map(|&pat| named(pat)).collect();
            accessors.push((setter, params));
        }
        defaults.extend(body.param_defaults.iter().map(|&(pat, _)| named(pat)));
    }
    assert_eq!(accessors, [(false, vec![]), (true, vec!["v".into()])]);
    assert_eq!(defaults, ["p", "q", "c"]);
}

/// An accessor's own names are in scope in that accessor alone: the getter
/// of a property whose setter's parameter is `value` reads another `value`.
#[test]
fn a_setter_parameter_is_out_of_scope_in_the_getter() {
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(
        "class C { var x: Int\n  get() = value\n  set(value) { value } }",
    );
    db.seal_workspace();
    let bound: Vec<bool> = file_functions(db.db(), sf)
        .into_iter()
        .flat_map(|accessor| {
            let body = function_body(db.db(), accessor);
            body.body
                .exprs
                .iter()
                .filter(|(_, expr)| matches!(expr, Expr::Path(_)))
                .map(|(id, _)| {
                    let scope = body.scopes.expr_scopes[&id];
                    body.scopes.bindings_named(scope, "value").next().is_some()
                })
                .collect::<Vec<bool>>()
        })
        .collect();
    assert_eq!(bound, [false, true]);
}

/// `is T`, `!is T`, `in c` and `!in c` conditions of a `when` keep their
/// negation, and an `in` condition tests the subject.
#[test]
fn when_conditions_keep_their_negation_and_subject() {
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(
        "fun f(x: Any, c: List<Any>) = when (x) { is Int -> 1\n !is Long -> 2\n \
         in c -> 3\n !in c -> 4\n else -> 5 }",
    );
    db.seal_workspace();
    let func = file_functions(db.db(), sf)[0];
    let result = function_body(db.db(), func);
    let body = &result.body;
    let (scrutinee, arms) = body
        .exprs
        .iter()
        .find_map(|(_, expr)| match expr {
            Expr::Match {
                scrutinee, arms, ..
            } => Some((*scrutinee, arms)),
            _ => None,
        })
        .expect("a match");
    let conditions: Vec<Option<(bool, bool)>> = arms
        .iter()
        .map(|arm| match &body.pats[arm.pat] {
            Pat::TypeTest { negated, .. } => Some((false, *negated)),
            Pat::Literal(condition) => match &body.exprs[*condition] {
                Expr::WhenIn {
                    subject, negated, ..
                } => {
                    assert_eq!(*subject, scrutinee);
                    Some((true, *negated))
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(
        conditions,
        [
            Some((false, false)),
            Some((false, true)),
            Some((true, false)),
            Some((true, true)),
            None
        ]
    );
}

/// `+a` calls `unaryPlus`, so it stays an operator, and a function written
/// in a body keeps the return type it declares.
#[test]
fn kotlin_unary_plus_and_local_return_types_are_kept() {
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(
        "fun f(a: Int) {\n  +a\n  fun g(): Int = 1\n  fun h() = 1\n  val k = fun(): Long { return 1 }\n}",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0);
    let body = &function_body(db.db(), func).body;
    assert!(body.exprs.iter().any(|(_, e)| matches!(
        e,
        Expr::UnaryOp {
            op: UnaryOp::Plus,
            ..
        }
    )));
    let stated: Vec<bool> = body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Lambda { return_type, .. } => Some(return_type.is_some()),
            _ => None,
        })
        .collect();
    assert_eq!(stated, [true, false, true]);
}

#[test]
fn class_init_body_empty_class_has_empty_block() {
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin("class C");
    db.seal_workspace();
    let func = FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0));
    let result = function_body(db.db(), func);
    // No class body → no body_expr (fallback), and no params.
    assert!(result.body.params.is_empty());
}

/// A class's initialization body and its first member's body are two
/// addresses and two bodies, so a scope of one never indexes the other's
/// scope tree (REQ-9107).
#[test]
fn class_init_and_first_member_are_distinct_bodies() {
    let (mut db, sf) = vlie_salsa::TestDb::single_kotlin(
        "class C(a: Int) {\n  fun m() { val z = 1 }\n  val b: Int = a\n}",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let tree = vlie_item_tree::queries::item_tree(db.db(), sf);
    let Some(vlie_item_tree::Item::Class(class)) = tree.items.first() else {
        panic!("one class");
    };
    let method = class
        .members
        .iter()
        .position(|m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "m"))
        .expect("method `m`");
    let init = FunctionLoc::class_init(db.db(), file, ItemLoc::top_level(0));
    let member = FunctionLoc::of_member(db.db(), file, ItemLoc::top_level(0), method as u32);
    assert_ne!(init, member);
    assert_eq!(init.owner(db.db()), BodyOwner::ClassInit);
    assert_eq!(init.member(db.db()), None);
    let names = |func| -> Vec<SmolStr> {
        function_body(db.db(), func)
            .body
            .bindings
            .iter()
            .map(|(_, b)| b.name.clone())
            .collect()
    };
    assert_eq!(names(init), ["a", "b"]);
    assert_eq!(names(member), ["z"]);
}

#[test]
fn top_level_function_body_is_independent_of_primary_constructor_property_order() {
    let mut fixture = vlie_salsa::TestDb::new();
    let class = "class C(val p: Int)";
    let function = "fun f(n: Int): Int { val x = n + 1; return x }";
    let (after, _) = fixture.add_kotlin(&format!("{class}\n{function}"));
    let (before, _) = fixture.add_kotlin(&format!("{function}\n{class}"));
    fixture.seal_workspace();
    let db = fixture.db();
    let lowered = |file| {
        let tree = vlie_item_tree::queries::item_tree(db, file);
        let func = file_functions(db, file)
            .into_iter()
            .find(|f| {
                f.function_item(db, tree)
                    .is_some_and(|item| item.name.as_str() == "f")
            })
            .expect("top-level function");
        function_body(db, func)
    };
    let body_after = lowered(after);
    let body_before = lowered(before);
    assert!(body_after.body.body_expr.is_some());
    assert_eq!(
        body_after
            .body
            .bindings
            .iter()
            .map(|(_, binding)| binding.name.as_str())
            .collect::<Vec<_>>(),
        ["n", "x"]
    );
    assert!(validate_body(&body_after.body).is_empty());
    assert!(body_after.body == body_before.body);
    assert!(body_after.scopes == body_before.scopes);
}
