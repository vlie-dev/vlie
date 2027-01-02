// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the walk over a Java body's statements reports (JLS 14.22): the
//! statements it reaches and doesn't, the `switch` groups and `finally`
//! blocks javac warns about, the walks of lambda and `switch` expression
//! bodies, and the pattern variables a statement introduces after it
//! (JLS 6.3.2).

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{
    BodyWithSourceMap, Expr, ExprId, FunctionLoc, Stmt, StmtId, body_base_offset, function_body,
};
use vlie_name_resolution::completion::{
    BodyReachability, block_ends_alive, body_ends_alive, body_walks, can_complete_normally,
    local_named_in_force, scopes_in_force, selector_type_is_enhanced,
};
use vlie_name_resolution::file_import_map;
use vlie_salsa::{FqName, TestDb, TypeId, VlieDatabase};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use crate::constant_probe::{class, java_db, method};

/// A class with `body` as the block of its method `m`.
fn db_of(body: &str) -> TestDb {
    java_db(&[
        &format!(
            "class C {{
    static final boolean YES = true;
    boolean x;
    int n;
    Object o;
    int m() {{ {body} }}
}}"
        ),
        "package java.lang; public class RuntimeException {}",
        "package java.lang; public interface Runnable { void run(); }",
    ])
}

/// The text of `range`, which counts from the start of the body of `func`.
fn text(db: &VlieDatabase, func: FunctionLoc<'_>, ptr: &vlie_hir_queries::CstPtr) -> String {
    let source = db.lookup_file(func.file(db)).unwrap();
    let range = ptr.range_in_body() + body_base_offset(db, func);
    source.content(db)[usize::from(range.start())..usize::from(range.end())]
        .trim_start()
        .to_owned()
}

/// The statements as they are written. One that lowering adds around an
/// expression has the source of that expression.
fn statements<'db>(
    db: &VlieDatabase,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    statements: &[StmtId<'db>],
) -> Vec<String> {
    statements
        .iter()
        .map(|&stmt| {
            let map = &body.source_map;
            let own = map.stmt_source(stmt).and_then(|ptr| ptr.as_ref());
            let ptr = own.or_else(|| match &body.body.stmts[stmt] {
                Stmt::Expr(expr) => map.expr_source(*expr).and_then(|ptr| ptr.as_ref()),
                Stmt::Let { .. } => None,
            });
            text(db, func, ptr.expect("a source"))
        })
        .collect()
}

/// The statements each block of `blocks` holds.
fn blocks<'db>(
    db: &VlieDatabase,
    func: FunctionLoc<'db>,
    body: &BodyWithSourceMap<'db>,
    blocks: &[ExprId<'db>],
) -> Vec<String> {
    blocks
        .iter()
        .map(|&block| {
            let Expr::Block { stmts, .. } = &body.body.exprs[block] else {
                panic!("a block");
            };
            statements(db, func, body, stmts).join(" ")
        })
        .collect()
}

/// Reads `part` of the walk over the block of a method that is `source`.
fn of_walk<R>(
    source: &str,
    part: impl for<'db> Fn(
        &'db VlieDatabase,
        FunctionLoc<'db>,
        &BodyWithSourceMap<'db>,
        &BodyReachability<'db>,
    ) -> R,
) -> R {
    let db = db_of(source);
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
    let walks = body_walks(db, &fim, func, &body, &FxHashSet::default());
    part(db, func, &body, &walks.body)
}

/// Each run of unreachable statements has its first one reported, and javac
/// takes what follows a reported statement as reachable, so a jump in dead
/// code makes javac report again (`Flow.AliveAnalyzer.scanStat`).
#[test]
fn javac_reports_the_first_statement_of_each_dead_run() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        ("return 1;", &[], &[]),
        ("return 1; n = 1;", &["n = 1;"], &["n = 1;"]),
        ("return 1; n = 1; n = 2;", &["n = 1;"], &["n = 1;"]),
        (
            "return 1; return 2; n = 1;",
            &["return 2;"],
            &["return 2;", "n = 1;"],
        ),
        ("while (true) { n = 1; } n = 2;", &["n = 2;"], &["n = 2;"]),
        (
            "while (false) { n = 1; } return 1;",
            &["{ n = 1; }"],
            &["{ n = 1; }"],
        ),
        ("for (; false; ) n = 1; return 1;", &["n = 1"], &["n = 1"]),
        ("if (false) { n = 1; } return 1;", &[], &[]),
        ("do { n = 1; } while (false); return 1;", &[], &[]),
        ("{ return 1; } n = 1;", &["n = 1;"], &["n = 1;"]),
        (
            "while (x) { continue; n = 1; } return 1;",
            &["n = 1;"],
            &["n = 1;"],
        ),
        (
            "try { return 1; n = 1; } finally { n = 2; } ",
            &["n = 1;"],
            &["n = 1;"],
        ),
        (
            "switch (n) { case 1: return 1; n = 1; default: n = 2; } return 1;",
            &["n = 1;"],
            &["n = 1;"],
        ),
    ];
    for (source, unreachable, reported) in cases {
        let found = of_walk(source, |db, func, body, walk| {
            (
                statements(db, func, body, &walk.unreachable),
                statements(db, func, body, &walk.reported_unreachable),
            )
        });
        assert_eq!(found.0, *unreachable, "{source}");
        assert_eq!(found.1, *reported, "{source}: javac");
    }
}

/// The reachable statements come in the order control meets them, and no
/// unreachable one is among them.
#[test]
fn reachable_statements_come_in_order() {
    for (source, expected) in [
        ("n = 1; n = 2;", &["n = 1;", "n = 2;"][..]),
        (
            "if (x) { n = 1; } else { n = 2; } n = 3;",
            &[
                "if (x) { n = 1; } else { n = 2; }",
                "n = 1;",
                "n = 2;",
                "n = 3;",
            ],
        ),
        ("return 1; n = 1;", &["return 1;"]),
        ("", &[]),
    ] {
        let found = of_walk(source, |db, func, body, walk| {
            statements(db, func, body, &walk.reachable)
        });
        assert_eq!(found, expected, "{source}");
    }
}

/// A group of a colon-form `switch` falls through into the next where it can
/// complete normally, and javac warns where it holds statements. An arrow
/// never falls through (JLS 14.11.3).
#[test]
fn a_group_falls_into_the_next_when_it_completes_normally() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        (
            "switch (n) { case 1: n = 1; case 2: n = 2; default: n = 3; }",
            &["n = 2;", "n = 3;"],
            &["n = 1;", "n = 2;"],
        ),
        (
            "switch (n) { case 1: n = 1; break; case 2: n = 2; }",
            &[],
            &[],
        ),
        (
            "switch (n) { case 1: case 2: n = 2; break; default: n = 3; }",
            &[],
            &[],
        ),
        (
            "switch (n) { case 1: if (x) break; case 2: n = 2; }",
            &["n = 2;"],
            &["if (x) break;"],
        ),
        ("switch (n) { case 1: return 1; default: n = 2; }", &[], &[]),
        (
            "switch (n) { case 1 -> n = 1; case 2 -> n = 2; default -> n = 3; }",
            &[],
            &[],
        ),
        (
            "return 1; switch (n) { case 1: n = 1; default: n = 2; }",
            &["n = 2;"],
            &["n = 1;"],
        ),
    ];
    for (source, entered, completing) in cases {
        let found = of_walk(source, |db, func, body, walk| {
            (
                blocks(db, func, body, &walk.fall_throughs),
                blocks(db, func, body, &walk.completing_groups),
            )
        });
        assert_eq!(found.0, *entered, "{source}: entered");
        assert_eq!(found.1, *completing, "{source}: completing");
    }
}

/// javac warns for each `finally` block that cannot complete normally, in
/// unreachable code too.
#[test]
fn a_finally_that_cannot_complete_is_reported() {
    for (source, expected) in [
        ("try { n = 1; } finally { return 1; }", &["return 1;"][..]),
        ("try { n = 1; } finally { n = 2; } return 1;", &[]),
        ("try { n = 1; } finally { if (x) return 1; } return 1;", &[]),
        (
            "return 1; try { n = 1; } finally { return 2; }",
            &["return 2;"],
        ),
        (
            "try { try { } finally { throw new RuntimeException(); } } finally { while (true) { } }",
            &["throw new RuntimeException();", "while (true) { }"],
        ),
    ] {
        let found = of_walk(source, |db, func, body, walk| {
            blocks(db, func, body, &walk.abrupt_finallies)
        });
        assert_eq!(found, expected, "{source}");
    }
}

/// The body of a lambda and each arm of a `switch` expression are walks of
/// their own, which the walk over the method's statements doesn't enter.
#[test]
fn a_lambda_and_a_switch_arm_have_their_own_walks() {
    let source = "
        Runnable dead = () -> { return; n = 1; };
        Runnable open = () -> { n = 2; };
        Runnable expression = () -> run();
        n = switch (n) { case 1 -> { yield 1; } case 2 -> { n = 3; } default -> 4; };
        return 1;";
    let db = db_of(source);
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
    let walks = body_walks(db, &fim, func, &body, &FxHashSet::default());
    assert!(!walks.body.can_complete_normally);
    assert!(walks.body.unreachable.is_empty());
    let found: Vec<_> = walks
        .roots
        .iter()
        .map(|(root, walk)| {
            let ptr = body.source_map.expr_source(*root).unwrap();
            (
                text(db, func, ptr.as_ref().unwrap()),
                walk.can_complete_normally,
                statements(db, func, &body, &walk.unreachable),
            )
        })
        .collect();
    let mut expected = vec![
        (
            "{ return; n = 1; }".to_owned(),
            false,
            vec!["n = 1;".to_owned()],
        ),
        ("{ n = 2; }".to_owned(), true, vec![]),
        ("run()".to_owned(), true, vec![]),
        ("{ yield 1; }".to_owned(), false, vec![]),
        ("{ n = 3; }".to_owned(), true, vec![]),
        ("4".to_owned(), true, vec![]),
    ];
    let mut sorted = found;
    sorted.sort();
    expected.sort();
    assert_eq!(sorted, expected);

    let all: Vec<_> = walks.all().collect();
    assert_eq!(all.len(), walks.roots.len() + 1);
    assert_eq!(all[0], &walks.body);
    for (root, walk) in &walks.roots {
        assert_eq!(walks.of_root(*root), Some(walk));
    }
    assert_eq!(walks.of_root(body.body.body_expr.unwrap()), None);
}

/// A method with no block completes normally and reaches no statement.
#[test]
fn a_body_with_no_block_completes() {
    let db = java_db(&["abstract class C { abstract int m(); }"]);
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    assert_eq!(body.body.body_expr, None);
    let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
    let none = FxHashSet::default();
    let walks = body_walks(db, &fim, func, &body, &none);
    assert!(walks.body.can_complete_normally);
    assert!(walks.body.reaches_end);
    assert!(walks.body.reachable.is_empty());
    assert!(walks.roots.is_empty());
    assert!(body_ends_alive(db, &fim, func, &body, &none));
}

/// javac judges a block's end by a liveness that an unreachable statement,
/// once reported, revives. The strict one stays dead.
#[test]
fn a_block_ends_alive_again_after_a_reported_statement() {
    for (source, completes, alive) in [
        ("n = 1;", true, true),
        ("return 1;", false, false),
        ("return 1; n = 1;", false, true),
        ("return 1; n = 1; return 2;", false, false),
        ("while (true) { }", false, false),
        ("while (true) { break; }", true, true),
        ("while (YES) { n = 1; }", false, false),
    ] {
        let db = db_of(source);
        let db = db.db();
        let func = method(db, "C", "m");
        let body = function_body(db, func);
        let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
        let root = body.body.body_expr.unwrap();
        let none = FxHashSet::default();
        assert_eq!(
            can_complete_normally(db, &fim, func, &body, root),
            completes,
            "{source}"
        );
        assert_eq!(
            body_ends_alive(db, &fim, func, &body, &none),
            alive,
            "{source}: javac"
        );
        assert_eq!(
            block_ends_alive(db, &fim, func, &body, root, &|_| false),
            alive,
            "{source}: javac, as a block"
        );
    }
}

/// A `switch` statement that no label shows to be enhanced completes normally
/// by matching none, unless the caller knows its selector's type makes it
/// enhanced and so exhaustive (JLS 14.11.2).
#[test]
fn an_enhanced_switch_completes_only_through_its_arms() {
    let source = "switch (o) { case E.A -> { return 1; } }";
    let db = db_of(source);
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
    let switch = body
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Match { .. }))
        .unwrap()
        .0;
    for (exhaustive, completes) in [
        (FxHashSet::default(), true),
        (FxHashSet::from_iter([switch]), false),
    ] {
        let walks = body_walks(db, &fim, func, &body, &exhaustive);
        assert_eq!(walks.body.can_complete_normally, completes);
        assert_eq!(
            body_ends_alive(db, &fim, func, &body, &exhaustive),
            completes
        );
    }
}

/// The selector types of a `switch` statement that don't make it enhanced are
/// `char`, `byte`, `short`, `int`, their boxes, `String` and enums
/// (JLS 14.11.2), and a type nothing declares isn't known to.
#[test]
fn a_selector_type_is_enhanced_unless_it_is_an_old_one() {
    let boxes = ["Character", "Byte", "Short", "Long", "Boolean"]
        .map(|name| format!("package java.lang; public final class {name} {{}}"));
    let mut sources: Vec<&str> = boxes.iter().map(String::as_str).collect();
    sources.push("package p; enum E { A } interface I {} record R() {} class Integer {}");
    let db = java_db(&sources);
    let db = db.db();
    let object = class(db, "java.lang/Object");
    let missing = TypeId::new(
        db,
        object.origin(db),
        FqName::new("p".into(), Box::new(["Missing".into()])),
    );
    let declared = |id| {
        Type::new(
            db,
            TypeKind::Applied {
                base: id,
                args: Default::default(),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let primitive = |p| Type::new(db, TypeKind::Primitive(p), Nullability::NotNull);
    let view = ClassViewKey::POOL;
    use PrimitiveType as P;
    for (p, enhanced) in [
        (P::Char, false),
        (P::Byte, false),
        (P::Short, false),
        (P::Int, false),
        (P::Long, true),
        (P::Float, true),
        (P::Double, true),
        (P::Boolean, true),
    ] {
        assert_eq!(
            selector_type_is_enhanced(db, view, primitive(p)),
            enhanced,
            "{p:?}"
        );
    }
    for (name, enhanced) in [
        ("java.lang/Character", false),
        ("java.lang/Byte", false),
        ("java.lang/Short", false),
        ("java.lang/Integer", false),
        ("java.lang/String", false),
        ("java.lang/Long", true),
        ("java.lang/Boolean", true),
        ("java.lang/Object", true),
        ("p/E", false),
        ("p/I", true),
        ("p/R", true),
        ("p/Integer", true),
    ] {
        let ty = declared(class(db, name));
        assert_eq!(selector_type_is_enhanced(db, view, ty), enhanced, "{name}");
    }
    assert!(!selector_type_is_enhanced(db, view, declared(missing)));
}

/// Whether the variable `s` is in scope in the last statement of `source`,
/// as the two readers of the scope tree find it.
fn in_force(source: &str, enhanced: bool) -> bool {
    let db = db_of(&format!("{source} use(s);"));
    let db = db.db();
    let func = method(db, "C", "m");
    let body = function_body(db, func);
    let fim = file_import_map(db, db.lookup_file(func.file(db)).unwrap());
    let Expr::Block { stmts, .. } = &body.body.exprs[body.body.body_expr.unwrap()] else {
        panic!("a block");
    };
    let Stmt::Expr(call) = &body.body.stmts[*stmts.last().unwrap()] else {
        panic!("a call");
    };
    let scope = body.scopes.expr_scopes[call];
    let is_enhanced = |_| enhanced;
    let found = local_named_in_force(db, &fim, func, &body, scope, "s", &is_enhanced);
    let scopes = scopes_in_force(db, &fim, func, &body, &is_enhanced);
    let kept = scopes.variables_named(scope, "s").next();
    assert_eq!(found, kept.map(|(_, binding)| binding), "{source}");
    found.is_some()
}

/// An `if` introduces the variables its condition binds where the branch that
/// doesn't bind them can't complete normally, and the other one can
/// (JLS 6.3.2.2).
#[test]
fn an_if_introduces_its_pattern_variables_past_an_abrupt_branch() {
    for (source, expected) in [
        ("if (!(o instanceof String s)) return 1;", true),
        ("if (!(o instanceof String s)) n = 1;", false),
        (
            "if (!(o instanceof String s)) { return 1; } else { n = 1; }",
            true,
        ),
        (
            "if (!(o instanceof String s)) { n = 1; } else { n = 1; }",
            false,
        ),
        (
            "if (!(o instanceof String s)) return 1; else return 2;",
            false,
        ),
        ("if (o instanceof String s) n = 1; else return 1;", true),
        ("if (o instanceof String s) return 1; else return 1;", false),
        ("if (o instanceof String s) n = 1;", false),
        ("if (o instanceof String s) return 1;", false),
        ("if (!(o instanceof String s)) { while (true) { } }", true),
        ("if (!(o instanceof String s)) { while (YES) { } }", true),
        ("if (!(o instanceof String s)) { while (x) { } }", false),
        (
            "if (!(o instanceof String s)) { while (true) { break; } }",
            false,
        ),
        (
            "if (!(o instanceof String s)) { try { return 1; } finally { n = 1; } }",
            true,
        ),
        (
            "if (!(o instanceof String s)) { try { n = 1; } finally { return 1; } }",
            true,
        ),
        (
            "if (!(o instanceof String s)) { switch (n) { default: return 1; } }",
            true,
        ),
        (
            "if (!(o instanceof String s)) { switch (n) { case 1: return 1; } }",
            false,
        ),
        ("{ if (!(o instanceof String s)) return 1; }", false),
    ] {
        assert_eq!(in_force(source, false), expected, "{source}");
    }
}

/// A loop introduces the variables bound when its condition is false, unless
/// it is the target of a reachable `break` (JLS 6.3.2.3 to 6.3.2.5), also of
/// one that a `finally` keeps from leaving it.
#[test]
fn a_loop_introduces_its_pattern_variables_unless_a_break_targets_it() {
    for (source, expected) in [
        ("while (!(o instanceof String s)) { n = 1; }", true),
        ("while (!(o instanceof String s)) { break; }", false),
        ("while (!(o instanceof String s)) { if (x) break; }", false),
        (
            "while (!(o instanceof String s)) { while (x) break; }",
            true,
        ),
        (
            "while (!(o instanceof String s)) { switch (n) { case 1: break; } }",
            true,
        ),
        ("while (!(o instanceof String s)) { M: { break M; } }", true),
        (
            "while (!(o instanceof String s)) { Runnable r = () -> { while (x) break; }; }",
            true,
        ),
        ("while (!(o instanceof String s)) { return 1; }", true),
        (
            "while (!(o instanceof String s)) { try { break; } finally { return 1; } }",
            false,
        ),
        (
            "while (!(o instanceof String s)) { try { return 1; } finally { break; } }",
            false,
        ),
        ("while (o instanceof String s) { n = 1; }", false),
        ("do { n = 1; } while (!(o instanceof String s));", true),
        (
            "do { if (x) break; } while (!(o instanceof String s));",
            false,
        ),
        ("for (; !(o instanceof String s); ) n = 1;", true),
        (
            "for (; !(o instanceof String s); ) { if (x) break; }",
            false,
        ),
    ] {
        assert_eq!(in_force(source, false), expected, "{source}");
    }
}

/// A labeled statement introduces what its statement does, unless a reachable
/// `break` names the label (JLS 6.3.2.7).
#[test]
fn a_break_to_a_label_keeps_pattern_variables_in() {
    for (source, expected) in [
        ("L: while (!(o instanceof String s)) { n = 1; }", true),
        ("L: while (!(o instanceof String s)) { break L; }", false),
        ("L: while (!(o instanceof String s)) { continue L; }", true),
        (
            "L: while (!(o instanceof String s)) { while (x) { break L; } }",
            false,
        ),
        ("L: M: while (!(o instanceof String s)) { break L; }", false),
        ("L: if (!(o instanceof String s)) return 1;", true),
        (
            "L: if (!(o instanceof String s)) { if (x) break L; return 1; }",
            false,
        ),
        (
            "L: while (!(o instanceof String s)) { try { break L; } finally { return 1; } }",
            false,
        ),
    ] {
        assert_eq!(in_force(source, false), expected, "{source}");
    }
}

/// Where the abrupt branch is a `switch` whose labels don't show it to be
/// enhanced, the selector's type decides (JLS 14.11.2).
#[test]
fn an_enhanced_switch_can_make_the_abrupt_branch() {
    let source = "if (!(o instanceof String s)) { switch (o) { case E.A -> { return 1; } } }";
    assert!(!in_force(source, false));
    assert!(in_force(source, true));
}
