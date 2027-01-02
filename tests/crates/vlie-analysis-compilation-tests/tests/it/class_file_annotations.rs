// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the class file of a source class holds of its annotations: the enum
//! constants they name, in the order javac and kotlinc write them, and the
//! annotation interfaces they give a value.
//!
//! The order follows a class file javac 27 writes for the same source, as
//! its warnings about a missing constant show: the class, its fields, its
//! constructors and methods, and in each the annotations with `RUNTIME`
//! retention before the others.

use vlie_analysis_compilation::class_files::source_class_notes;
use vlie_salsa::JarEntry;

use crate::class_dirs::{Archives, ClassFile, Method, Note, Value};
use crate::project::Project;

/// Standard annotation declarations in this source-only workspace. Name
/// resolution must identify both the annotation and the retention enum.
pub(crate) const STANDARD_RETENTION: &[(&str, &str)] = &[
    (
        "platform/java/lang/annotation/Retention.java",
        "package java.lang.annotation; public @interface Retention { RetentionPolicy value(); }",
    ),
    (
        "platform/java/lang/annotation/RetentionPolicy.java",
        "package java.lang.annotation; public enum RetentionPolicy { SOURCE, CLASS, RUNTIME }",
    ),
    (
        "platform/kotlin/annotation/Retention.kt",
        "package kotlin.annotation\nannotation class Retention(val value: AnnotationRetention)",
    ),
    (
        "platform/kotlin/annotation/AnnotationRetention.kt",
        "package kotlin.annotation\nenum class AnnotationRetention { SOURCE, BINARY, RUNTIME }",
    ),
];

pub(crate) fn add_standard_retention(db: &mut vlie_salsa::TestDb) {
    for (path, text) in STANDARD_RETENTION {
        let language = if path.ends_with(".kt") {
            vlie_core::Language::Kotlin
        } else {
            vlie_core::Language::Java
        };
        db.add_file_at(path, text, language);
    }
}

/// The package `p` every case reads: an enum class `E`, an annotation
/// interface for each retention and a few shapes of elements.
const PACKAGE: &[(&str, &str)] = &[
    (
        "lib/main/E.java",
        "package p; public enum E { A, B, C, D, F; public static final int K = 1; }",
    ),
    (
        "lib/main/Other.java",
        "package p; public enum Other { A, B }",
    ),
    (
        "lib/main/Box.java",
        "package p; public class Box { public enum In { A } public static final int A = 1; }",
    ),
    (
        "lib/main/Run.java",
        "package p; import java.lang.annotation.*; \
         @Retention(RetentionPolicy.RUNTIME) public @interface Run { E e(); E[] all(); }",
    ),
    (
        "lib/main/Cls.java",
        "package p; import java.lang.annotation.*; \
         @Retention(RetentionPolicy.CLASS) public @interface Cls { E e(); }",
    ),
    (
        "lib/main/Src.java",
        "package p; import java.lang.annotation.*; \
         @Retention(RetentionPolicy.SOURCE) public @interface Src { E e(); }",
    ),
    (
        "lib/main/Plain.java",
        "package p; public @interface Plain { E e(); }",
    ),
    (
        "lib/main/Outer.java",
        "package p; import java.lang.annotation.*; \
         @Retention(RetentionPolicy.RUNTIME) public @interface Outer { Run[] value(); E last(); }",
    ),
];

/// A project of [`PACKAGE`] and the file `text` at `path`.
fn project(path: &str, text: &str) -> Project {
    Project::new(&[STANDARD_RETENTION, PACKAGE, &[(path, text)]].concat())
}

/// The constants the class file of each class of the file at `path` names,
/// as `Class: Interface.Enum.CONSTANT`.
fn constants(project: &Project, path: &str) -> Vec<String> {
    let mut classes: Vec<_> = source_class_notes(project.db.db(), project.file(path)).to_vec();
    classes.sort_by(|(a, _), (b, _)| a.cmp(b));
    classes
        .iter()
        .flat_map(|(class, notes)| {
            let class = class.join("$");
            notes.annotation_enum_constants.iter().map(move |constant| {
                let interface = constant.annotation.as_deref().unwrap_or("default");
                format!(
                    "{class}: {interface} {}.{}",
                    constant.enum_class, constant.constant
                )
            })
        })
        .map(|constant| constant.replace("p.", ""))
        .collect()
}

#[track_caller]
fn expect(path: &str, cases: &[(&str, &[&str])]) {
    for (text, expected) in cases {
        assert_eq!(constants(&project(path, text), path), *expected, "{text}");
    }
}

#[track_caller]
fn expect_java(cases: &[(&str, &[&str])]) {
    expect("lib/main/C.java", cases);
}

#[track_caller]
fn expect_kotlin(cases: &[(&str, &[&str])]) {
    expect("lib/main/C.kt", cases);
}

#[test]
fn each_annotated_declaration_of_a_java_class_is_read() {
    expect_java(&[
        ("package p; @Run(e = E.A) class C {}", &["C: Run E.A"]),
        (
            "package p; class C { @Run(e = E.A) int f; }",
            &["C: Run E.A"],
        ),
        (
            "package p; class C { @Run(e = E.A) void m() {} }",
            &["C: Run E.A"],
        ),
        (
            "package p; class C { @Run(e = E.A) C() {} }",
            &["C: Run E.A"],
        ),
        (
            "package p; class C { void m(@Run(e = E.A) int p) {} }",
            &["C: Run E.A"],
        ),
        (
            "package p; class C { C(@Run(e = E.A) int p) {} }",
            &["C: Run E.A"],
        ),
        ("package p; enum C { @Run(e = E.A) X }", &["C: Run E.A"]),
        (
            "package p; class C { void m() { @Run(e = E.A) int local; } }",
            &[],
        ),
        ("package p; class C { int f; void m() {} }", &[]),
    ]);
}

/// One annotation on several variables of a declaration is one in the
/// source, and each constant a constructor's parameters share with a record's
/// header is written from the header.
#[test]
fn a_declaration_several_members_share_is_read_once() {
    expect_java(&[
        (
            "package p; class C { @Run(e = E.A) int f, g; }",
            &["C: Run E.A"],
        ),
        (
            "package p; class C { @Run(e = E.A) int f, g; @Run(e = E.B) int h; }",
            &["C: Run E.A", "C: Run E.B"],
        ),
        (
            "package p; record C(@Run(e = E.A) int f) {}",
            &["C: Run E.A"],
        ),
    ]);
}

/// An annotation belongs to the class file of the class that encloses it.
#[test]
fn a_nested_class_has_its_own_notes() {
    expect_java(&[(
        "package p; @Run(e = E.A) class C { @Run(e = E.B) class D { @Run(e = E.C) int f; } }",
        &["C: Run E.A", "C$D: Run E.B", "C$D: Run E.C"],
    )]);
}

/// A method before a field in the source comes after it in the class file,
/// as javac 27 reports `B` and then `A` for the second case.
#[test]
fn constants_are_in_the_order_the_class_file_holds_them() {
    expect_java(&[
        (
            "package p; @Run(e = E.C) class C { void m(@Run(e = E.B) int p) {} \
             @Run(e = E.A) int f; }",
            &["C: Run E.C", "C: Run E.A", "C: Run E.B"],
        ),
        (
            "package p; class C { @Run(e = E.A) void m() {} @Run(e = E.B) int f; }",
            &["C: Run E.B", "C: Run E.A"],
        ),
        (
            "package p; class C { void m(@Run(e = E.B) int p) {} @Run(e = E.A) void n() {} }",
            &["C: Run E.B", "C: Run E.A"],
        ),
        (
            "package p; class C { @Run(e = E.A) void m(@Run(e = E.B) int p) {} }",
            &["C: Run E.A", "C: Run E.B"],
        ),
    ]);
}

/// `ClassWriter.writeJavaAnnotations` writes the annotations a running
/// program sees into an attribute of their own, ahead of the rest's.
#[test]
fn runtime_annotations_come_before_the_others_of_a_declaration() {
    expect_java(&[
        (
            "package p; class C { @Cls(e = E.A) @Run(e = E.B) void m() {} }",
            &["C: Run E.B", "C: Cls E.A"],
        ),
        (
            "package p; class C { @Plain(e = E.A) @Run(e = E.B) @Cls(e = E.C) int f; }",
            &["C: Run E.B", "C: Plain E.A", "C: Cls E.C"],
        ),
    ]);
}

/// JLS 9.6.4.2: `CLASS` is the retention of an interface that states none,
/// and an annotation with `SOURCE` retention is in no class file.
#[test]
fn the_retention_of_a_java_interface_decides_whether_its_annotations_are_kept() {
    expect_java(&[
        ("package p; @Src(e = E.A) class C {}", &[]),
        ("package p; @Cls(e = E.A) class C {}", &["C: Cls E.A"]),
        ("package p; @Plain(e = E.A) class C {}", &["C: Plain E.A"]),
        ("package p; @Nowhere(e = E.A) class C {}", &[]),
    ]);
}

/// The value of `@Retention` is read from a class file as from source, and
/// an interface compiled without one has the default.
#[test]
fn a_library_interfaces_retention_is_read_from_its_class_file() {
    let archives = Archives::new();
    let policy = |policy| {
        let value = Value::Enum("java/lang/annotation/RetentionPolicy", policy);
        Note("java/lang/annotation/Retention", vec![("value", value)])
    };
    let interface = |name| ClassFile::annotation(name).method(Method::new("e", "()Lp/E;", 0x0401));
    let library: JarEntry = archives.classes(
        "lib",
        &[
            interface("q/Run").note(policy("RUNTIME")),
            interface("q/Cls").note(policy("CLASS")),
            interface("q/Src").note(policy("SOURCE")),
            interface("q/Plain"),
        ],
    );
    let text = "package p; class C { \
                @q.Src(e = E.A) @q.Plain(e = E.B) @q.Cls(e = E.C) @q.Run(e = E.D) int f; }";
    let project = project("lib/main/C.java", text).archive_class_path(&archives, &[library]);
    assert_eq!(
        constants(&project, "lib/main/C.java"),
        ["C: q.Run E.D", "C: q.Plain E.B", "C: q.Cls E.C"]
    );
}

/// JVMS 4.7.22: an element's default is an attribute of its method. It is
/// the value of no annotation, and javac writes it before the method's own.
#[test]
fn an_elements_default_is_a_value_of_no_annotation() {
    expect_java(&[
        (
            "package p; @interface C { E e() default E.A; }",
            &["C: default E.A"],
        ),
        (
            "package p; @interface C { E[] e() default { E.A, E.B }; }",
            &["C: default E.A", "C: default E.B"],
        ),
        ("package p; @interface C { E e(); }", &[]),
        ("package p; @interface C { int e() default 1; }", &[]),
        (
            "package p; @interface C { Run e() default @Run(e = E.A); }",
            &["C: Run E.A"],
        ),
        (
            "package p; @interface C { @Run(e = E.B) E e() default E.C; @Run(e = E.D) int h(); }",
            &["C: default E.C", "C: Run E.B", "C: Run E.D"],
        ),
    ]);
}

/// `ClassReader` completes a nested annotation where it stands among the
/// values around it, as javac 27 reports `A`, `B` and `C` in this order.
#[test]
fn nested_values_are_in_the_order_they_are_written() {
    expect_java(&[
        (
            "package p; @Outer({@Run(e = E.A), @Run(e = E.B), @Run(e = E.C)}) class C {}",
            &["C: Run E.A", "C: Run E.B", "C: Run E.C"],
        ),
        (
            "package p; @Outer(value = @Run(e = E.A, all = {E.B, E.C}), last = E.D) class C {}",
            &["C: Run E.A", "C: Run E.B", "C: Run E.C", "C: Outer E.D"],
        ),
        (
            "package p; @Outer(last = E.D, value = @Run(e = E.A)) class C {}",
            &["C: Outer E.D", "C: Run E.A"],
        ),
    ]);
}

/// JLS 9.7.1: a constant is named qualified by its class or by what an
/// import brings in, and nothing else an element holds is one.
#[test]
fn a_value_names_a_constant_qualified_or_imported() {
    expect_java(&[
        ("class C { @p.Run(e = p.E.A) int f; }", &["C: Run E.A"]),
        (
            "class C { @p.Outer(@p.Run(e = p.E.A)) int f; }",
            &["C: Run E.A"],
        ),
        (
            "import static p.E.A; class C { @p.Run(e = A) int f; }",
            &["C: Run E.A"],
        ),
        (
            "import static p.E.*; class C { @p.Run(e = B) int f; }",
            &["C: Run E.B"],
        ),
        ("import static p.E.*; class C { @p.Run(e = Z) int f; }", &[]),
        ("import static p.E.B; class C { @p.Run(e = A) int f; }", &[]),
        ("import p.*; class C { @Run(e = A) int f; }", &[]),
        ("package p; class C { @Run(e = A) int f; }", &[]),
        ("package p; class C { @Run(e = Nowhere.A) int f; }", &[]),
        // A nested enum class, under the name its class file has.
        (
            "package p; class C { @Run(e = Box.In.A) int f; }",
            &["C: Run Box$In.A"],
        ),
        // A constant of a class that is no enum class.
        ("package p; class C { @Run(e = Box.A) int f; }", &[]),
        (
            "import static p.Box.A; class C { @p.Run(e = A) int f; }",
            &[],
        ),
        ("package p; class C { @Run(e = 1 + 1) int f; }", &[]),
    ]);
}

#[test]
fn a_java_single_static_import_precedes_an_on_demand_import() {
    expect_java(&[
        (
            "import static p.Other.*; import static p.E.A; @p.Run(e = A) class C {}",
            &["C: Run E.A"],
        ),
        (
            "import static p.E.A; import static p.Other.*; @p.Run(e = A) class C {}",
            &["C: Run E.A"],
        ),
        ("@p.Run(e = p.E.K) class C {}", &[]),
    ]);
}

#[test]
fn a_qualified_enum_value_selects_the_entry_beside_a_same_named_method() {
    use crate::class_dirs::{PUBLIC, STATIC};

    let archives = Archives::new();
    let library = archives.classes(
        "lib",
        &[
            ClassFile::enumeration("q/E", &["X"]).method(Method::new(
                "X",
                "()Lq/E;",
                PUBLIC | STATIC,
            )),
            ClassFile::annotation("q/Mark").method(Method::new("value", "()Lq/E;", 0x0401)),
        ],
    );
    let path = "app/main/C.java";
    let project = Project::new(&[(path, "@q.Mark(q.E.X) class C {}")])
        .archive_class_path(&archives, &[library]);
    assert_eq!(constants(&project, path), ["C: q.Mark q.E.X"]);
}

/// An element's name may be the name of a constant an import brings in.
#[test]
fn the_name_of_an_element_is_no_constant() {
    expect_java(&[(
        "import static p.E.*; class C { @p.Run(A = B) int f; }",
        &["C: Run E.B"],
    )]);
}

/// An interface is completed when an annotation gives one of its elements a
/// value, once for each annotated class.
#[test]
fn the_interfaces_given_a_value_are_listed_once() {
    for (text, expected) in [
        ("package p; @Run class C {}", &[][..]),
        ("package p; @Run(e = E.A) class C {}", &["p.Run"]),
        (
            "package p; @Run(e = E.A) class C { @Run(e = E.B) int f; }",
            &["p.Run"],
        ),
        (
            "package p; @Outer(@Run(e = E.A)) class C {}",
            &["p.Outer", "p.Run"],
        ),
        ("package p; @Outer(@Run) class C {}", &["p.Outer"]),
        ("package p; @SuppressWarnings(\"x\") class C {}", &[]),
    ] {
        let project = project("lib/main/C.java", text);
        let notes = source_class_notes(project.db.db(), project.file("lib/main/C.java"));
        let (_, notes) = &notes[0];
        assert_eq!(notes.annotation_types, expected, "{text}");
    }
}

#[test]
fn each_annotated_declaration_of_a_kotlin_class_is_read() {
    expect_kotlin(&[
        ("package p\n@Run(e = E.A) class C", &["C: Run E.A"]),
        (
            "package p\nclass C { @Run(e = E.A) val f = 1 }",
            &["C: Run E.A"],
        ),
        (
            "package p\nclass C { @Run(e = E.A) fun m() {} }",
            &["C: Run E.A"],
        ),
        (
            "package p\nclass C { fun m(@Run(e = E.A) p: Int) {} }",
            &["C: Run E.A"],
        ),
        (
            "package p\nclass C { @Run(e = E.A) constructor() }",
            &["C: Run E.A"],
        ),
        ("package p\nclass C(@Run(e = E.A) p: Int)", &["C: Run E.A"]),
        (
            "package p\nclass C(@Run(e = E.A) val p: Int)",
            &["C: Run E.A"],
        ),
        (
            "package p\nenum class C { @Run(e = E.A) X }",
            &["C: Run E.A"],
        ),
        (
            "package p\nobject C { @Run(e = E.A) fun m() {} }",
            &["C: Run E.A"],
        ),
        (
            "package p\n@Run(e = E.A) class C { @Run(e = E.B) class D }",
            &["C: Run E.A", "C$D: Run E.B"],
        ),
        (
            "package p\nclass C { fun m() { @Run(e = E.A) val local = 1 } }",
            &[],
        ),
    ]);
}

/// A Kotlin annotation is kept at run time unless its class says otherwise
/// (`kotlin.annotation.Retention`), and a value of another annotation is
/// written as a call.
#[test]
fn kotlin_writes_a_nested_annotation_as_a_call_and_keeps_annotations_by_default() {
    let with = |retention: &str| {
        format!(
            "package p\n{retention} annotation class K(val e: E)\n\
             @Cls(e = E.A) @K(e = E.B) class C"
        )
    };
    expect_kotlin(&[
        (&with(""), &["C: K E.B", "C: Cls E.A"]),
        (
            &with("@Retention(AnnotationRetention.RUNTIME)"),
            &[
                "C: K E.B",
                "C: Cls E.A",
                "K: kotlin.annotation.Retention kotlin.annotation.AnnotationRetention.RUNTIME",
            ],
        ),
        (
            &with("@Retention(AnnotationRetention.BINARY)"),
            &[
                "C: Cls E.A",
                "C: K E.B",
                "K: kotlin.annotation.Retention kotlin.annotation.AnnotationRetention.BINARY",
            ],
        ),
        (
            &with("@Retention(AnnotationRetention.SOURCE)"),
            &[
                "C: Cls E.A",
                "K: kotlin.annotation.Retention kotlin.annotation.AnnotationRetention.SOURCE",
            ],
        ),
        (
            "package p\n@Outer(value = [Run(e = E.A), Run(e = E.B)], last = E.C) class C",
            &["C: Run E.A", "C: Run E.B", "C: Outer E.C"],
        ),
        (
            "@p.Outer(value = [p.Run(e = p.E.A)]) class C",
            &["C: Run E.A"],
        ),
        // A call of anything but an annotation class is no annotation.
        (
            "package p\n@Run(e = first(E.A)) class C\nfun first(e: E) = e",
            &["C: Run E.A"],
        ),
    ]);
}

/// The elements of an annotation class are the parameters of its primary
/// constructor, whose defaults are the elements'.
#[test]
fn an_annotation_class_writes_the_defaults_of_its_parameters() {
    expect_kotlin(&[
        (
            "package p\nannotation class C(val e: E = E.A)",
            &["C: default E.A"],
        ),
        ("package p\nannotation class C(val e: E)", &[]),
        ("package p\nclass C(val e: E = E.A)", &[]),
    ]);
}

/// A Kotlin import names a constant as it names a class, also under another
/// name, and brings in every member of a class with `*`.
#[test]
fn a_kotlin_import_brings_in_a_constant_under_its_own_name_or_an_alias() {
    expect_kotlin(&[
        ("import p.E.A\n@p.Run(e = A) class C", &["C: Run E.A"]),
        ("import p.E.*\n@p.Run(e = B) class C", &["C: Run E.B"]),
        ("import p.E.A as B\n@p.Run(e = B) class C", &["C: Run E.A"]),
        (
            "import p.Other.*\nimport p.E.A as B\n@p.Run(e = B) class C",
            &["C: Run E.A"],
        ),
        (
            "import p.E.A as B\nimport p.Other.*\n@p.Run(e = B) class C",
            &["C: Run E.A"],
        ),
        (
            "import p.Other.*\nimport p.E.A\n@p.Run(e = A) class C",
            &["C: Run E.A"],
        ),
        ("import p.E.A as B\n@p.Run(e = A) class C", &[]),
        ("import p.E\n@p.Run(e = E.A) class C", &["C: Run E.A"]),
        ("import p.Box.A\n@p.Run(e = A) class C", &[]),
        ("import p.E.A\n@p.Run(e = `A`) class C", &["C: Run E.A"]),
    ]);
}

/// The scope of the annotation declaration determines the actual meta-
/// annotation and enum member, including aliases and unrelated namesakes.
#[test]
fn source_retention_resolves_standard_annotation_and_enum_identity() {
    let noted = |declaration_path: &str, declaration: &str, use_path: &str, use_text: &str| {
        let project = Project::new(
            &[
                STANDARD_RETENTION,
                PACKAGE,
                &[(declaration_path, declaration), (use_path, use_text)],
            ]
            .concat(),
        );
        constants(&project, use_path)
    };
    const JAVA_USE: &str = "package p; @Mark(e = E.A) class C {}";
    const KOTLIN_USE: &str = "package p\n@Mark(e = E.A) class C";
    let java = |declaration| {
        noted(
            "lib/main/Mark.java",
            declaration,
            "lib/main/C.java",
            JAVA_USE,
        )
    };
    let kotlin = |declaration| noted("lib/main/Mark.kt", declaration, "lib/main/C.kt", KOTLIN_USE);
    assert!(java("package p; import static java.lang.annotation.RetentionPolicy.SOURCE; @java.lang.annotation.Retention(SOURCE) @interface Mark { E e(); }").is_empty());
    assert!(java("package p; import java.lang.annotation.*; @Retention(RetentionPolicy.SOURCE) @interface Mark { E e(); enum RetentionPolicy { SOURCE } @interface Retention { RetentionPolicy value(); } }").is_empty());
    assert_eq!(
        java(
            "package p; @interface Retention { Policy value(); } enum Policy { SOURCE } @Retention(Policy.SOURCE) @interface Mark { E e(); }"
        ),
        ["C: Mark E.A"]
    );
    assert_eq!(
        java(
            "package p; enum Policy { SOURCE } @java.lang.annotation.Retention(Policy.SOURCE) @interface Mark { E e(); }"
        ),
        ["C: Mark E.A"]
    );
    assert!(kotlin("package p\nimport kotlin.annotation.Retention as Keep\nimport kotlin.annotation.AnnotationRetention as R\n@Keep(R.SOURCE) annotation class Mark(val e: E)").is_empty());
    assert!(kotlin("package p\nimport kotlin.annotation.Retention as Keep\nimport kotlin.annotation.AnnotationRetention.SOURCE as No\n@Keep(No) annotation class Mark(val e: E)").is_empty());
    assert_eq!(
        kotlin(
            "package p\nannotation class Retention(val value: Policy)\nenum class Policy { SOURCE }\n@Retention(Policy.SOURCE) annotation class Mark(val e: E)"
        ),
        ["C: Mark E.A"]
    );
    assert_eq!(
        kotlin(
            "package p\nenum class Policy { SOURCE }\n@kotlin.annotation.Retention(Policy.SOURCE) annotation class Mark(val e: E)"
        ),
        ["C: Mark E.A"]
    );
}

/// A value nested as deep as a generated one is walked to its end.
#[test]
fn a_deeply_nested_annotation_is_read_to_its_last_constant() {
    const DEPTH: usize = 60;
    let nested = format!("{}E.A{}", "@Deep(".repeat(DEPTH), ")".repeat(DEPTH));
    let text = format!(
        "package p; import java.lang.annotation.*; {nested} class C {{}} \
         @Retention(RetentionPolicy.RUNTIME) @interface Deep {{ Deep[] value(); }}"
    );
    expect_java(&[(
        &text,
        &[
            "C: Deep E.A",
            "Deep: java.lang.annotation.Retention java.lang.annotation.RetentionPolicy.RUNTIME",
        ],
    )]);
}

/// The notes of a file follow its own text and the declarations its
/// annotations name, and an edit that leaves them as they were runs nothing.
#[test]
fn notes_are_read_again_only_after_an_edit_they_depend_on() {
    let text = "package p; class C { @Run(e = E.A) void m() { int a = 1; } }";
    let path = "lib/main/C.java";
    let mut project = project(path, text);
    let query = ["source_class_notes"];
    assert_eq!(constants(&project, path), ["C: Run E.A"]);

    project.edit(
        "lib/main/Box.java",
        "package p; public class Box { int other; }",
    );
    let (notes, ran) = project.executed(&query, |project| constants(project, path));
    assert_eq!(notes, ["C: Run E.A"]);
    assert!(ran.is_empty(), "no annotation names the edited class");

    project.edit(path, &text.replace("E.A", "E.B"));
    let (notes, ran) = project.executed(&query, |project| constants(project, path));
    assert_eq!(notes, ["C: Run E.B"]);
    assert_eq!(ran, query);

    // `E` becomes a class that is no enum class.
    project.edit(
        "lib/main/E.java",
        "package p; public class E { public static int B; }",
    );
    assert!(constants(&project, path).is_empty());
}
