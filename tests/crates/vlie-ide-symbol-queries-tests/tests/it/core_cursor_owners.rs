// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::TextSize;
use vlie_core::Language;
use vlie_hir_queries::Expr;
use vlie_ide_symbol_queries::cursor_scope::{bodies_around, bodies_at};
use vlie_parse_queries::positioning::token_at_offset;
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;

const JAVA: &str = "\
@interface An { int value() default 1; }
class A {
    int first = g(1), second = g(2);
    @An(1 + 1) int third;
    static { g(3); }
    A() { this(4); }
    A(@An(5) int x) { g(x); }
    static int g(int x) { return x; }
    Object made = new Object() {
        int inner = g(6);
        { g(7); }
        int h() { return g(8); }
    };
    void f() {
        class L { int own = g(9); L(int a) { g(10); } int m() { return g(11); } }
        Runnable r = () -> new Object() { int k() { return g(12); } };
        new L(13).m();
    }
}
enum E { X(1), Y(2) { int v() { return A.g(14); } }; E(int a) {} }
";

const KOTLIN: &str = "\
annotation class An(val value: Int)
fun g(x: Int) = x
@An(1 + 1) val top = g(1)
val read: Int get() = g(2)
open class B(x: Int)
class A(p: Int = g(3), val q: Int = g(4)) : B(g(5)) {
    val own = g(6)
    var both: Int = g(7)
        get() = g(8)
        set(value) { g(9) }
    val lazily by lazy { g(10) }
    init { g(11) }
    constructor() : this(g(12)) { g(13) }
    fun f(a: Int = g(14)) {
        class L(val z: Int = g(15)) : B(g(16)) { val m = g(17); fun n() = g(18) }
        val o = object : B(g(19)) { val k = g(20); fun l() = g(21) }
        fun local(b: Int = g(22)) = g(23)
        listOf(1).map { g(24) }
    }
    companion object { val c = g(25) }
}
enum class E(a: Int) { X(g(26)), Y(g(27)) { fun v() = g(28) } }
";

/// The member index and the name of the function around each `here(` of
/// `text`, by the lookup.
fn function_at(db: &dyn Db, file: SourceFile, text: &str) -> Vec<(usize, String)> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let mut names = Vec::new();
    for (at, _) in text.match_indices("here(") {
        let at_name = TextSize::from(at as u32);
        let token = token_at_offset(&root, at_name).right_biased().unwrap();
        let bodies = bodies_at(db, file, &token.parent().unwrap());
        let [func] = bodies[..] else {
            panic!("{at}: {bodies:?}");
        };
        let vlie_item_tree::Item::Class(class) = &tree.items[0] else {
            panic!("{:?}", tree.items[0]);
        };
        let index = func.member(db).unwrap() as usize;
        let vlie_item_tree::MemberItem::Method(method) = &class.members[index] else {
            panic!("{:?}", class.members[index]);
        };
        names.push((index, method.name.to_string()));
    }
    names
}

/// REQ-9422: the ranges of a file's declarations are read again after the
/// file changes, so a lookup finds each body where it then is, and are
/// kept while another file does.
#[test]
fn an_edit_of_the_file_moves_its_owner_ranges() {
    let expected = |names: &[(usize, &str)]| -> Vec<(usize, String)> {
        names
            .iter()
            .map(|(at, name)| (*at, (*name).to_owned()))
            .collect()
    };
    for (language, function, other) in [
        (
            Language::Java,
            "void NAME() { here(1); }",
            "class B { int b; }",
        ),
        (
            Language::Kotlin,
            "fun NAME() { here(1) }",
            "class B { val b = 1 }",
        ),
    ] {
        let class = |names: &[&str]| {
            let members: Vec<String> = names
                .iter()
                .map(|name| function.replace("NAME", name))
                .collect();
            format!("class A {{\n{}\n}}\n", members.join("\n"))
        };
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let text = class(&["first", "second"]);
        let file = db.add_file_lang(&text, language).0;
        let unrelated = db.add_file_lang(other, language).0;
        db.seal_workspace();
        let found = function_at(db.db(), file, &text);
        assert_eq!(found, expected(&[(0, "first"), (1, "second")]));

        // The number of times the ranges are read, and what they give.
        let after = |db: &TestDb, text: &str| {
            *logs.lock() = Some(Vec::new());
            let found = function_at(db.db(), file, text);
            let ran = logs.lock().take().unwrap();
            (
                ran.iter()
                    .filter(|run| run.contains("owner_ranges("))
                    .count(),
                found,
            )
        };
        db.set_file_text(unrelated, &format!("{other}\nclass C {{}}\n"));
        assert_eq!(
            after(&db, &text),
            (0, expected(&[(0, "first"), (1, "second")]))
        );

        // The first function goes behind another one.
        let swapped = class(&["other", "first"]);
        db.set_file_text(file, &swapped);
        assert_eq!(
            after(&db, &swapped),
            (1, expected(&[(0, "other"), (1, "first")]))
        );

        // One more before them moves both.
        let grown = class(&["added", "other", "first"]);
        db.set_file_text(file, &grown);
        assert_eq!(
            after(&db, &grown),
            (1, expected(&[(0, "added"), (1, "other"), (2, "first")]))
        );
    }
}

/// A lookup by position finds the body that lowers each call, so signature
/// help reads that body instead of lowering the whole file.
#[test]
fn the_body_of_every_call_is_found_at_its_node() {
    for (language, text, calls) in [(Language::Java, JAVA, 19), (Language::Kotlin, KOTLIN, 28)] {
        let mut test = TestDb::new();
        let file = test.add_file_lang(text, language).0;
        test.seal_workspace();
        let db = test.db();
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let mut found = 0;
        for func in vlie_ide_symbol_queries::navigation::file_bodies(db, file) {
            let body = vlie_hir_queries::function_body(db, func);
            let base = vlie_hir_queries::body_base_offset(db, func);
            for (ptr, &expr) in body.source_map.expr_sources() {
                let node = ptr.node_in_file(&root, base).unwrap();
                if matches!(
                    body.body.exprs[expr],
                    Expr::Call { .. } | Expr::New { .. } | Expr::NewAnonymous { .. }
                ) {
                    let bodies = bodies_around(db, file, &node);
                    assert!(bodies.contains(&func), "{language:?}: {}", node.text());
                    found += 1;
                }
            }
        }
        assert!(found >= calls, "{language:?}: {found} calls");
    }
}

#[test]
fn the_analysis_memo_budget_flushes_and_restores_body_owner_ranges() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let a_text = "class A { void first() { here(1); } }";
    let b_text = "class B { void second() { here(2); } }";
    let a = db.add_java(a_text).0;
    let b = db.add_java(b_text).0;
    let edited = db.add_java("class Other {}").0;
    db.seal_workspace();
    vlie_analysis::set_memo_capacity(db.db_mut(), vlie_core::MemoBudget::Flush);
    assert_eq!(function_at(db.db(), a, a_text), [(0, "first".to_owned())]);
    assert_eq!(function_at(db.db(), b, b_text), [(0, "second".to_owned())]);
    db.set_file_text(edited, "class Other { int x; }");
    *logs.lock() = Some(Vec::new());
    assert_eq!(function_at(db.db(), a, a_text), [(0, "first".to_owned())]);
    assert!(
        logs.lock()
            .take()
            .unwrap()
            .iter()
            .any(|entry| entry.contains("owner_ranges("))
    );

    vlie_analysis::set_memo_capacity(
        db.db_mut(),
        vlie_core::MemoBudget::Restore {
            threads: 2,
            scale: 1,
        },
    );
    assert_eq!(function_at(db.db(), a, a_text), [(0, "first".to_owned())]);
    assert_eq!(function_at(db.db(), b, b_text), [(0, "second".to_owned())]);
    db.set_file_text(edited, "class Other { long x; }");
    *logs.lock() = Some(Vec::new());
    assert_eq!(function_at(db.db(), a, a_text), [(0, "first".to_owned())]);
    assert_eq!(function_at(db.db(), b, b_text), [(0, "second".to_owned())]);
    assert!(
        !logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|entry| entry.contains("owner_ranges("))
    );
}
