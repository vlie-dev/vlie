// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation_java::doc_comment::MissingDocumentationCheck;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, enable, findings, fixture, kinds};

#[test]
fn method_override_exemption_follows_changes_to_base_signature() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (base, _) = db.add_java("interface Base { void f(int n); }");
    let (file, _) = db.add_java("/** A. */ interface A extends Base { void f(int n); }");
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
    db.set_file_text(base, "interface Base { void f(long n); }");
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(
        at(
            "/** A. */ interface A extends Base { void f(int n); }",
            &found[0]
        ),
        "f"
    );
}

#[test]
fn unresolved_supertype_exempts_an_instance_method_but_not_static_methods() {
    let source = "/** A. */ interface A extends Missing { void f(); static void g() {} }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(at(source, &found[0]), "g");
}

#[test]
fn override_exemption_compares_generic_substitutions_and_parameter_types() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java("interface Base<T> { void apply(T value); void tag(int value); }");
    let source = "/** C. */ class C implements Base<String> { /** C. */ C() {} public void apply(String value) {} /** @param v Value. */ public void tag(int v) {} public void apply(long value) {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(
        &mut db,
        &[
            K::DocMissingComment,
            K::DocEmptyMainDescription,
            K::DocMissingParam,
        ],
    );
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(at(source, &found[0]), "apply");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("apply(long").unwrap()
    );
}

#[test]
fn anonymous_class_documentation_distinguishes_overrides_and_overloads() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("interface Base { void apply(int count); }");
    let source = "/** C. */ class C { /** C. */ C() {} /** Field. */ Base b = new Base() { public void apply(int count) {} public void apply(long count) {} }; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment, K::DocDefaultConstructor]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [K::DocDefaultConstructor, K::DocMissingComment]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["{", "apply"]
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("apply(long").unwrap()
    );
}

#[test]
fn enum_constant_body_uses_enum_override_signatures() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let source = "/** E. */ enum E { /** C. */ C { public void run(int x) {} public void run(long x) {} }; /** Run.\n * @param x Value.\n */ public void run(int x) {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("run(long").unwrap()
    );
}

#[test]
fn private_methods_require_documentation_even_with_an_unresolved_hierarchy() {
    let source =
        "/** A. */ class A extends Unknown { /** A. */ A() {} private void f() {} void g() {} }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(at(source, &found[0]), "f");
}

#[test]
fn implicit_compact_class_needs_no_class_documentation_or_default_constructor_warning() {
    let source = "/** Entry. */ void main() {}";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocMissingComment, K::DocDefaultConstructor]);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
}

#[test]
fn binary_generic_override_exemption_uses_instantiated_signature() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    let source = "/** C. */ class C implements api.Base<String> { /** C. */ C() {} public void take(String value) {} public void take(int value) {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let base = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Base",
        access_flags: 0x0601,
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        methods: &[ClassMemberSpec {
            name: "take",
            descriptor: "(Ljava/lang/Object;)V",
            signature: Some("(TT;)V"),
            access_flags: 0x0401,
            ..Default::default()
        }],
        ..Default::default()
    });
    install_class_archive(&mut db, "base", &[("api/Base.class", &base)]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("take(int").unwrap()
    );
}

#[test]
fn doclint_ignores_nested_member_types_of_method_local_classes_but_reads_field_nested_types() {
    let source = "/** Outer. */ interface Outer { /** method. */ static void run() { class Local { class Nested {} int value; } } /** field. */ Object x = new Object() { class Visible {} }; }";
    let (mut db, file) = fixture(source);
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("class Visible").unwrap()
    );
}

#[test]
fn missing_documentation_reads_field_initializer_array_elements_but_skips_lambda_bodies() {
    let source = "/** Type. */ class A { /** Constructor. */ A() {} /** Array. */ Object[] items = {new Object(){ int first; }, new Object(){ /** Field. */ int second; }}; /** Action. */ Runnable action = () -> { class Local { int hidden; } }; { Object ignored = new Object(){ int hidden; }; } }";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocMissingComment, K::DocDefaultConstructor]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DocDefaultConstructor,
            K::DocMissingComment,
            K::DocDefaultConstructor
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["{", "first", "{"]
    );
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("{ int first").unwrap()
    );
    assert_eq!(
        usize::from(found[2].range.start()),
        source.find("{ /** Field.").unwrap()
    );
}

#[test]
fn missing_documentation_checks_all_access_levels_for_nonoverriding_members() {
    let source = "/** Type. */ class A { /** Constructor. */ A() {} private void secret() {} void regular() {} protected void inherited() {} public void visible() {} private int state; }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment; 5]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["secret", "regular", "inherited", "visible", "state"]
    );
}

#[test]
fn classfile_override_documentation_exemption_recomputes_when_access_changes() {
    let source = "/** Type. */ class A extends api.Base { /** Constructor. */ A() {} public void run(int x) {} }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (file, _) = db.add_java(source);
    let base = |access_flags| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "api/Base",
            methods: &[ClassMemberSpec {
                name: "run",
                descriptor: "(I)V",
                access_flags,
                ..Default::default()
            }],
            ..Default::default()
        })
    };
    let public = base(0x0001);
    install_class_archive(&mut db, "doc-access", &[("api/Base.class", &public)]);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
    let private = base(0x0002);
    install_class_archive(&mut db, "doc-access", &[("api/Base.class", &private)]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment]);
    assert_eq!(at(source, &found[0]), "run");
    install_class_archive(&mut db, "doc-access", &[("api/Base.class", &public)]);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
}

#[test]
fn nested_record_documentation_override_uses_written_member_index_after_constructors() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public abstract class Record {}");
    db.add_java("interface Base { void apply(int n); }");
    let source = "/** C. */ class C { /** C. */ C() {} /** Field. */ Object field=new Object() { /** R. */ record R(int n) implements Base { /** R. */ R {} public void apply(int n) {} public void apply(long n) {} } }; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["apply"]
    );
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("apply(long").unwrap()
    );
}

#[test]
fn documentation_attachment_revalidates_when_a_shared_field_comment_is_removed() {
    let source =
        "/** C. */ class C { /** Constructor. */ C() {} /** Fields. */ int first, second; }";
    let (mut db, file) = fixture(source);
    enable(&mut db, &[K::DocMissingComment]);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
    let edited = source.replace("/** Fields. */ ", "");
    db.set_file_text(file, &edited);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment; 2]);
    assert_eq!(
        found.iter().map(|d| at(&edited, d)).collect::<Vec<_>>(),
        ["first", "second"]
    );
    db.set_file_text(file, source);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
}

#[test]
fn compact_source_file_checks_top_level_methods_and_exempts_object_overrides() {
    let mut db = TestDb::new();
    db.add_java(
        "package java.lang; public class Object { public String toString() { return null; } }",
    );
    db.add_java("package java.lang; public final class String {}");
    let source = "int count = 1;\n\
                  void main() {}\n\
                  void helper(int step) {}\n\
                  /** @since 1.0 */\n\
                  void emptyMain() {}\n\
                  /** Documented without param. */\n\
                  void missingTag(int limit) {}\n\
                  public String toString() { return \"\"; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(
        &mut db,
        &[
            K::DocMissingComment,
            K::DocDefaultConstructor,
            K::DocEmptyMainDescription,
            K::DocMissingParam,
        ],
    );
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DocMissingComment,
            K::DocMissingComment,
            K::DocMissingComment,
            K::DocEmptyMainDescription,
            K::DocMissingParam,
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["count", "main", "helper", "@", "missingTag"]
    );
    assert_eq!(found[4].args[0], "limit");
}

#[test]
fn compact_source_file_nested_types_and_field_anonymous_classes_track_overrides() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let source = "/** Worker contract. */ interface Worker { /** Work.\n * @param n count\n */ void work(int n); }\n\
                  /** Implementation. */ class Impl implements Worker { /** Ctor. */ Impl() {} public void work(int n) {} public void work(long n) {} }\n\
                  /** Instance. */ Worker instance = new Worker() { public void work(int n) {} public void work(long n) {} };\n\
                  /** Entry. */ void main() {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment, K::DocDefaultConstructor]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DocMissingComment,
            K::DocDefaultConstructor,
            K::DocMissingComment,
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["work", "{", "work"]
    );
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("work(long").unwrap()
    );
    assert_eq!(
        usize::from(found[2].range.start()),
        source.rfind("work(long").unwrap()
    );
}

#[test]
fn doubly_nested_types_inside_anonymous_and_enum_constant_bodies_resolve_overrides() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    db.add_java("interface Task { void execute(int code); }");
    let source = "/** Holder. */ enum Holder {\n\
                  /** Entry. */ ENTRY {\n\
                      /** Outer nested. */ class LevelOne { /** Ctor. */ LevelOne() {}\n\
                          /** Deep nested. */ class LevelTwo implements Task { /** Ctor. */ LevelTwo() {}\n\
                              public void execute(int code) {}\n\
                              public void execute(long code) {}\n\
                          }\n\
                      }\n\
                  };\n\
                  /** Field. */ Object anon = new Object() {\n\
                      /** Outer nested. */ class LevelOne { /** Ctor. */ LevelOne() {}\n\
                          /** Deep nested. */ class LevelTwo implements Task { /** Ctor. */ LevelTwo() {}\n\
                              public void execute(int code) {}\n\
                              public void execute(long code) {}\n\
                          }\n\
                      }\n\
                  };\n\
                  }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingComment; 2]);
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        source
            .match_indices("execute(long")
            .map(|(offset, _)| offset)
            .collect::<Vec<_>>()
    );
}

#[test]
fn multi_level_generic_hierarchy_exempts_substituted_overrides_across_all_missing_codes() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object { public int hashCode() { return 0; } }");
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package java.lang; public final class Integer {}");
    db.add_java("package java.lang; public final class Double {}");
    db.add_java("interface Root<A, B> { void handle(A first, B second); void inspect(B item); }");
    db.add_java("abstract class Mid<X> implements Root<String, X> { Mid() {} }");
    let source = "/** Leaf. */ class Leaf extends Mid<Integer> {\n\
                  /** Ctor. */ Leaf() {}\n\
                  public void handle(String first, Integer second) {}\n\
                  /** @since 1.0 */ public int hashCode() { return 1; }\n\
                  /** No param tag needed on override. */ public void inspect(Integer item) {}\n\
                  /** Overload needs param tags. */ public void handle(String first, Double second) {}\n\
                  }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, MissingDocumentationCheck.codes());
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(kinds(&found), [K::DocMissingParam; 2]);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert!(found.iter().all(|d| {
        usize::from(d.range.start()) == source.find("handle(String first, Double").unwrap()
    }));
}

#[test]
fn fields_inside_anonymous_and_enum_constant_bodies_check_missing_and_empty_descriptions() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let source = "/** Kind. */ enum Kind {\n\
                  /** Item. */ ITEM { int alpha, beta; /** @since 1 */ int gamma; };\n\
                  /** Anon. */ Object anon = new Object() { int delta; /** @since 1 */ int epsilon; };\n\
                  }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::DocMissingComment, K::DocEmptyMainDescription]);
    let found = check(&db, file, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [
            K::DocMissingComment,
            K::DocMissingComment,
            K::DocEmptyMainDescription,
            K::DocMissingComment,
            K::DocEmptyMainDescription,
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["alpha", "beta", "@", "delta", "@"]
    );
}

#[test]
fn constructor_and_static_initializer_anonymous_classes_are_excluded_from_checks() {
    let source = "/** Sample. */ class Sample {\n\
                  static { Object boot = new Object() { int hiddenStaticInit; }; }\n\
                  { Object inst = new Object() { int hiddenInstanceInit; }; }\n\
                  /** Ctor. */ Sample() { Object ctorLocal = new Object() { int hiddenCtor; }; }\n\
                  /** Kept. */ static Object kept = new Object() { int visibleField; };\n\
                  }";
    let found = findings(source, MissingDocumentationCheck);
    assert_eq!(
        kinds(&found),
        [K::DocDefaultConstructor, K::DocMissingComment]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["{", "visibleField"]
    );
}

#[test]
fn incremental_comment_and_visibility_edits_revalidate_missing_diagnostics() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("class Base { void step(int count) {} }");
    let v1 = "/** Child. */ class Child extends Base { /** Ctor. */ Child() {} void step(int count) {} }";
    let (file, _) = db.add_java(v1);
    db.seal_workspace();
    enable(&mut db, MissingDocumentationCheck.codes());
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());

    let v2 = "/** Child. */ class Child extends UnknownBase { /** Ctor. */ Child() {} private void step(int count) {} }";
    db.set_file_text(file, v2);
    assert_eq!(
        kinds(&check(&db, file, MissingDocumentationCheck)),
        [K::DocMissingComment]
    );

    let v3 = "/** Child. */ class Child extends UnknownBase { /** Ctor. */ Child() {} /// @since 1\nprivate void step(int count) {} }";
    db.set_file_text(file, v3);
    assert_eq!(
        kinds(&check(&db, file, MissingDocumentationCheck)),
        [K::DocEmptyMainDescription, K::DocMissingParam]
    );

    let v4 = "/** Child. */ class Child extends UnknownBase { /** Ctor. */ Child() {} /// Steps.\n/// @param count iterations\nprivate void step(int count) {} }";
    db.set_file_text(file, v4);
    assert!(check(&db, file, MissingDocumentationCheck).is_empty());
}
