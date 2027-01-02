// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation_java::doc_comment::MissingDocumentationCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::TestDb;

use super::{at, check, enable, findings, fixture, kinds};

#[test]
fn each_missing_default_constructor_is_reported_but_records_and_enums_are_exempt() {
    let source = "/** Outer. */ class A { /** Inner. */ class B {}\n\
                  /** Explicit. */ class C { /** Constructor. */ C() {} }\n\
                  /** Enum. */ enum E { /** E. */ E }\n\
                  /** Record. */ record R() {} }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [K::DocDefaultConstructor, K::DocDefaultConstructor]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["class", "class"]
    );
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class A").unwrap()
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("class B").unwrap()
    );
}

#[test]
fn anonymous_field_class_has_an_undocumented_default_constructor() {
    let source = "/** A. */ interface A { /** Field. */ Object x = new Object() {}; }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocDefaultConstructor]);
    assert_eq!(at(source, &found[0]), "{");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("{};").unwrap()
    );
}

#[test]
fn default_constructor_documentation_revalidates_each_nested_class_after_edits() {
    let source = "/** Outer. */ class Outer { /** Inner. */ class Inner {} }";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocDefaultConstructor]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocDefaultConstructor; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("class Outer").unwrap(),
            source.find("class Inner").unwrap()
        ]
    );
    let changed =
        "/** Outer. */ class Outer { /** Constructor. */ Outer() {} /** Inner. */ class Inner {} }";
    db.set_file_text(file, changed);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocDefaultConstructor]);
    assert_eq!(
        usize::from(found[0].range.start()),
        changed.find("class Inner").unwrap()
    );
    db.set_file_text(
        file,
        "/** Outer. */ class Outer { Outer() {} class Inner { Inner(int value) {} } }",
    );
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
}

#[test]
fn default_constructor_warnings_apply_to_abstract_and_private_classes_but_not_annotations_or_enum_bodies()
 {
    let source = "/** Root. */ public class Root {\n\
                  /** Ctor. */ public Root() {}\n\
                  /** Abstract. */ public abstract static class AbstractInner {}\n\
                  /** Private. */ private static class PrivateInner {}\n\
                  /** Package. */ static class PackageInner {}\n\
                  /** Annotation. */ public @interface Mark {}\n\
                  /** Interface. */ public interface Contract {}\n\
                  /** Record. */ public record Item() {}\n\
                  /** Enum. */ public enum Kind { /** Constant. */ ONE { /** Extra. */ void extra() {} } }\n\
                  }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocDefaultConstructor; 3]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        [
            source.find("class AbstractInner").unwrap(),
            source.find("class PrivateInner").unwrap(),
            source.find("class PackageInner").unwrap(),
        ]
    );
}

#[test]
fn parameter_documentation_is_partitioned_by_value_or_type_parameter() {
    let source = "/** A. */ interface A<T> {\n\
                  /** Run.\n * @param x documented\n */ static <U> void run(int x, U y) {}\n\
                  /** R. */ record R(int z) {} }";
    let found = findings(source, MissingDocumentationCheck);
    assert!(found.iter().all(|d| d.kind == K::DocMissingParam));
    assert_eq!(
        found
            .iter()
            .map(|d| (at(source, d), d.args[0].as_str()))
            .collect::<Vec<_>>(),
        [
            ("interface", "<T>"),
            ("run", "<U>"),
            ("run", "y"),
            ("record", "z")
        ]
    );
}

#[test]
fn complete_parameter_tags_and_inherited_comments_need_no_more_tags() {
    for source in [
        "/** X.\n * @param <T> Type.\n */ interface A<T> {}",
        "/** A. */ interface A { /** M.\n * @param <T> Type.\n * @param x Value.\n */ static <T> void m(T x) {} }",
        "/** A. */ interface A { /** {@inheritDoc} */ static void m(int x) {} }",
        "/** A. */ interface A { /** */ static void m(int x) {} }",
        "/// R.\n/// @param x Value.\nrecord R(int x) {}",
    ] {
        assert!(
            findings(source, MissingDocumentationCheck).is_empty(),
            "{source}"
        );
    }
}

#[test]
fn record_components_belong_to_record_not_its_canonical_constructor() {
    for ctor in ["R {}", "R(int x) { this.x = x; }"] {
        let source =
            format!("/** R.\n * @param x Value.\n */ record R(int x) {{ /** Builds. */ {ctor} }}");
        assert!(
            findings(&source, MissingDocumentationCheck).is_empty(),
            "{ctor}"
        );
    }
    let source = "/** R.\n * @param x Value.\n */ record R(int x) { /** Builds. */ R(long n) { this((int)n); } }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingParam]);
    assert_eq!(found[0].args[0], "n");
}

#[test]
fn canonical_constructor_documentation_matches_resolved_types_and_names() {
    for (record, constructor, expected) in [
        ("String value", "java.lang.String value", false),
        ("String[] value", "java.lang.String value[]", false),
        ("String... value", "String... value", false),
        ("String... value", "String[] value", false),
        ("String value", "String renamed", true),
        ("Box<String> value", "Box<Integer> value", true),
    ] {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class String {}");
        db.add_java("package java.lang; public class Integer {}");
        db.add_java("class Box<T> {}");
        let source = format!(
            "/** R.\n * @param value Data.\n */ record R({record}) {{ /** Constructor. */ R({constructor}) {{ this.value = null; }} }}"
        );
        let (file, _) = db.add_java(&source);
        db.seal_workspace();
        enable(&mut db, &[K::DocMissingParam]);
        let found = check(&db, file, MissingDocumentationCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::DocMissingParam]
            } else {
                vec![]
            },
            "{source}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), "R");
        }
    }
}

#[test]
fn documentation_parameter_names_are_scoped_to_generic_records_and_noncanonical_constructors() {
    let source = "/** Record.\n * @param <T> type\n * @param x component\n */ record R<T>(T x, int n) { /** Canonical. */ R(T x, int n) { this.x=x; this.n=n; } /** Overload.\n * @param x component\n */ R(T x, long count) { this(x,0); } }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingParam; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["n", "count"]
    );
    assert_eq!(at(source, &found[0]), "record");
    assert_eq!(at(source, &found[1]), "R");
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("R(T x, long").unwrap()
    );
}

#[test]
fn documentation_missing_parameters_exclude_receivers_and_include_variable_arity() {
    let source = "/** Type. */ class A<T> { /** Method.\n * @param value Given\n */ <U> void run(A<T> this, U value, int... rest) {} }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingParam]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingParam; 3]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["<T>", "<U>", "rest"]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["class", "run", "run"]
    );
}

#[test]
fn deprecated_description_exemption_still_requires_parameter_documentation() {
    let source = "/** Type. */ interface A { /** @since 1\n * @deprecated Use another method.\n */ static <T> void run(T value) {} }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingParam; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["<T>", "value"]
    );
    assert!(found.iter().all(|d| at(source, d) == "run"));
}

#[test]
fn documentation_constructor_own_type_parameters_are_checked_independently_of_class_parameters() {
    let source = "/** Type.\n * @param <T> Class type.\n */ class A<T> { /** Constructor.\n * @param <T> Class type, not constructor type.\n * @param value First argument.\n */ <U> A(U value, T other) {} }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingParam; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["<U>", "other"]
    );
    assert!(found.iter().all(|d| at(source, d) == "A"));
}

#[test]
fn receiver_parameter_does_not_require_a_param_tag() {
    let source = "/** A. */ class A { /** Constructor. */ A() {} /** Method. */ void f(A this) {} /** Another.\n * @param n number\n */ void g(A this, int n) {} }";
    assert!(findings(source, MissingDocumentationCheck).is_empty());
}

#[test]
fn record_constructor_documentation_uses_exact_enclosing_instance_types() {
    for (ctor, expected) in [
        ("Box<Left>.Member<Right>", false),
        ("Inherited.Member<Right>", false),
        ("Box<Right>.Member<Right>", true),
    ] {
        let mut db = TestDb::new();
        db.add_java(
            "class Box<T> { class Member<U> {} } class Left {} class Right {} class Inherited extends Box<Left> {}",
        );
        let source = format!(
            "/** R.\n * @param value Data.\n */ record R(Box<Left>.Member<Right> value) {{ /** Constructor. */ R({ctor} value) {{this.value=null;}} }}"
        );
        let (file, _) = db.add_java(&source);
        db.seal_workspace();
        enable(&mut db, &[K::DocMissingParam]);
        let found = check(&db, file, MissingDocumentationCheck);
        assert_eq!(
            kinds(&found),
            if expected {
                vec![K::DocMissingParam]
            } else {
                vec![]
            },
            "{source}"
        );
        if expected {
            assert_eq!(at(&source, &found[0]), "R");
        }
    }
}

#[test]
fn missing_record_component_documentation_revalidates_after_a_component_rename() {
    let source = "/** Record.\n * @param value A value.\n */ record R(int value) {}";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocMissingParam]);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
    db.set_file_text(
        file,
        "/** Record.\n * @param value A value.\n */ record R(int renamed) {}",
    );
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingParam]);
    assert_eq!(found[0].args[0], "renamed");
    db.set_file_text(file, source);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
}
