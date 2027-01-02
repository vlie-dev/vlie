// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class files the analysis of one Java file completes, by each place a
//! source file can name or reach a class.

use std::sync::Arc;

use vlie_analysis_compilation::class_files::{binary_name, class_files_completed};
use vlie_salsa::{ClasspathInput, Compilation, JarEntry};

use crate::class_dirs::{Archives, ClassFile, Method, Note, PUBLIC, STATIC, Value};
use crate::project::{Project, compilation_id, reading};

/// A library of package `p`: classes, interfaces and annotation interfaces
/// that lead nowhere else, and one class for each way to lead on.
fn library(archives: &Archives) -> JarEntry {
    let leading_nowhere = [
        ClassFile::class("p/A")
            .method(Method::new("make", "()Lp/B;", PUBLIC | STATIC))
            .method(Method::new("none", "()V", PUBLIC | STATIC))
            .field("value", "I", PUBLIC | STATIC),
        ClassFile::class("p/B"),
        ClassFile::class("p/E"),
        ClassFile::interface("p/I"),
        ClassFile::interface("p/J"),
    ];
    let annotations = ["p/N1", "p/N2", "p/N3", "p/N4", "p/N5"].map(ClassFile::annotation);
    let inner = Note("p/N3", vec![("s", Value::Text(""))]);
    let around = Note("p/N2", vec![("n", Value::Nested(inner))]);
    let leading_on = [
        ClassFile::class("p/Child")
            .extends("p/Parent")
            .implements("p/I"),
        ClassFile::class("p/Parent").implements("p/J"),
        ClassFile::class("p/Out"),
        ClassFile::class("p/Out$In"),
        ClassFile::class("p/Valued").note(Note("p/N1", vec![("s", Value::Text("text"))])),
        ClassFile::class("p/Marked").note(Note("p/N1", vec![])),
        ClassFile::class("p/Around").method(Method::new("m", "()V", PUBLIC).note(around)),
    ];
    archives.classes(
        "lib",
        &[&leading_nowhere[..], &annotations, &leading_on].concat(),
    )
}

/// The classes of package `p` the file at `path` completes.
fn completed(project: &Project, path: &str) -> Vec<String> {
    let db = project.db.db();
    class_files_completed(db, project.file(path))
        .iter()
        .map(|class| binary_name(db, *class))
        .filter(|name| name.starts_with("p."))
        .collect()
}

/// Asserts that each source, the one file of a compilation, completes the
/// classes of package `p` beside it.
#[track_caller]
fn expect(cases: &[(&str, &[&str])]) {
    let archives = Archives::new();
    let library = library(&archives);
    for (source, expected) in cases {
        let project = Project::new(&[("app/main/U.java", source)])
            .archive_class_path(&archives, std::slice::from_ref(&library));
        assert_eq!(
            completed(&project, "app/main/U.java"),
            *expected,
            "{source}"
        );
    }
}

/// `TypeEnter` and `MemberEnter` complete each class the header or a member
/// of a class names.
#[test]
fn each_type_a_declaration_names_is_completed() {
    expect(&[
        ("class U { p.A a; }", &["p.A"]),
        ("class U { p.A[][] a; }", &["p.A"]),
        ("class U { int a; }", &[]),
        ("class U { p.Nowhere a; }", &[]),
        ("class U { p.B b; p.A a; p.B c; }", &["p.A", "p.B"]),
        (
            "class U extends p.A implements p.I, p.J {}",
            &["p.A", "p.I", "p.J"],
        ),
        ("interface U extends p.I {}", &["p.I"]),
        (
            "class U { p.A m(p.B b) throws p.E { throw null; } }",
            &["p.A", "p.B", "p.E"],
        ),
        ("class U { U(p.A a) throws p.E {} }", &["p.A", "p.E"]),
        ("record U(p.A a) {}", &["p.A"]),
        ("class U { class V { class W { p.A a; } } }", &["p.A"]),
        ("enum U { X; p.A a; }", &["p.A"]),
    ]);
}

#[test]
fn each_part_of_a_written_type_is_completed() {
    expect(&[
        ("class U<T> { U<p.A> a; }", &["p.A"]),
        ("class U<T> { U<U<p.A[]>> a; }", &["p.A"]),
        (
            "class U<T> { U<? extends p.A> a; U<? super p.B> b; }",
            &["p.A", "p.B"],
        ),
        ("class U<T> { U<?> a; }", &[]),
        (
            "class U<T> { class V<S> {} U<p.A>.V<p.B> a; }",
            &["p.A", "p.B"],
        ),
    ]);
}

/// The bounds of a type parameter are completed with its declaration, as
/// javac 27 shows for a bound whose class file is of a newer version.
#[test]
fn the_bounds_of_type_parameters_are_completed() {
    expect(&[
        ("class U<T extends p.A> {}", &["p.A"]),
        (
            "class U<T extends p.A & p.I & p.J> {}",
            &["p.A", "p.I", "p.J"],
        ),
        ("class U { <T extends p.I> void m() {} }", &["p.I"]),
        ("class U { <T extends p.I> U() {} }", &["p.I"]),
        ("class U<T> { class V<S extends U<p.A>> {} }", &["p.A"]),
        ("class U<T> {}", &[]),
    ]);
}

/// JLS 6.4.1: within its declaration a type parameter shadows a class of the
/// same name, here one of the file's own package.
#[test]
fn a_name_a_type_parameter_declares_is_no_class() {
    expect(&[
        ("package p; class U { A a; }", &["p.A"]),
        ("package p; class U<A> { A a; U<A[]> b; }", &[]),
        (
            "package p; class U { <A> A m(A a) throws A { return a; } }",
            &[],
        ),
        ("package p; class U { <A> U(A a) {} }", &[]),
        ("package p; class U { <T extends A, A> void m() {} }", &[]),
        // A qualified name and another member's are not in its scope.
        ("package p; class U { <A> void m(p.A a) {} }", &["p.A"]),
        (
            "package p; class U { <A> void m() {} void n(A a) {} }",
            &["p.A"],
        ),
    ]);
}

/// `Annotate.attributeAnnotation` completes the interface of an annotation
/// wherever it is written.
#[test]
fn the_interface_of_each_annotation_is_completed() {
    expect(&[
        ("@p.N1 class U {}", &["p.N1"]),
        (
            "class U { @p.N1 int a; @p.N2 void m() {} @p.N3 U() {} }",
            &["p.N1", "p.N2", "p.N3"],
        ),
        (
            "class U { void m(@p.N1 int a) {} U(@p.N2 int a) {} }",
            &["p.N1", "p.N2"],
        ),
        (
            "class U<@p.N1 T> { <@p.N2 S> void m() {} }",
            &["p.N1", "p.N2"],
        ),
        (
            "class U { java.util.List<@p.N1 String> a; int @p.N2 [] b; }",
            &["p.N1", "p.N2"],
        ),
        ("enum U { @p.N1 X }", &["p.N1"]),
        ("class U { @p.N1 class V {} }", &["p.N1"]),
        ("import p.N1; class U { @N1 int a; @N1 int b; }", &["p.N1"]),
        ("class U { @p.Nowhere int a; }", &[]),
    ]);
}

/// `TypeEnter` attributes the qualifier of every import: a class for a
/// member import, and a package, which completes none of its classes.
#[test]
fn an_import_completes_the_class_it_names() {
    expect(&[
        ("import p.A; class U {}", &["p.A"]),
        ("import p.*; class U {}", &[]),
        ("import p.Out.In; class U {}", &["p.Out", "p.Out$In"]),
        ("import p.Out.*; class U {}", &["p.Out"]),
        ("import static p.A.make; class U {}", &["p.A"]),
        ("import static p.A.*; class U {}", &["p.A"]),
        (
            "import p.Nowhere; import static p.Nowhere.*; class U {}",
            &[],
        ),
        ("import module p; class U {}", &[]),
    ]);
}

/// The types of the expressions of a body, and the classes that declare the
/// members it uses.
#[test]
fn a_body_completes_the_types_and_member_owners_inference_records() {
    expect(&[
        ("class U { Object a = new p.A(); }", &["p.A"]),
        ("class U { Object a = new p.A[0]; }", &["p.A"]),
        ("class U { void m() { p.A.none(); } }", &["p.A"]),
        ("class U { void m() { p.A.make(); } }", &["p.A", "p.B"]),
        ("class U { int a = p.A.value; }", &["p.A"]),
        (
            "import static p.A.make; class U { Object a = make(); }",
            &["p.A", "p.B"],
        ),
        (
            "class U { Object m() { return (p.I & p.J) null; } }",
            &["p.I", "p.J"],
        ),
        ("class U<T> { void m() { new U<p.A>(); } }", &["p.A"]),
        ("class U<T> { void m() { new U<U<p.A[]>>(); } }", &["p.A"]),
        ("class U { void m() {} }", &[]),
    ]);
}

/// `ClassFinder.complete` completes the classes that enclose a class file's
/// class, `ClassReader` its supertypes, and the annotations of a class file
/// the interfaces they give an element value.
#[test]
fn a_class_file_completes_what_it_leads_to() {
    expect(&[
        (
            "class U { p.Child a; }",
            &["p.Child", "p.I", "p.J", "p.Parent"],
        ),
        ("class U { p.Out.In a; }", &["p.Out", "p.Out$In"]),
        ("class U { p.Valued a; }", &["p.N1", "p.Valued"]),
        // An annotation that gives no value asks for no element.
        ("class U { p.Marked a; }", &["p.Marked"]),
        ("class U { p.Around a; }", &["p.Around", "p.N2", "p.N3"]),
    ]);
}

/// A type as deep as a generated one is walked and not recursed into.
#[test]
fn a_deeply_nested_type_is_walked_to_its_end() {
    const DEPTH: usize = 150;
    let nested = format!("{}p.A{}", "U<".repeat(DEPTH), ">".repeat(DEPTH));
    expect(&[
        (&format!("class U<T> {{ {nested} a; }}"), &["p.A"]),
        (
            &format!("class U<T> {{ void m() {{ new {nested}(); }} }}"),
            &["p.A"],
        ),
    ]);
}

/// ADR-0695: javac reads a class from its class file when another
/// compilation compiles it, another module's or the main one's for a test,
/// and every Kotlin class, which kotlinc compiles first.
#[test]
fn a_source_class_is_a_class_file_to_every_other_compilation() {
    let class = |name: &str| format!("package p; public class {name} {{}}");
    let project = Project::new(&[
        ("app/main/Own.java", &class("Own")),
        ("app/main/Kot.kt", "package p\nclass Kot"),
        (
            "app/main/Use.java",
            "class Use { p.Own a; p.Kot b; p.Lib c; }",
        ),
        (
            "app/test/Test.java",
            "class Test { p.Own a; p.Kot b; p.Lib c; }",
        ),
        ("lib/main/Lib.java", &class("Lib")),
        ("lib/main/Use.java", "class Near { p.Lib c; }"),
    ])
    .modules(&[("app", &["lib"]), ("lib", &[])])
    .compilations(&[
        (
            "app/main",
            Compilation {
                depends_on: vec![compilation_id("lib/main")],
                ..Compilation::default()
            },
        ),
        (
            "app/test",
            Compilation {
                depends_on: vec![compilation_id("app/main"), compilation_id("lib/main")],
                ..Compilation::default()
            },
        ),
        ("lib/main", Compilation::default()),
    ]);
    assert_eq!(completed(&project, "app/main/Use.java"), ["p.Kot", "p.Lib"]);
    assert_eq!(
        completed(&project, "app/test/Test.java"),
        ["p.Kot", "p.Lib", "p.Own"]
    );
    assert!(completed(&project, "lib/main/Use.java").is_empty());
}

/// The supertypes of a class of the same compilation belong to the file that
/// declares it, which records them.
#[test]
fn a_class_read_from_source_leads_to_nothing() {
    let archives = Archives::new();
    let project = Project::new(&[
        ("app/main/Use.java", "class Use { V v; }"),
        ("app/main/V.java", "class V extends p.Child {}"),
    ])
    .archive_class_path(&archives, &[library(&archives)]);
    assert!(completed(&project, "app/main/Use.java").is_empty());
    assert_eq!(
        completed(&project, "app/main/V.java"),
        ["p.Child", "p.I", "p.J", "p.Parent"]
    );
}

#[test]
fn a_kotlin_file_completes_no_class_file_of_javac() {
    let archives = Archives::new();
    let project = Project::new(&[("app/main/U.kt", "class U { val a: p.A? = null }")])
        .archive_class_path(&archives, &[library(&archives)]);
    let classes = class_files_completed(project.db.db(), project.file("app/main/U.kt"));
    assert!(classes.is_empty());
}

/// An edit of another file leaves the answer as it is, and each input the
/// answer reads changes it: the file's own text, the class path and the
/// compilation the file belongs to.
#[test]
fn the_completed_classes_follow_the_text_the_class_path_and_the_compilation() {
    use salsa::Setter as _;

    const USE: &str = "app/main/Use.java";
    let archives = Archives::new();
    let library = library(&archives);
    let other = archives.classes("other", &[ClassFile::class("p/A").implements("p/I")]);
    let mut project = Project::new(&[
        (USE, "class Use { p.A a; }"),
        (
            "app/main/Other.java",
            "class Other { void m() { int a = 1; } }",
        ),
    ])
    .archive_class_path(&archives, &[library.clone(), other.clone()])
    .compilations(&[("app/main", reading(&[&library]))]);
    let query = ["class_files_completed"];
    assert_eq!(completed(&project, USE), ["p.A"]);

    project.edit(
        "app/main/Other.java",
        "class Other { void m() { int a = 2; } }",
    );
    let (classes, ran) = project.executed(&query, |project| completed(project, USE));
    assert_eq!(classes, ["p.A"]);
    assert!(ran.is_empty(), "another file's body decides nothing here");

    project.edit(USE, "class Use { p.B b; }");
    let (classes, ran) = project.executed(&query, |project| completed(project, USE));
    assert_eq!(classes, ["p.B"]);
    assert_eq!(ran, query);

    project.edit(USE, "class Use { p.A a; }");
    let compilations = project.db.db().file_compilations().unwrap();
    let reordered = [(compilation_id("app/main"), reading(&[&other, &library]))];
    compilations
        .set_compilations(project.db.db_mut())
        .to(reordered.into());
    assert_eq!(
        completed(&project, USE),
        ["p.A", "p.I"],
        "another copy comes first"
    );

    let pool: ClasspathInput = project.db.db().classpath().unwrap();
    pool.set_jars(project.db.db_mut()).to(Arc::default());
    assert!(completed(&project, USE).is_empty());
}
