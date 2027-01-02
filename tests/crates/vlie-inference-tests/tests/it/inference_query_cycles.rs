// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{FunctionLoc, file_functions};
use vlie_inference_bodies::{
    ImplicitReturn, body_may_cycle, fn_inferred_return_type, implicit_declaration_name, inference,
};
use vlie_salsa::Db;
use vlie_test_mocks::TestDb;

fn func_loc<'db>(db: &'db dyn Db, sf: vlie_salsa::SourceFile) -> FunctionLoc<'db> {
    FunctionLoc::of_member(
        db,
        sf.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    )
}

#[test]
fn a_body_no_inference_reaches_is_acyclic() {
    let (mut db, sf) = TestDb::single_java("class A { int m() { return 42; } }");
    db.seal_workspace();
    assert!(!body_may_cycle(db.db(), func_loc(db.db(), sf)));
}

#[test]
fn a_body_declaring_an_anonymous_class_may_cycle() {
    let (mut db, sf) = TestDb::single_java("class A { Object m() { return new Object() { }; } }");
    db.seal_workspace();
    assert!(body_may_cycle(db.db(), func_loc(db.db(), sf)));
}

#[test]
fn a_body_declaring_a_local_class_may_cycle() {
    let (mut db, sf) = TestDb::single_java("class A { void m() { class L { } } }");
    db.seal_workspace();
    assert!(body_may_cycle(db.db(), func_loc(db.db(), sf)));
}

#[test]
fn a_kotlin_body_with_an_inferred_return_type_may_cycle() {
    let (mut db, sf) = TestDb::single_kotlin("fun m() = 42");
    db.seal_workspace();
    assert!(body_may_cycle(db.db(), func_loc(db.db(), sf)));
}

#[test]
fn a_kotlin_body_with_a_declared_return_type_is_acyclic() {
    let (mut db, sf) = TestDb::single_kotlin("fun m(): Int { return 42 }");
    db.seal_workspace();
    assert!(!body_may_cycle(db.db(), func_loc(db.db(), sf)));
}

#[test]
fn implicit_return_chain_retains_only_direct_edges() {
    use std::fmt::Write;

    // Warm from the leaf so the test measures retention independently
    // of the stack needed for a cold chain of nested queries.
    let mut source = String::from("fun f0() = 1\n");
    for i in 1..128 {
        writeln!(source, "fun f{i}() = f{}()", i - 1).unwrap();
    }
    let (mut db, sf) = TestDb::single_kotlin(&source);
    db.seal_workspace();
    let db = db.db();
    let functions = file_functions(db, sf);
    assert_eq!(functions.len(), 128);
    let mut edges = 0;
    for &func in functions.iter() {
        assert!(fn_inferred_return_type(db, func).is_some());
        edges += inference(db, func).implicit_returns_read().len();
    }
    assert_eq!(edges, 127);
    // The uncapped return memo must own no additional heap storage.
    assert!(!std::mem::needs_drop::<ImplicitReturn<'_>>());
}

/// A read of the property of a Java getter and a call of its value take
/// the inferred type of the Kotlin override they select, so each records
/// that body as read (SPC-1610). A getter that states its type adds none.
#[test]
fn a_java_property_records_the_implicit_return_of_its_getter() {
    let java = "package p;\npublic class J { public interface Hook { int invoke(int a); } \
                public Hook getHook() { return null; } public Hook isReady() { return null; } \
                public void setHook(Hook h) {} }";
    let kotlin = "package q\nimport p.J\n\
         class Sub : J() {\n\
         \x20   override fun getHook() = object : J.Hook { override fun invoke(a: Int): Int = a }\n\
         \x20   override fun isReady() = getHook()\n\
         \x20   fun bareCall() { hook(1) }\n}\n\
         fun read(s: Sub) { s.hook }\n\
         fun call(s: Sub) { s.hook(1) }\n\
         fun safeCall(s: Sub?) { s?.hook(1) }\n\
         fun isCall(s: Sub) { s.isReady(1) }\n\
         fun none(s: J) { s.hook(1) }";
    let mut db = TestDb::new();
    db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
    let (file, _) = db.add_file_at("src/q/F.kt", kotlin, vlie_salsa::Language::Kotlin);
    db.seal_workspace();
    let db = db.db();
    let functions = file_functions(db, file);
    let named = |name: &str| {
        *functions
            .iter()
            .find(|f| implicit_declaration_name(db, **f).as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no function {name}"))
    };
    for (reader, read) in [
        ("read", Some("getHook")),
        ("call", Some("getHook")),
        ("safeCall", Some("getHook")),
        ("bareCall", Some("getHook")),
        ("isCall", Some("isReady")),
        ("none", None),
    ] {
        let inferred = inference(db, named(reader));
        let names: Vec<_> = inferred
            .implicit_returns_read()
            .iter()
            .filter_map(|f| implicit_declaration_name(db, *f))
            .collect();
        assert_eq!(names, Vec::from_iter(read), "{reader}");
    }
}

#[test]
fn object_member_implicit_recursion_reports_member_name() {
    let (db, file) = TestDb::single_kotlin(
        "fun outer() {\n    val o = object {\n        fun m() = m()\n        val p = 1\n        val q get() = q\n    }\n}\n",
    );
    let funcs = file_functions(db.db(), file);
    let mut inner_names: Vec<_> = funcs
        .iter()
        .filter(|func| func.inner_step(db.db()).is_some())
        .filter_map(|func| implicit_declaration_name(db.db(), *func))
        .collect();
    for func in funcs.iter() {
        for prop in vlie_hir_queries::class_init_property_values(db.db(), *func) {
            if let Some(name) = implicit_declaration_name(db.db(), prop) {
                inner_names.push(name);
            }
        }
    }
    assert!(
        inner_names.iter().any(|n| n.as_str() == "m"),
        "expected inner method name `m`, got {inner_names:?}"
    );
    assert!(
        inner_names.iter().any(|n| n.as_str() == "p"),
        "expected inner property name `p`, got {inner_names:?}"
    );
    assert!(
        inner_names.iter().any(|n| n.as_str() == "q"),
        "expected inner getter name `q`, got {inner_names:?}"
    );
    assert!(
        !inner_names.iter().any(|n| n.as_str() == "outer"),
        "inner members must not report enclosing function name `outer`: {inner_names:?}"
    );
}
