// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Locate a body from declaration ranges without lowering unrelated functions.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_hir_queries::{FunctionLoc, InnerClass, InnerStep};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

type Owners<'db> = Vec<(TextRange, FunctionLoc<'db>)>;

pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    owner_ranges::set_lru_capacity(db, cap);
}

/// The declaration around the token before a gap owns it, including a
/// missing initializer after '='. Multiple field declarators can share a span.
pub fn bodies_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    site: &SyntaxNode,
) -> Vec<FunctionLoc<'db>> {
    let ranges = owner_ranges(db, file);
    let mut owners = Vec::new();
    for ancestor in site.ancestors() {
        let span = ancestor.text_range();
        let start = u32::from(span.start());
        let first = ranges.partition_point(|(lo, _, _)| *lo < start);
        for &(lo, hi, func) in &ranges[first..] {
            if lo != start {
                break;
            }
            if hi == u32::from(span.end()) {
                owners.push(func);
            }
        }
        if !owners.is_empty() {
            break;
        }
    }
    for owner in &mut owners {
        while let Some(child) = inner_owner(db, *owner, site.text_range().start()) {
            *owner = child;
        }
    }
    owners
}

/// The bodies that can lower the expression `node`, innermost first: those at
/// it and the bodies around them, as the creation of an anonymous class is
/// part of one body and starts another at the same place.
pub fn bodies_around<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    node: &SyntaxNode,
) -> Vec<FunctionLoc<'db>> {
    let mut found = bodies_at(db, file, node);
    let mut next = 0;
    while let Some(&func) = found.get(next) {
        let around = func.parent(db);
        if !found.contains(&around) {
            found.push(around);
        }
        next += 1;
    }
    found
}

/// Only the selected body's HIR knows the members of its local classes.
fn inner_owner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    at: TextSize,
) -> Option<FunctionLoc<'db>> {
    let body = vlie_hir_queries::function_body(db, func);
    let anonymous = body
        .body
        .anonymous_classes
        .iter()
        .enumerate()
        .map(|(i, c)| (InnerClass::Anonymous(i as u32), &c.methods, &c.bodies));
    let local = body
        .body
        .local_classes
        .iter()
        .enumerate()
        .map(|(i, c)| (InnerClass::Local(i as u32), &c.methods, &c.bodies));
    anonymous.chain(local).find_map(|(class, methods, bodies)| {
        // An accessor sits inside its property, which can be a part of the
        // class's initialization.
        let (member, _) = bodies
            .sites_at(methods, vlie_hir_queries::body_base_offset(db, func))
            .filter(|(_, range)| range.contains(at))
            .min_by_key(|(_, range)| range.len())?;
        Some(func.child(db, InnerStep { class, member }))
    })
}

#[salsa::tracked(lru = 128, returns(clone))]
fn owner_ranges<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[(u32, u32, FunctionLoc<'db>)]> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let mut entries: Owners<'db> = vlie_hir_queries::declared_bodies(db, file, &root)
        .into_iter()
        .map(|(func, node)| (node.text_range(), func))
        .collect();
    entries.extend(
        vlie_hir_queries::annotation_sites(db, file, &root)
            .into_iter()
            .map(|(func, node)| (node.text_range(), func)),
    );
    if file.language(db) == vlie_core::Language::KotlinScript {
        entries.push((root.text_range(), FunctionLoc::script(db, file.file_id(db))));
    }
    entries.sort_by_key(|(range, _)| range.start());
    entries
        .into_iter()
        .map(|(range, func)| (range.start().into(), range.end().into(), func))
        .collect()
}

#[cfg(test)]
mod tests {
    use vlie_core::Language;
    use vlie_hir_queries::Expr;
    use vlie_parse_queries::positioning::token_at_offset;
    use vlie_salsa::TestDb;

    use super::*;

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
        for (language, text, calls) in [(Language::Java, JAVA, 19), (Language::Kotlin, KOTLIN, 28)]
        {
            let mut test = TestDb::new();
            let file = test.add_file_lang(text, language).0;
            test.seal_workspace();
            let db = test.db();
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            let mut found = 0;
            for func in crate::navigation::file_bodies(db, file) {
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
}
