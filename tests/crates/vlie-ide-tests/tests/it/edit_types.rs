// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::{JavaVersion, TargetVersions};
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

mod identity;
mod kotlin;

use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_source_generation::types::{
    Scope, Slot, TypeWriter, Unrepresentable, import_edit, type_node,
};

/// The classes every case can name.
const JAVA_STUBS: &[&str] = &[
    "package java.lang; public class Object {}",
    "package java.lang; public final class String {}",
    "package java.lang; public class Number {}",
    "package java.lang; public final class Integer extends Number {}",
    "package java.lang; public @interface Override {}",
    "package java.util; public interface List<E> {}",
    "package java.util; public class ArrayList<E> implements List<E> {}",
    "package java.util; public interface Map<K, V> { interface Entry<K, V> {} }",
    "package java.awt; public class List {}",
];

/// A file under test: `/*<*/` and `/*>*/` hold the expression whose type is
/// written, and `/*^*/` marks where it goes.
struct Case {
    db: TestDb,
    file: SourceFile,
}

impl Case {
    fn java(others: &[&str], main: &str) -> Self {
        let mut db = TestDb::new();
        for text in JAVA_STUBS.iter().chain(others) {
            db.add_java(text);
        }
        let file = db.add_java(main).0;
        db.seal_workspace();
        Self { db, file }
    }

    fn kotlin(java: &[&str], kotlin: &[&str], main: &str) -> Self {
        let mut db = TestDb::new();
        for text in JAVA_STUBS.iter().chain(java) {
            db.add_java(text);
        }
        for text in kotlin {
            db.add_kotlin(text);
        }
        let file = db.add_kotlin(main).0;
        db.seal_workspace();
        Self { db, file }
    }

    fn marker(&self, marker: &str) -> Option<usize> {
        self.file.content(self.db.db()).find(marker)
    }

    fn ty(&self) -> vlie_type_model::Type<'_> {
        let start = self.marker("/*<*/").expect("start marker") + "/*<*/".len();
        let end = self.marker("/*>*/").expect("end marker");
        let range = TextRange::new(
            TextSize::try_from(start).expect("offset"),
            TextSize::try_from(end).expect("offset"),
        );
        vlie_ide_symbol_queries::expression_types::expression_type(self.db.db(), self.file, range)
            .expect("an expression type")
    }

    fn at(&self) -> TextSize {
        TextSize::try_from(self.marker("/*^*/").expect("place marker")).expect("offset")
    }

    fn write(&self, slot: Slot) -> Result<(String, Vec<String>), Unrepresentable> {
        let scope = Scope {
            at: self.at(),
            slot,
        };
        type_node(self.db.db(), self.file, scope, self.ty()).map(|node| {
            (
                node.syntax.syntax().text().to_string(),
                node.imports.iter().map(ToString::to_string).collect(),
            )
        })
    }

    fn set_java_release(&mut self, release: u8) {
        let target = TargetVersions {
            java: JavaVersion(release),
            ..Default::default()
        };
        self.set_target(target);
    }

    fn set_target(&mut self, target: TargetVersions) {
        let id = self.file.file_id(self.db.db());
        let versions = vlie_salsa::LanguageVersions::new(
            self.db.db(),
            std::iter::once((id, target)).collect(),
            Default::default(),
        );
        self.db.db_mut().set_language_versions(versions);
    }
}

fn written(text: &str) -> Result<(String, Vec<String>), Unrepresentable> {
    Ok((text.to_owned(), Vec::new()))
}

fn imported(text: &str, import: &str) -> Result<(String, Vec<String>), Unrepresentable> {
    Ok((text.to_owned(), vec![import.to_owned()]))
}

/// A class whose `get()` returns `result`, in package `lib`.
fn source(result: &str) -> String {
    format!(
        "package lib; public class Source {{ public static {result} get() {{ return null; }} }}"
    )
}

/// A Java file that types `lib.Source.get()`, with `header` before the class
/// and `members` in it.
fn java_case(result: &str, header: &str, members: &str) -> Case {
    let text = format!(
        "package p;\n{header}\nclass C {{ {members} void f() {{ /*^*/ Object o = /*<*/lib.Source.get()/*>*/; }} }}"
    );
    Case::java(&[&source(result)], &text)
}

#[test]
fn java_types_take_the_simple_name_that_resolves() {
    for (result, header, expected) in [
        ("java.lang.String", "", "String"),
        (
            "java.util.List<java.lang.String>",
            "import java.util.List;",
            "List<String>",
        ),
        (
            "java.util.List<? extends java.lang.Number>",
            "import java.util.*;",
            "List<? extends Number>",
        ),
        (
            "java.util.List<? super java.lang.Integer>",
            "import java.util.List;",
            "List<? super Integer>",
        ),
        ("java.util.List<?>", "import java.util.List;", "List<?>"),
        ("int[][]", "", "int[][]"),
        ("java.lang.String[]", "", "String[]"),
        (
            "java.util.Map.Entry<java.lang.String, java.lang.Integer>",
            "import java.util.Map.Entry;",
            "Entry<String, Integer>",
        ),
    ] {
        let case = java_case(result, header, "");
        assert_eq!(case.write(Slot::Other), written(expected), "{result}");
    }
}

#[test]
fn java_types_with_free_names_are_imported() {
    for (result, expected, import) in [
        (
            "java.util.ArrayList<java.lang.String>",
            "ArrayList<String>",
            "java.util.ArrayList",
        ),
        (
            "java.util.Map.Entry<java.lang.String, java.lang.String>",
            "Entry<String, String>",
            "java.util.Map.Entry",
        ),
    ] {
        let case = java_case(result, "", "");
        assert_eq!(
            case.write(Slot::Other),
            imported(expected, import),
            "{result}"
        );
    }

    let case = java_case("java.util.List<java.lang.String>", "", "");
    let options = FormatOptions::default();
    let imports = ["java.util.List".into()];
    let (range, text) =
        import_edit(case.db.db(), case.file, &imports, &options).expect("an import edit");
    let mut source = case.file.content(case.db.db()).to_string();
    source.replace_range(std::ops::Range::<usize>::from(range), &text);
    assert!(
        source.starts_with("package p;\n\nimport java.util.List;\n"),
        "{source}"
    );
}

#[test]
fn java_types_are_qualified_when_the_name_is_taken() {
    for (header, members) in [
        ("", "class List {}"),
        ("", "static <List> void g() {} class List {}"),
        ("import java.awt.List;", ""),
        ("import java.awt.*;", ""),
    ] {
        let case = java_case("java.util.List<java.lang.String>", header, members);
        assert_eq!(
            case.write(Slot::Other),
            written("java.util.List<String>"),
            "{header}{members}"
        );
    }
}

#[test]
fn java_types_are_qualified_under_local_and_inherited_shadows() {
    let base = "package p; public class Base { public static class List {} }";
    for main in [
        "package p; class C extends Base { void f() { /*^*/ Object o = /*<*/lib.Source.get()/*>*/; } }",
        "package p; class C { void f() { class List {} /*^*/ Object o = /*<*/lib.Source.get()/*>*/; } }",
        "package p; class C<List> { void f() { /*^*/ Object o = /*<*/lib.Source.get()/*>*/; } }",
        "package p; class C { <List> void f() { /*^*/ Object o = /*<*/lib.Source.get()/*>*/; } }",
        "package p; class C { Object a = new Base() { void f() { /*^*/ Object o = /*<*/lib.Source.get()/*>*/; } }; }",
    ] {
        let case = Case::java(&[base, &source("java.util.List<java.lang.String>")], main);
        assert_eq!(
            case.write(Slot::Other),
            written("java.util.List<String>"),
            "{main}"
        );
    }
}

#[test]
fn java_types_that_no_spelling_reaches_are_refused() {
    let case = java_case(
        "java.util.List<java.lang.String>",
        "",
        "class List {} class java {}",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::Shadowed));

    let case = Case::java(
        &[
            "package lib; class Hidden {}",
            "package lib; public class Source { public static Hidden get() { return null; } }",
        ],
        "package p; class C { void f() { /*^*/ Object o = /*<*/lib.Source.get()/*>*/; } }",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::Inaccessible));
}

#[test]
fn java_two_classes_of_one_name_import_only_the_first() {
    let case = java_case(
        "java.util.Map<java.util.List<java.lang.String>, java.awt.List>",
        "",
        "",
    );
    let db = case.db.db();
    assert_eq!(
        case.write(Slot::Other)
            .map(|(text, imports)| (text, imports.len())),
        Ok(("Map<List<String>, java.awt.List>".to_owned(), 2))
    );
    let mut writer = TypeWriter::new(db, case.file, case.at());
    writer.write(case.ty(), Slot::Other).expect("written");
    writer.write(case.ty(), Slot::Other).expect("written again");
    assert_eq!(writer.imports(), ["java.util.Map", "java.util.List"]);
}

#[test]
fn java_inner_classes_write_their_outer_arguments() {
    let outer = "package lib; public class Outer<T> { public class Inner<U> {} public static class Nested {} }";
    for (result, expected) in [
        (
            "Outer<java.lang.String>.Inner<java.lang.Integer>",
            "Outer<String>.Inner<Integer>",
        ),
        ("Outer.Nested", "Nested"),
    ] {
        let import = if expected == "Nested" {
            "lib.Outer.Nested"
        } else {
            "lib.Outer"
        };
        let main =
            "package p; class C { void f() { /*^*/ Object o = /*<*/lib.Source.get()/*>*/; } }";
        let case = Case::java(&[outer, &source(result)], main);
        assert_eq!(
            case.write(Slot::Other),
            imported(expected, import),
            "{result}"
        );
    }
}

#[test]
fn java_type_variables_need_their_declaration_in_scope() {
    let in_scope = Case::java(
        &[],
        "package p; class C<T> { T t; void f() { /*^*/ Object o = /*<*/t/*>*/; } }",
    );
    assert_eq!(in_scope.write(Slot::Other), written("T"));

    let method = Case::java(
        &[],
        "package p; class C { <T> void f(T t) { /*^*/ Object o = /*<*/t/*>*/; } }",
    );
    assert_eq!(method.write(Slot::Other), written("T"));

    for main in [
        "package p; class C { <T> void f(T t) { Object o = /*<*/t/*>*/; } /*^*/ void g() {} }",
        "package p; class C<T> { T t; void f() { Object o = /*<*/t/*>*/; } static void g() { /*^*/ } }",
        "package p; class C { <T> void f(T t) { Object o = /*<*/t/*>*/; } <T> void g() { /*^*/ } }",
    ] {
        let case = Case::java(&[], main);
        assert_eq!(
            case.write(Slot::Other),
            Err(Unrepresentable::OutOfScope),
            "{main}"
        );
    }
}

#[test]
fn java_local_classes_are_named_only_in_their_scope() {
    let case = Case::java(
        &[],
        "package p; class C { void f() { class L {} /*^*/ Object o = /*<*/new L()/*>*/; } }",
    );
    assert_eq!(case.write(Slot::Other), written("L"));

    let case = Case::java(
        &[],
        "package p; class C { void f() { class L {} Object o = /*<*/new L()/*>*/; } void g() { /*^*/ } }",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::OutOfScope));
}

#[test]
fn java_captures_are_their_bounds() {
    for (members, expr, expected) in [
        (
            "java.util.List<? extends java.lang.Number> list;",
            "first(list)",
            "Number",
        ),
        (
            "java.util.List<? super java.lang.Integer> list;",
            "first(list)",
            "Object",
        ),
        ("java.util.List<?> list;", "same(list)", "List<?>"),
        (
            "java.util.List<? extends java.lang.Number> list;",
            "same(list)",
            "List<? extends Number>",
        ),
        ("Node<?> node;", "id(node)", "Node<? extends Node<?>>"),
    ] {
        let text = format!(
            "package p; import java.util.List; class C {{ static class Node<T extends Node<T>> {{}} static <T> T id(T t) {{ return t; }} {members} <T> T first(List<T> l) {{ return null; }} <T> List<T> same(List<T> l) {{ return l; }} void f() {{ /*^*/ Object o = /*<*/{expr}/*>*/; }} }}"
        );
        let case = Case::java(&[], &text);
        assert_eq!(
            case.write(Slot::Other),
            written(expected),
            "{members} {expr}"
        );
    }
}

#[test]
fn java_refuses_what_no_source_names() {
    let intersection = Case::java(
        &[
            "package lib; public interface A {}",
            "package lib; public interface B {}",
        ],
        "package p; import lib.*; class C { <T extends A & B> T get() { return null; } <T extends Object & A> void g(T t) {} void f(boolean b, X x, Y y) { /*^*/ Object o = /*<*/b ? x : y/*>*/; } static class X implements A, B {} static class Y implements A, B {} }",
    );
    assert_eq!(
        intersection.write(Slot::Other),
        Err(Unrepresentable::Intersection)
    );

    for (expr, refusal) in [
        ("new Object() {}", Unrepresentable::Anonymous),
        ("null", Unrepresentable::NotDenotable),
        ("run()", Unrepresentable::Void),
    ] {
        let text = format!(
            "package p; class C {{ void run() {{}} void f() {{ /*^*/ /*<*/{expr}/*>*/; }} }}"
        );
        let mut case = Case::java(&[], &text);
        case.set_java_release(17);
        for slot in [Slot::Other, Slot::Local] {
            assert_eq!(case.write(slot), Err(refusal), "{expr}");
        }
    }
}

#[test]
fn java_var_depends_on_the_release_and_the_slot() {
    let mut case = java_case("java.util.List<java.lang.String>", "", "");
    for (release, slot, expected) in [
        (8, Slot::Local, imported("List<String>", "java.util.List")),
        (10, Slot::Local, written("var")),
        (21, Slot::Local, written("var")),
        (21, Slot::Other, imported("List<String>", "java.util.List")),
    ] {
        case.set_java_release(release);
        assert_eq!(case.write(slot), expected, "Java {release} {slot:?}");
    }
}

#[test]
fn java_writes_a_kotlin_type_as_java_reads_it() {
    let kotlin = "package lib\nclass Source { fun list(): List<Int> = TODO()\n fun count(): Int = 0\n fun ints(): IntArray = TODO() }";
    let collections = "package kotlin.collections\ninterface List<out E>";
    for (call, expected) in [
        ("list()", "List<Integer>"),
        ("count()", "int"),
        ("ints()", "int[]"),
    ] {
        let mut db = TestDb::new();
        for text in JAVA_STUBS {
            db.add_java(text);
        }
        db.add_kotlin(collections);
        db.add_kotlin(kotlin);
        let main = format!(
            "package p; import java.util.List; class C {{ void f(lib.Source s) {{ /*^*/ Object o = /*<*/s.{call}/*>*/; }} }}"
        );
        let file = db.add_java(&main).0;
        db.seal_workspace();
        let case = Case { db, file };
        assert_eq!(case.write(Slot::Other), written(expected), "{call}");
    }
}

/// A Kotlin file that types `lib.get()`, which returns `result`, with
/// `header` before the function.
fn kotlin_case(result: &str, header: &str) -> Case {
    let library = format!("package lib\nclass Box<T>\nfun get(): {result} = TODO()");
    let main =
        format!("package p\nimport lib.get\n{header}\nfun f() {{ /*^*/ val x = /*<*/get()/*>*/ }}");
    Case::kotlin(&[], &[&library], &main)
}
