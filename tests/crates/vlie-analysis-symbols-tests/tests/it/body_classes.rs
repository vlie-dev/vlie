// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_analysis_symbols::body_classes`.

use rowan::TextRange;
use vlie_analysis_symbols::body_classes::{
    anonymous_at, body_class_at, body_class_members, body_class_target, enclosing_body_class_at,
    is_class_body,
};
use vlie_analysis_symbols::navigation::header_name;
use vlie_declaration_index::resolve_type_id;
use vlie_hir_queries::local_or_anon_members;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{full_root, offset_of, single_java_sealed, single_kotlin_sealed};

fn slice(source: &str, range: TextRange) -> &str {
    &source[usize::from(range.start())..usize::from(range.end())]
}

fn member_summary(members: &[(u32, SyntaxNode)]) -> Vec<(u32, String, SyntaxKind)> {
    members
        .iter()
        .map(|(idx, node)| {
            let name = header_name(node)
                .map(|tok| tok.text().to_owned())
                .unwrap_or_default();
            (*idx, name, node.kind())
        })
        .collect()
}

fn is_local_origin(db: &dyn vlie_salsa::Db, tid: TypeId<'_>) -> bool {
    matches!(tid.origin(db), DeclOrigin::Local { .. })
}

fn is_anon_origin(db: &dyn vlie_salsa::Db, tid: TypeId<'_>) -> bool {
    matches!(tid.origin(db), DeclOrigin::Anonymous { .. })
}

#[test]
fn non_property_constructor_param_does_not_shadow_body_property() {
    let source = r#"
package p
fun host() {
    class Local(x: Int, val y: Int, var z: String) {
        val x: Int = x
        fun total(): Int = x + y
    }
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let local_tid =
        body_class_at(db, file, offset_of(source, "Local(")).expect("local class at name");
    assert!(is_local_origin(db, local_tid));

    let (member_file, members) = body_class_members(db, local_tid).expect("body_class_members");
    assert_eq!(member_file, file.file_id(db));

    let summary = member_summary(&members);
    let x_entries: Vec<_> = summary.iter().filter(|(_, n, _)| n == "x").collect();
    assert_eq!(x_entries.len(), 1, "x must appear once, got {summary:?}");
    assert_eq!(
        x_entries[0].2,
        SyntaxKind::KT_PROPERTY_DECL,
        "body property `val x` must not be shadowed by plain constructor param `x: Int`"
    );

    let x_node = &members
        .iter()
        .find(|(idx, _)| *idx == x_entries[0].0)
        .expect("x node")
        .1;
    assert!(
        slice(source, x_node.text_range()).contains("val x: Int = x"),
        "expected body property node, got {:?}",
        slice(source, x_node.text_range())
    );

    let y_entry = summary.iter().find(|(_, n, _)| n == "y").expect("val y");
    let z_entry = summary.iter().find(|(_, n, _)| n == "z").expect("var z");
    let total_entry = summary
        .iter()
        .find(|(_, n, _)| n == "total")
        .expect("fun total");
    assert_eq!(y_entry.2, SyntaxKind::KT_CLASS_PARAM);
    assert_eq!(z_entry.2, SyntaxKind::KT_CLASS_PARAM);
    assert_eq!(total_entry.2, SyntaxKind::KT_FUN_DECL);

    // Returned indices stay aligned with HIR's local_or_anon_members table.
    let hir_members = local_or_anon_members(db, local_tid).expect("hir members");
    for (idx, name, _) in &summary {
        let item = &hir_members[*idx as usize];
        let hir_name = match item {
            vlie_item_tree::MemberItem::Property(p) => p.name.as_str(),
            vlie_item_tree::MemberItem::Method(m) => m.name.as_str(),
            other => panic!("unexpected member item {other:?}"),
        };
        assert_eq!(hir_name, name.as_str());
    }
}

#[test]
fn is_class_body_recognizes_only_class_and_enum_body_kinds() {
    assert!(is_class_body(SyntaxKind::CLASS_BODY));
    assert!(is_class_body(SyntaxKind::ENUM_BODY));
    assert!(is_class_body(SyntaxKind::KT_CLASS_BODY));

    for other in [
        SyntaxKind::BLOCK,
        SyntaxKind::KT_BLOCK,
        SyntaxKind::CLASS_DECL,
        SyntaxKind::INTERFACE_DECL,
        SyntaxKind::ENUM_DECL,
        SyntaxKind::RECORD_DECL,
        SyntaxKind::ANNOTATION_DECL,
        SyntaxKind::METHOD_DECL,
        SyntaxKind::FIELD_DECL,
        SyntaxKind::ENUM_CONSTANT,
        SyntaxKind::KT_CLASS_DECL,
        SyntaxKind::KT_OBJECT_DECL,
        SyntaxKind::KT_FUN_DECL,
        SyntaxKind::KT_PROPERTY_DECL,
        SyntaxKind::KT_ENUM_ENTRY,
        SyntaxKind::IDENT,
    ] {
        assert!(!is_class_body(other), "{other:?} must not be a class body");
    }

    // Verify on parsed Java and Kotlin trees.
    let (jdb, jfile) = single_java_sealed("class A { void m() { int x = 1; } } enum E { X }");
    let jroot = full_root(jdb.db(), jfile);
    let jbodies: Vec<SyntaxKind> = jroot
        .descendants()
        .map(|n| n.kind())
        .filter(|&k| is_class_body(k))
        .collect();
    assert_eq!(jbodies, vec![SyntaxKind::CLASS_BODY, SyntaxKind::ENUM_BODY]);

    let (kdb, kfile) = single_kotlin_sealed("class K { fun m() { val x = 1 } }");
    let kroot = full_root(kdb.db(), kfile);
    let kbodies: Vec<SyntaxKind> = kroot
        .descendants()
        .map(|n| n.kind())
        .filter(|&k| is_class_body(k))
        .collect();
    assert_eq!(kbodies, vec![SyntaxKind::KT_CLASS_BODY]);
}

#[test]
fn java_local_classes_in_method_constructor_and_initializers() {
    let source = r#"
package p;
class Host {
    static {
        class InStatic {
            void s() {}
        }
    }
    {
        class InInit {
            void i() {}
        }
    }
    Host() {
        class InCtor {
            int c = 1;
        }
    }
    void run() {
        class InMethod {
            void m() {}
        }
    }
}
"#;
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let cases = [
        ("InStatic", "void s()"),
        ("InInit", "void i()"),
        ("InCtor", "int c = 1"),
        ("InMethod", "void m()"),
    ];
    let mut tids = Vec::new();
    for (name, inside_needle) in cases {
        let name_off = offset_of(source, name);
        let inside_off = offset_of(source, inside_needle);

        let tid = body_class_at(db, file, name_off)
            .unwrap_or_else(|| panic!("body_class_at failed for {name}"));
        assert!(is_local_origin(db, tid), "{name} must have Local origin");
        assert!(
            body_class_at(db, file, inside_off).is_none(),
            "body_class_at inside {name}'s body (not on name) should be None"
        );
        assert_eq!(enclosing_body_class_at(db, file, inside_off), Some(tid));
        assert_eq!(enclosing_body_class_at(db, file, name_off), Some(tid));
        assert_eq!(anonymous_at(db, file, name_off), None);
        assert_eq!(anonymous_at(db, file, inside_off), None);

        let target = body_class_target(db, tid).expect("body_class_target");
        assert_eq!(target.file, file.file_id(db));
        assert_eq!(slice(source, target.focus_range), name);
        assert!(target.full_range.contains_range(target.focus_range));
        assert!(slice(source, target.full_range).starts_with("class "));

        tids.push(tid);
    }

    // All four local classes have distinct TypeIds.
    for i in 0..tids.len() {
        for j in (i + 1)..tids.len() {
            assert_ne!(tids[i], tids[j]);
        }
    }
}

#[test]
fn java_nested_local_classes_return_innermost() {
    let source = r#"
package p;
class Outer {
    void host() {
        int before = 0;
        class First {
            int outerField = 1;
            void f() {
                class Second {
                    void g() {}
                }
            }
        }
    }
}
"#;
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let first_tid = body_class_at(db, file, offset_of(source, "First")).expect("First");
    let second_tid = body_class_at(db, file, offset_of(source, "Second")).expect("Second");
    assert_ne!(first_tid, second_tid);
    assert!(is_local_origin(db, first_tid));
    assert!(is_local_origin(db, second_tid));

    assert_eq!(
        enclosing_body_class_at(db, file, offset_of(source, "before")),
        None
    );
    assert_eq!(
        enclosing_body_class_at(db, file, offset_of(source, "outerField")),
        Some(first_tid)
    );
    assert_eq!(
        enclosing_body_class_at(db, file, offset_of(source, "void g()")),
        Some(second_tid)
    );

    let second_target = body_class_target(db, second_tid).expect("Second target");
    assert_eq!(slice(source, second_target.focus_range), "Second");
    assert!(slice(source, second_target.full_range).contains("void g()"));
}

#[test]
fn java_anonymous_classes_plain_generic_and_nested() {
    let source = r#"
package p;
interface Runner { void go(); }
interface Box<T> { T get(); }
class Host {
    void work() {
        int outside = 0;
        Runner r = new Runner() {
            int outerField = 1;
            public void go() {
                Box<String> b = new Box<String>() {
                    public String get() { return "hi"; }
                };
            }
        };
    }
}
"#;
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let outside_off = offset_of(source, "outside");
    let outer_off = offset_of(source, "outerField");
    let inner_off = offset_of(source, r#"return "hi""#);

    assert_eq!(anonymous_at(db, file, outside_off), None);
    assert_eq!(body_class_at(db, file, outside_off), None);
    assert_eq!(enclosing_body_class_at(db, file, outside_off), None);

    let outer_tid = anonymous_at(db, file, outer_off).expect("outer anon");
    let inner_tid = anonymous_at(db, file, inner_off).expect("inner anon");
    assert_ne!(outer_tid, inner_tid);
    assert!(is_anon_origin(db, outer_tid));
    assert!(is_anon_origin(db, inner_tid));

    assert_eq!(body_class_at(db, file, outer_off), Some(outer_tid));
    assert_eq!(body_class_at(db, file, inner_off), Some(inner_tid));
    assert_eq!(
        enclosing_body_class_at(db, file, outer_off),
        Some(outer_tid)
    );
    assert_eq!(
        enclosing_body_class_at(db, file, inner_off),
        Some(inner_tid)
    );

    let outer_target = body_class_target(db, outer_tid).expect("outer target");
    assert_eq!(outer_target.file, file.file_id(db));
    assert_eq!(slice(source, outer_target.focus_range), "Runner");
    assert!(slice(source, outer_target.full_range).starts_with("new Runner()"));

    let inner_target = body_class_target(db, inner_tid).expect("inner target");
    assert_eq!(inner_target.file, file.file_id(db));
    assert_eq!(slice(source, inner_target.focus_range), "Box");
    assert!(slice(source, inner_target.full_range).starts_with("new Box<String>()"));
    assert!(
        outer_target
            .full_range
            .contains_range(inner_target.full_range)
    );
}

#[test]
fn java_enum_constant_class_body() {
    let source = r#"
package p;
enum Op {
    PLUS {
        int scale = 2;
        int apply(int a, int b) { return (a + b) * scale; }
    },
    PLAIN;
}
"#;
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let inside_plus = offset_of(source, "apply(int");
    let plain_off = offset_of(source, "PLAIN");

    let plus_tid = anonymous_at(db, file, inside_plus).expect("enum constant body class");
    assert!(is_anon_origin(db, plus_tid));
    assert_eq!(body_class_at(db, file, inside_plus), Some(plus_tid));
    assert_eq!(
        enclosing_body_class_at(db, file, inside_plus),
        Some(plus_tid)
    );

    assert_eq!(anonymous_at(db, file, plain_off), None);
    assert_eq!(body_class_at(db, file, plain_off), None);
    assert_eq!(enclosing_body_class_at(db, file, plain_off), None);

    let target = body_class_target(db, plus_tid).expect("enum body target");
    assert_eq!(target.file, file.file_id(db));
    assert_eq!(slice(source, target.focus_range), "{");
    assert!(slice(source, target.full_range).starts_with('{'));
    assert!(slice(source, target.full_range).ends_with('}'));

    let (mfile, members) = body_class_members(db, plus_tid).expect("enum body members");
    assert_eq!(mfile, file.file_id(db));
    let summary = member_summary(&members);
    assert_eq!(summary.len(), 2);
    assert_eq!(summary[0].1, "scale");
    assert!(matches!(
        summary[0].2,
        SyntaxKind::DECLARATOR | SyntaxKind::FIELD_DECL
    ));
    assert_eq!(summary[1].1, "apply");
    assert_eq!(summary[1].2, SyntaxKind::METHOD_DECL);
}

#[test]
fn kotlin_local_classes_header_only_body_and_nested() {
    let source = r#"
package p
fun host() {
    class Compact(val a: Int, var b: String)
    class OuterLocal(val head: Int, raw: Int) {
        val tail: Int = raw
        fun work() {
            class InnerLocal {
                fun inner(): Int = 1
            }
        }
    }
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    // Header-only local class without a body block.
    let compact_tid = body_class_at(db, file, offset_of(source, "Compact")).expect("Compact");
    assert!(is_local_origin(db, compact_tid));
    let compact_target = body_class_target(db, compact_tid).expect("Compact target");
    assert_eq!(slice(source, compact_target.focus_range), "Compact");
    let (_, compact_members) = body_class_members(db, compact_tid).expect("Compact members");
    let compact_summary = member_summary(&compact_members);
    assert_eq!(compact_summary.len(), 2);
    assert_eq!(compact_summary[0].1, "a");
    assert_eq!(compact_summary[0].2, SyntaxKind::KT_CLASS_PARAM);
    assert_eq!(compact_summary[1].1, "b");
    assert_eq!(compact_summary[1].2, SyntaxKind::KT_CLASS_PARAM);

    // OuterLocal and nested InnerLocal.
    let outer_tid = body_class_at(db, file, offset_of(source, "OuterLocal")).expect("OuterLocal");
    let inner_tid = body_class_at(db, file, offset_of(source, "InnerLocal")).expect("InnerLocal");
    assert_ne!(outer_tid, inner_tid);

    assert_eq!(
        enclosing_body_class_at(db, file, offset_of(source, "val tail")),
        Some(outer_tid)
    );
    assert_eq!(
        enclosing_body_class_at(db, file, offset_of(source, "fun inner")),
        Some(inner_tid)
    );
    assert_eq!(anonymous_at(db, file, offset_of(source, "fun inner")), None);

    let (_, outer_members) = body_class_members(db, outer_tid).expect("OuterLocal members");
    let outer_summary = member_summary(&outer_members);
    let outer_names: Vec<&str> = outer_summary.iter().map(|(_, n, _)| n.as_str()).collect();
    assert_eq!(outer_names, vec!["head", "tail", "work"]);
    assert_eq!(outer_summary[0].2, SyntaxKind::KT_CLASS_PARAM);
    assert_eq!(outer_summary[1].2, SyntaxKind::KT_PROPERTY_DECL);
    assert_eq!(outer_summary[2].2, SyntaxKind::KT_FUN_DECL);

    let (_, inner_members) = body_class_members(db, inner_tid).expect("InnerLocal members");
    let inner_summary = member_summary(&inner_members);
    assert_eq!(inner_summary.len(), 1);
    assert_eq!(inner_summary[0].1, "inner");
    assert_eq!(inner_summary[0].2, SyntaxKind::KT_FUN_DECL);
}

#[test]
fn kotlin_object_expressions_supertype_plain_and_nested() {
    let source = r#"
package p
interface Worker { fun work() }
fun launch() {
    val outside = 0
    val w = object : Worker {
        val label = "outer"
        override fun work() {
            val plain = object {
                val x = 1
                fun read(): Int = x
            }
        }
    }
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    assert_eq!(
        enclosing_body_class_at(db, file, offset_of(source, "outside")),
        None
    );

    let worker_off = offset_of(source, "val label");
    let plain_off = offset_of(source, "fun read");

    let worker_tid = anonymous_at(db, file, worker_off).expect("Worker object expr");
    let plain_tid = anonymous_at(db, file, plain_off).expect("plain object expr");
    assert_ne!(worker_tid, plain_tid);
    assert!(is_anon_origin(db, worker_tid));
    assert!(is_anon_origin(db, plain_tid));

    assert_eq!(body_class_at(db, file, worker_off), Some(worker_tid));
    assert_eq!(body_class_at(db, file, plain_off), Some(plain_tid));
    assert_eq!(
        enclosing_body_class_at(db, file, worker_off),
        Some(worker_tid)
    );
    assert_eq!(
        enclosing_body_class_at(db, file, plain_off),
        Some(plain_tid)
    );

    // Supertype object focuses on the supertype name.
    let worker_target = body_class_target(db, worker_tid).expect("Worker object target");
    assert_eq!(worker_target.file, file.file_id(db));
    assert_eq!(slice(source, worker_target.focus_range), "Worker");
    assert!(slice(source, worker_target.full_range).starts_with("object : Worker"));

    // Plain object expression with no supertype falls back to the expression range.
    let plain_target = body_class_target(db, plain_tid).expect("plain object target");
    assert_eq!(plain_target.file, file.file_id(db));
    assert!(slice(source, plain_target.full_range).starts_with("object {"));
    assert!(
        plain_target
            .focus_range
            .contains_range(plain_target.full_range)
    );

    let (_, plain_members) = body_class_members(db, plain_tid).expect("plain members");
    let plain_summary = member_summary(&plain_members);
    assert_eq!(plain_summary.len(), 2);
    assert_eq!(plain_summary[0].1, "x");
    assert_eq!(plain_summary[0].2, SyntaxKind::KT_PROPERTY_DECL);
    assert_eq!(plain_summary[1].1, "read");
    assert_eq!(plain_summary[1].2, SyntaxKind::KT_FUN_DECL);
}

#[test]
fn kotlin_enum_entry_class_body() {
    let source = r#"
package p
enum class Mode {
    FAST {
        val speed = 10
        fun run(): Int = speed
    },
    SLOW;
}
"#;
    let (db, file) = single_kotlin_sealed(source);
    let db = db.db();

    let inside_fast = offset_of(source, "fun run");
    let slow_off = offset_of(source, "SLOW");

    let fast_tid = anonymous_at(db, file, inside_fast).expect("FAST entry body");
    assert!(is_anon_origin(db, fast_tid));
    assert_eq!(body_class_at(db, file, inside_fast), Some(fast_tid));
    assert_eq!(
        enclosing_body_class_at(db, file, inside_fast),
        Some(fast_tid)
    );

    assert_eq!(anonymous_at(db, file, slow_off), None);
    assert_eq!(body_class_at(db, file, slow_off), None);
    assert_eq!(enclosing_body_class_at(db, file, slow_off), None);

    let target = body_class_target(db, fast_tid).expect("FAST target");
    assert_eq!(target.file, file.file_id(db));
    assert_eq!(slice(source, target.focus_range), "{");
    assert!(slice(source, target.full_range).starts_with('{'));
    assert!(slice(source, target.full_range).ends_with('}'));

    let (mfile, members) = body_class_members(db, fast_tid).expect("FAST members");
    assert_eq!(mfile, file.file_id(db));
    let summary = member_summary(&members);
    assert_eq!(summary.len(), 2);
    assert_eq!(summary[0].1, "speed");
    assert_eq!(summary[0].2, SyntaxKind::KT_PROPERTY_DECL);
    assert_eq!(summary[1].1, "run");
    assert_eq!(summary[1].2, SyntaxKind::KT_FUN_DECL);
}

#[test]
fn mixed_nesting_local_inside_anonymous_and_anonymous_inside_local() {
    let java_src = r#"
package p;
interface Task { void run(); }
class Mix {
    void go() {
        Task outer = new Task() {
            public void run() {
                class LocalInsideAnon {
                    void inner() {
                        Task deep = new Task() {
                            public void run() {}
                        };
                    }
                }
            }
        };
    }
}
"#;
    let (db, file) = single_java_sealed(java_src);
    let db = db.db();

    let outer_anon = anonymous_at(db, file, offset_of(java_src, "public void run() {"))
        .expect("outer anonymous");
    let local_name_off = offset_of(java_src, "LocalInsideAnon");
    let local_body_off = offset_of(java_src, "void inner()");
    let deep_anon_off = offset_of(java_src, "public void run() {}");

    // At the local class's name inside an anonymous class, body_class_at prefers the local class.
    let local_tid = body_class_at(db, file, local_name_off).expect("local inside anon");
    assert!(is_local_origin(db, local_tid));
    assert_ne!(local_tid, outer_anon);

    // Inside the local class's body (outside deep anon), enclosing is local, anonymous_at is outer anon.
    assert_eq!(
        enclosing_body_class_at(db, file, local_body_off),
        Some(local_tid)
    );
    assert_eq!(anonymous_at(db, file, local_body_off), Some(outer_anon));
    assert_eq!(body_class_at(db, file, local_body_off), Some(outer_anon));

    // Inside the deepest anonymous class, all three select the deepest anonymous class.
    let deep_anon = anonymous_at(db, file, deep_anon_off).expect("deep anon");
    assert!(is_anon_origin(db, deep_anon));
    assert_ne!(deep_anon, outer_anon);
    assert_ne!(deep_anon, local_tid);
    assert_eq!(
        enclosing_body_class_at(db, file, deep_anon_off),
        Some(deep_anon)
    );
    assert_eq!(body_class_at(db, file, deep_anon_off), Some(deep_anon));
}

#[test]
fn java_body_class_members_declaration_order_and_multi_declarator_fields() {
    let source = r#"
package p;
class Host {
    void build() {
        class Ledger {
            int first = 1, second = 2;
            String label = "ok";
            void alpha() {}
            int beta() { return first + second; }
        }
        Runnable r = new Runnable() {
            int x = 10, y = 20;
            public void run() {}
        };
    }
}
"#;
    let (db, file) = single_java_sealed(source);
    let db = db.db();

    let ledger_tid = body_class_at(db, file, offset_of(source, "Ledger")).expect("Ledger");
    let (mfile, ledger_members) = body_class_members(db, ledger_tid).expect("Ledger members");
    assert_eq!(mfile, file.file_id(db));

    let ledger_summary = member_summary(&ledger_members);
    let names: Vec<&str> = ledger_summary.iter().map(|(_, n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["first", "second", "label", "alpha", "beta"]);
    assert!(ledger_summary.windows(2).all(|w| w[0].0 < w[1].0));
    assert_eq!(ledger_summary[3].2, SyntaxKind::METHOD_DECL);
    assert_eq!(ledger_summary[4].2, SyntaxKind::METHOD_DECL);

    let anon_tid = anonymous_at(db, file, offset_of(source, "int x = 10")).expect("anon Runnable");
    let (_, anon_members) = body_class_members(db, anon_tid).expect("anon members");
    let anon_summary = member_summary(&anon_members);
    let anon_names: Vec<&str> = anon_summary.iter().map(|(_, n, _)| n.as_str()).collect();
    assert_eq!(anon_names, vec!["x", "y", "run"]);
    assert_eq!(anon_summary[2].2, SyntaxKind::METHOD_DECL);
}

#[test]
fn ordinary_top_level_and_nested_classes_return_none() {
    let java_src = r#"
package p;
class Top {
    static class Nested {
        void nestedMethod() {}
    }
    void topMethod() {}
}
"#;
    let (jdb, jfile) = single_java_sealed(java_src);
    let db = jdb.db();
    for needle in ["Top", "Nested", "nestedMethod", "topMethod"] {
        let off = offset_of(java_src, needle);
        assert_eq!(body_class_at(db, jfile, off), None, "java {needle}");
        assert_eq!(
            enclosing_body_class_at(db, jfile, off),
            None,
            "java {needle}"
        );
        assert_eq!(anonymous_at(db, jfile, off), None, "java {needle}");
    }
    let top_tid = resolve_type_id(db, "p", "Top").expect("Top");
    assert_eq!(body_class_target(db, top_tid), None);
    assert!(body_class_members(db, top_tid).is_none());

    let kt_src = r#"
package p
class KTop {
    class KNested {
        fun nestedFn() {}
    }
    fun topFn() {}
}
"#;
    let (kdb, kfile) = single_kotlin_sealed(kt_src);
    let kdb = kdb.db();
    for needle in ["KTop", "KNested", "nestedFn", "topFn"] {
        let off = offset_of(kt_src, needle);
        assert_eq!(body_class_at(kdb, kfile, off), None, "kotlin {needle}");
        assert_eq!(
            enclosing_body_class_at(kdb, kfile, off),
            None,
            "kotlin {needle}"
        );
        assert_eq!(anonymous_at(kdb, kfile, off), None, "kotlin {needle}");
    }
    let ktop_tid = resolve_type_id(kdb, "p", "KTop").expect("KTop");
    assert_eq!(body_class_target(kdb, ktop_tid), None);
    assert!(body_class_members(kdb, ktop_tid).is_none());
}
