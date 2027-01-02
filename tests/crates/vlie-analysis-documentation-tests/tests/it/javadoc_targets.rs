// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The table of a file's Javadoc targets after edits, and where the bounds
//! of a type variable run in a cycle.

use vlie_core::Language;
use vlie_salsa::TestDb;

use crate::support::{assert_in, assert_named, workspace};

#[test]
fn bounds_that_run_in_a_cycle_name_nothing() {
    assert_named(
        "interface A {
  /** {@link #g(T)} {@link T#f} {@link T} */
  <T extends U, U extends T> void g(T t);
}",
        &[
            ("#g(T)", "method A.g(t)"),
            ("T#f", "unknown"),
            ("T", "variable T of ?"),
        ],
    );
}

#[test]
fn targets_follow_edits_of_declarations_imports_and_other_files() {
    let mut db = TestDb::new();
    let (other, _) = db.add_file_at(
        "p/B.java",
        "package p; public interface B { void f(int a); }",
        Language::Java,
    );
    let use_site = "import p.B;
interface A {
  /** {@link B#f(int)} {@link #own} */
  int X = 1;
  void own();
}";
    let (file, _) = db.add_file_at("A.java", use_site, Language::Java);
    db.seal_workspace();
    let of_b = |target| [("B#f(int)", target), ("#own", "method A.own()")];
    assert_in(&db, file, &of_b("method B.f(a)"));

    db.set_file_text(
        other,
        "package p; public interface B { void f(long a, long b); }",
    );
    assert_in(&db, file, &of_b("unresolved"));

    db.set_file_text(file, &use_site.replace("import p.B;", ""));
    assert_in(&db, file, &of_b("not in scope"));

    db.set_file_text(file, &use_site.replace("void own();", "void mine();"));
    let none = [("B#f(int)", "unresolved"), ("#own", "unresolved")];
    assert_in(&db, file, &none);
}

/// So do those of a class that a body declares, whose members only the body
/// holds.
#[test]
fn targets_follow_edits_of_a_class_in_a_body() {
    let source = "class A {
  void f() {
    class In {
      void m(int a) {}
    }
    class Use {
      /** {@link In#m(int)} {@link In#m(String)} {@link In#k} */
      int x;
    }
  }
}";
    let (mut db, file) = workspace("A.java", source, &[]);
    let of_in = |int, string, k| [("In#m(int)", int), ("In#m(String)", string), ("In#k", k)];
    let missing = "unresolved";
    assert_in(&db, file, &of_in("local m at line 4", missing, missing));

    let two = source.replace("(int a) {}", "(int a) {}\n      void m(String b) {} int k;");
    db.set_file_text(file, &two);
    let all = of_in(
        "local m at line 4",
        "local m at line 5",
        "local k at line 5",
    );
    assert_in(&db, file, &all);

    db.set_file_text(file, &two.replace("class In {", "class In2 {"));
    let none = "not in scope";
    assert_in(&db, file, &of_in(none, none, none));
}
