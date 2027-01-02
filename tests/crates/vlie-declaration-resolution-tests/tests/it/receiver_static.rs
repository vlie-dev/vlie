// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The implicit receivers a declaration gives the code of its body, before
//! any of a function literal (REQ-2524).

use crate::common::{receivers_line, receivers_shown, shown};
use vlie_declaration_resolution::file_import_map;
use vlie_declaration_resolution::receivers::compute_static_receivers;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::FunctionLoc;
use vlie_salsa::{SourceFile, TestDb};

const TYPES: &str = "package p
open class A { open class Kept }
interface B
open class N";

fn kotlin(source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    db.add_kotlin(TYPES);
    let (file, _) = db.add_kotlin(&format!("package p\n{source}"));
    db.seal_workspace();
    (db, file)
}

#[test]
fn a_body_has_its_extension_receiver_and_then_its_class() {
    for (source, expected) in [
        ("fun f() {}", ""),
        ("fun A.f() {}", "ext p.A"),
        ("class Host { fun f() {} }", "this p.Host"),
        ("class Host { fun A.f() {} }", "ext p.A, this p.Host"),
        (
            "class Host { class In { fun A.f() {} } }",
            "ext p.A, this p.Host.In",
        ),
        (
            "class Host { inner class In { fun f() {} } }",
            "this p.Host.In",
        ),
        ("object Host { fun f() {} }", "this p.Host"),
        (
            "class Host { companion object { fun f() {} } }",
            "this p.Host.Companion",
        ),
        ("interface Host { fun f() {} }", "this p.Host"),
        (
            "class Host { class N\n fun N.f() {} }",
            "ext p.Host.N, this p.Host",
        ),
        (
            "class Host : A() { fun Kept.f() {} }",
            "ext p.A.Kept, this p.Host",
        ),
        ("typealias T = A\nfun T.f() {}", "ext p.A"),
        ("fun A?.f() {}", "ext p.A"),
        ("fun (A).f() {}", "ext p.A"),
        ("fun (() -> Unit).f() {}", "ext kotlin.Function0"),
        ("fun Missing.f() {}", ""),
        ("class Host { fun Missing.f() {} }", "this p.Host"),
        ("val A.f: Int get() { return 0 }", "ext p.A"),
        (
            "class Host { val A.f: Int get() { return 0 } }",
            "ext p.A, this p.Host",
        ),
        (
            "class Host { val f: Int get() { return 0 } }",
            "this p.Host",
        ),
    ] {
        let (db, file) = kotlin(source);
        assert_eq!(receivers_line(db.db(), file, "f"), expected, "{source}");
    }
}

#[test]
fn a_type_parameter_receiver_stands_for_its_bounds() {
    for (source, expected) in [
        ("fun <T : A> T.f() {}", "ext p.A"),
        ("fun <T> T.f() where T : A, T : B {}", "ext p.A, ext p.B"),
        ("fun <T> T.f() where T : B, T : A {}", "ext p.B, ext p.A"),
        ("fun <T> T.f() {}", ""),
        ("fun <T : A> T?.f() {}", "ext p.A"),
        ("fun <T : A?> (T & Any).f() {}", "ext p.A"),
        ("fun <T : U, U : A> T.f() {}", "ext p.A"),
        ("fun <T : U, U : A> U.f() {}", "ext p.A"),
        // One class named twice is one receiver.
        ("fun <T, U : A> T.f() where T : U, T : A {}", "ext p.A"),
        // Parameters bounded by each other have no class.
        ("fun <T : U, U : T> T.f() {}", ""),
        ("fun <T : T> T.f() {}", ""),
        ("fun <T, U : T> T.f() where T : U, T : A {}", "ext p.A"),
        // The function's parameter hides a class of its name.
        ("fun <N : A> N.f() {}", "ext p.A"),
        ("fun <N : A> N.Missing.f() {}", ""),
        ("val <T : A> T.f: Int get() { return 0 }", "ext p.A"),
        // A class parameter is in scope where the class captures it.
        ("class Host<T : A> { fun T.f() {} }", "ext p.A, this p.Host"),
        (
            "class Host<T : A> { inner class In { fun T.f() {} } }",
            "ext p.A, this p.Host.In",
        ),
        (
            "class Host<N : A> { class In { fun N.f() {} } }",
            "ext p.N, this p.Host.In",
        ),
        (
            "class Host<T : A> { fun <U : T> U.f() {} }",
            "ext p.A, this p.Host",
        ),
        (
            "class Host<T : A> { fun <T : B> T.f() {} }",
            "ext p.B, this p.Host",
        ),
        // A classifier of the inner class is nearer than the outer parameter.
        (
            "class Host<T : A> { inner class In { inner class T\n fun T.f() {} } }",
            "ext p.Host.In.T, this p.Host.In",
        ),
        // The bound of a class parameter is written outside the inner class,
        // whose classifiers its names don't reach.
        (
            "class Host<T : N> { inner class In { inner class N\n fun T.f() {} } }",
            "ext p.N, this p.Host.In",
        ),
        (
            "class Host<T : U, U : A> { inner class In<U : B> { fun T.f() {} } }",
            "ext p.A, this p.Host.In",
        ),
    ] {
        let (db, file) = kotlin(source);
        assert_eq!(receivers_line(db.db(), file, "f"), expected, "{source}");
    }
}

#[test]
fn a_member_of_a_class_in_a_body_keeps_the_receivers_of_the_declaration_around_it() {
    for (source, expected) in [
        ("fun A.f() { object { fun m() {} } }", "ext p.A"),
        (
            "class Host { fun A.f() { class L { fun m() {} } } }",
            "ext p.A, this p.Host",
        ),
        (
            "val A.f: Int get() { object { fun m() {} }\n return 0 }",
            "ext p.A",
        ),
        (
            "class Host { var A.f: Int get() = 0\n set(v) { class L { fun m() {} } } }",
            "ext p.A, this p.Host",
        ),
        (
            "val A.f: Int get() { object { fun n() { object { fun m() {} } } }\n return 0 }",
            "ext p.A",
        ),
        (
            "class Host { fun f() { object { fun m() {} } } }",
            "this p.Host",
        ),
        ("fun f() { object { fun m() {} } }", ""),
    ] {
        let (db, file) = kotlin(source);
        assert_eq!(receivers_line(db.db(), file, "m"), expected, "{source}");
    }
}

#[test]
fn initialization_and_constructors_run_in_their_class() {
    let (db, file) = kotlin(
        "class Host { val x = 1\n init {}\n constructor() {} }
         enum class Choice { ONE { fun m() {} } }",
    );
    let db = db.db();
    let imports = file_import_map(db, file);
    let id = file.file_id(db);
    let host = || ItemLoc::top_level(0);
    let line = |func| receivers_shown(db, compute_static_receivers(db, &imports, func).iter());
    assert_eq!(line(FunctionLoc::class_init(db, id, host())), "this p.Host");
    for member in 0..3 {
        assert_eq!(
            line(FunctionLoc::of_member(db, id, host(), member)),
            "this p.Host",
            "member {member}"
        );
    }
    assert_eq!(receivers_line(db, file, "m"), "this p.Choice");
    for (what, func) in [
        (
            "a declaration the file lacks",
            FunctionLoc::of_member(db, id, ItemLoc::top_level(9), 0),
        ),
        (
            "a file nobody added",
            FunctionLoc::of_member(db, vlie_salsa::FileId::new(999), host(), 0),
        ),
        ("a script", FunctionLoc::script(db, id)),
    ] {
        assert_eq!(line(func), "", "{what}");
    }
}

#[test]
fn a_java_static_body_has_no_receiver() {
    let (mut db, file) = TestDb::single_java(
        "class Host {
           void method() {}
           static void statics() {}
           Host() {}
           { int instance; }
           static { int once; }
           int field = 1;
           static int shared = 1;
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let imports = file_import_map(db, file);
    let receivers: Vec<String> = (0..7)
        .map(|member| {
            let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), member);
            let receivers = compute_static_receivers(db, &imports, func);
            assert!(receivers.len() < 2, "member {member}");
            shown(db, receivers.first().map(|receiver| receiver.type_id))
        })
        .collect();
    assert_eq!(receivers, ["Host", "-", "Host", "Host", "-", "Host", "-"]);
}
