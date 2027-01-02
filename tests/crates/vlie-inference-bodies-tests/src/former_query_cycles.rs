// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::{FunctionLoc, file_functions};
use vlie_inference_bodies::{
    ImplicitReturn, body_may_cycle, fn_inferred_return_type, implicit_declaration_name, inference,
    type_diagnostics,
};
use vlie_salsa::{Db, SourceFile};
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

#[test]
fn mutually_recursive_inferred_returns_converge_after_a_sweep() {
    let (mut db, sf) = TestDb::single_kotlin("fun a() = b()\nfun b() = a()");
    db.seal_workspace();
    let first = inference(db.db(), func_loc(db.db(), sf))
        .diagnostics
        .clone();
    db.gc_sweep();
    let again = inference(db.db(), func_loc(db.db(), sf))
        .diagnostics
        .clone();
    assert_eq!(first, again);
}

#[test]
fn implicit_nothing_type_top_level_flags_ek1002() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() = throw RuntimeException()");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KImplicitNothingType
        )),
        "expected K10002 for `fun f() = throw ...`, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn implicit_nothing_type_in_class_flags_ek1002() {
    let (mut db, sf) =
        TestDb::single_kotlin("class C {\n    fun f() = throw RuntimeException()\n}");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KImplicitNothingType
        )),
        "expected K10002 for a class method `fun f() = throw ...`"
    );
}

#[test]
fn implicit_nothing_declared_type_no_diagnostic() {
    // Declared return type — explicit intent — must NOT fire K10002.
    let (mut db, sf) = TestDb::single_kotlin("fun f(): Nothing = throw RuntimeException()");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KImplicitNothingType
        )),
        "a declared return type must suppress K10002"
    );
}

#[test]
fn implicit_return_normal_function_no_diagnostic() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() = 42");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KImplicitNothingType
        )),
        "a normal `fun f() = 42` must not fire K10002"
    );
}

#[test]
fn implicit_recursion_top_level_flags_ek1001() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() = f()");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
        )),
        "`fun f() = f()` must fire K10001, got {:?}",
        diags.iter().map(|d| d.kind).collect::<Vec<_>>()
    );
}

#[test]
fn implicit_recursion_in_class_flags_ek1001() {
    let (mut db, sf) = TestDb::single_kotlin("class C {\n    fun f() = f()\n}");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
        )),
        "a self-recursive class method must fire K10001"
    );
}

#[test]
fn implicit_recursion_declared_type_no_diagnostic() {
    // A declared return type breaks the implicit-type dependency — no K10001.
    let (mut db, sf) = TestDb::single_kotlin("fun f(): Int = f()");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
        )),
        "a declared return type must suppress K10001"
    );
}

#[test]
fn implicit_non_recursive_call_no_diagnostic() {
    // Calling another implicit-return function is fine — not self-referential.
    let (mut db, sf) = TestDb::single_kotlin("fun g(): Int = 1\nfun f() = g()");
    db.seal_workspace();
    let diags = type_diagnostics(db.db(), sf);
    assert!(
        !diags.iter().any(|d| matches!(
            d.kind,
            vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes
        )),
        "a non-recursive implicit-return call must not fire K10001"
    );
}

/// Every order of `items`.
fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.is_empty() {
        return vec![Vec::new()];
    }
    let mut out = Vec::new();
    for (i, &first) in items.iter().enumerate() {
        let mut rest = items.to_vec();
        rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, first);
            out.push(tail);
        }
    }
    out
}

/// The names K10001 reports in `files`, file by file.
fn implicit_recursions(db: &dyn Db, files: &[SourceFile]) -> Vec<Vec<String>> {
    files
        .iter()
        .map(|&sf| {
            type_diagnostics(db, sf)
                .iter()
                .filter(|d| d.kind == vlie_diagnostics::DiagnosticKind::KRecursionInImplicitTypes)
                .map(|d| d.args.join(","))
                .collect()
        })
        .collect()
}

/// K10001 depends on the program alone. Whichever bodies are inferred
/// before the diagnostics, in whichever order, every member of the cycle
/// `a -> b -> c -> a` reports it at its declaration, and `d`, which calls
/// into the cycle without being on it, reports it at that call.
#[test]
fn implicit_recursion_reports_every_member_whatever_is_inferred_first() {
    let src = "fun a() = b()\nfun b() = c()\nfun c() = a()\nfun d() = a()\n";
    for order in permutations(&[0, 1, 2, 3]) {
        for forced in 0..=order.len() {
            let (mut db, sf) = TestDb::single_kotlin(src);
            db.seal_workspace();
            let funcs = file_functions(db.db(), sf);
            for &i in &order[..forced] {
                inference(db.db(), funcs[i]);
            }
            assert_eq!(
                implicit_recursions(db.db(), &[sf]),
                [["a", "b", "c", "a"]],
                "after inferring {:?} first",
                &order[..forced]
            );
        }
    }
}

/// The same holds when the members are in different files and the cycle
/// is entered from either one, through `inference` or through the
/// implicit return type itself.
#[test]
fn cross_file_implicit_recursion_reports_both_members_whatever_enters_first() {
    for entry in 0..4 {
        let mut db = TestDb::new();
        let (a, _) = db.add_kotlin("fun a() = b()\n");
        let (b, _) = db.add_kotlin("fun b() = a()\n");
        db.seal_workspace();
        let first = file_functions(db.db(), if entry % 2 == 0 { a } else { b })[0];
        if entry < 2 {
            inference(db.db(), first);
        } else {
            fn_inferred_return_type(db.db(), first);
        }
        assert_eq!(
            implicit_recursions(db.db(), &[a, b]),
            [["a"], ["b"]],
            "entering at case {entry}"
        );
    }
}

/// An edit that declares one member's return type breaks the cycle for
/// every member, in every file, on the database that analyzed the
/// cycle, and reverting it restores K10001 on each (REQ-1039).
#[test]
fn declaring_one_return_type_breaks_and_reverting_restores_the_cycle() {
    let mut db = TestDb::new();
    let (a, _) = db.add_kotlin("fun a() = b()\n");
    let (b, _) = db.add_kotlin("fun b() = c()\n");
    let (c, _) = db.add_kotlin("fun c() = a()\n");
    db.seal_workspace();
    let cycle = [["a"], ["b"], ["c"]];
    assert_eq!(implicit_recursions(db.db(), &[a, b, c]), cycle);

    db.set_file_text(a, "fun a(): Int = b()\n");
    let none: [[&str; 0]; 3] = [[], [], []];
    assert_eq!(implicit_recursions(db.db(), &[a, b, c]), none);

    db.set_file_text(a, "fun a() = b()\n");
    assert_eq!(implicit_recursions(db.db(), &[a, b, c]), cycle);
}
