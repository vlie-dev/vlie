// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac reports while it reads one class file of a compilation: each
//! code beside the nearest class file that gets none, its arguments, and the
//! options that switch it.

use vlie_analysis_compilation::class_files::{CompletedClassFiles, class_file_diagnostics};
use vlie_core::TargetVersions;
use vlie_diagnostics::Severity;
use vlie_salsa::{JarEntry, TestDb};

use crate::class_dirs::{Archives, ClassFile, JAVA_25, Method, Note, PUBLIC, STATIC, Value};
use crate::project::{Options, Project, findings, java, reading};

/// The minor version of a class file that uses preview features.
const PREVIEW: u16 = 0xFFFF;

/// What a compilation that reads `p.C` from the class path `classes` reports,
/// with `args` at `versions`.
fn reading_c(classes: &[ClassFile], versions: TargetVersions, args: &[&str]) -> Vec<String> {
    let archives = Archives::new();
    let project = Project::new(&[("app/main/Use.java", "class Use { p.C c; }")])
        .archive_class_path(&archives, &[archives.classes("lib", classes)])
        .versions(versions)
        .javac(args);
    findings(&*class_file_diagnostics(project.db.db()))
}

/// REQ-9472, REQ-9473: javac reads the class files of its own version in
/// silence and the next version's with a warning, and rejects any newer one,
/// which the use of the class reports.
#[test]
fn a_class_file_one_version_past_the_compiling_jdk_is_reported() {
    let class = |major| [ClassFile::class("p/C").version(major, 0)];
    for (major, versions, expected) in [
        (69, java(25, 25), &[][..]),
        (70, java(25, 25), &["ClassFileBigMajorVersion(p.C, 70, 69)"]),
        (71, java(25, 25), &[]),
        // The JDK that compiles decides and not the level it compiles at.
        (66, java(17, 21), &["ClassFileBigMajorVersion(p.C, 66, 65)"]),
        (65, java(17, 21), &[]),
    ] {
        assert_eq!(
            reading_c(&class(major), versions, &[]),
            expected,
            "version {major} with {versions:?}"
        );
    }
}

/// `Preview.checkClassFile`: a class file compiled with preview features
/// belongs to one release, and reading it needs `--enable-preview`.
#[test]
fn a_preview_class_file_is_an_error_or_a_note_by_the_compilations_options() {
    let class = |major, minor| [ClassFile::class("p/C").version(major, minor)];
    let enabled = TargetVersions {
        java_preview: true,
        ..java(25, 25)
    };
    let disabled = "PreviewClassFileDisabled(p.C, 25)";
    let note = "PreviewClassFileUse(p.C, 25)";
    for (minor, versions, args, expected) in [
        (PREVIEW, java(25, 25), &[][..], &[disabled][..]),
        (PREVIEW, enabled, &["-Xlint:preview"], &[note]),
        // The note is in a lint category that is off unless asked for.
        (PREVIEW, enabled, &["-Xlint:-preview"], &[]),
        (0, java(25, 25), &[], &[]),
        (0, enabled, &["-Xlint:preview"], &[]),
    ] {
        assert_eq!(
            reading_c(&class(JAVA_25, minor), versions, args),
            expected,
            "minor {minor}, {args:?}"
        );
    }
}

/// `Feature.WARN_ON_ILLEGAL_UTF8`: javac reads a malformed string with a
/// warning up to source level 21, and rejects the class file above it.
#[test]
fn a_malformed_string_is_reported_up_to_source_level_21() {
    let malformed = [ClassFile::class("p/C").version(52, 0).invalid_utf8()];
    let well_formed = [ClassFile::class("p/C").version(52, 0)];
    let reported = ["ClassFileInvalidUtf8(p.C)"];
    assert_eq!(reading_c(&malformed, java(21, 25), &[]), reported);
    assert!(reading_c(&malformed, java(22, 25), &[]).is_empty());
    assert!(reading_c(&well_formed, java(21, 25), &[]).is_empty());
}

/// `ClassReader.AttributeReader.accepts`: an attribute the class file's own
/// version doesn't define is skipped, under `-Xlint:classfile` with a
/// warning that names the version.
#[test]
fn an_attribute_from_a_later_version_is_reported_once_per_name() {
    let class = |major| {
        [ClassFile::class("p/C")
            .version(major, 3)
            .attribute("Record")
            .attribute("PermittedSubclasses")]
    };
    let lint = &["-Xlint:classfile"][..];
    let record = "ClassFileFutureAttribute(p.C, Record, 57.3)";
    let sealed = |version| format!("ClassFileFutureAttribute(p.C, PermittedSubclasses, {version})");
    // `Record` came with version 58 and `PermittedSubclasses` with 59.
    assert_eq!(
        reading_c(&class(57), java(25, 25), lint),
        [record.to_owned(), sealed("57.3")]
    );
    assert_eq!(reading_c(&class(58), java(25, 25), lint), [sealed("58.3")]);
    assert!(reading_c(&class(59), java(25, 25), lint).is_empty());
    assert!(reading_c(&class(57), java(25, 25), &[]).is_empty());
}

/// An annotation interface `p.N` with an element `e`.
fn interface() -> ClassFile {
    ClassFile::annotation("p/N").method(Method::new("e", "()Lp/E;", PUBLIC | 0x0400))
}

fn constant(class: &'static str, constant: &'static str) -> Note {
    Note("p/N", vec![("e", Value::Enum(class, constant))])
}

/// `p.C`, whose methods carry `notes`, one each, up to four.
fn annotated(notes: &[Note]) -> ClassFile {
    let methods = notes.iter().zip(["m", "n", "o", "q"]);
    methods.fold(ClassFile::class("p/C"), |class, (note, name)| {
        class.method(Method::new(name, "()V", PUBLIC).note(note.clone()))
    })
}

/// `ClassFinder.fillIn` fails for a class the class path doesn't hold, and
/// `ClassReader` gives that failure as the reason the first time it looks for
/// the class and never again (`unknown.enum.constant.reason`).
#[test]
fn a_missing_enum_class_gives_its_reason_once_per_compilation() {
    let notes = [
        constant("gone/E", "A"),
        constant("gone/E", "B"),
        constant("gone/F", "A"),
        constant("gone/E", "A"),
    ];
    assert_eq!(
        reading_c(&[interface(), annotated(&notes)], java(25, 25), &[]),
        [
            "UnknownEnumConstantReason(N.class, gone.E, A)",
            "UnknownEnumConstant(N.class, gone.E, B)",
            "UnknownEnumConstantReason(N.class, gone.F, A)",
            "UnknownEnumConstant(N.class, gone.E, A)",
        ]
    );

    // Across classes, in the order of their binary names.
    let archives = Archives::new();
    let annotated = |name| ClassFile::class(name).note(constant("gone/E", "A"));
    let library = [interface(), annotated("p/Z"), annotated("p/D")];
    let project = Project::new(&[("app/main/Use.java", "class Use { p.Z z; p.D d; }")])
        .archive_class_path(&archives, &[archives.classes("lib", &library)])
        .versions(java(25, 25));
    assert_eq!(
        findings(&*class_file_diagnostics(project.db.db())),
        [
            "UnknownEnumConstantReason(N.class, gone.E, A)",
            "UnknownEnumConstant(N.class, gone.E, A)",
        ]
    );
}

/// `ClassReader.AnnotationDeproxy.visitEnumAttributeProxy` takes the first
/// member of the enum class that is a variable and has the constant's name.
#[test]
fn a_found_enum_class_is_asked_for_a_field_of_the_constants_name() {
    let report = |constant| format!("UnknownEnumConstant(N.class, p.E, {constant})");
    let mut enumeration = ClassFile::enumeration("p/E", &["X"]);
    enumeration = enumeration.method(Method::new("Y", "()V", PUBLIC));
    for (name, expected) in [
        ("X", vec![]),
        ("Y", vec![report("Y")]),
        ("x", vec![report("x")]),
    ] {
        let classes = [
            interface(),
            annotated(&[constant("p/E", name)]),
            enumeration.clone(),
        ];
        assert_eq!(reading_c(&classes, java(25, 25), &[]), expected, "{name}");

        // The enum may be available from source while javac reads the
        // annotation's class file. A source method is no field either.
        let archives = Archives::new();
        let project = Project::new(&[
            ("app/main/Use.java", "class Use { p.C c; }"),
            (
                "app/main/E.java",
                "package p; public enum E { X; public void Y() {} }",
            ),
        ])
        .archive_class_path(
            &archives,
            &[archives.classes("lib", &[interface(), annotated(&[constant("p/E", name)])])],
        )
        .versions(java(25, 25));
        assert_eq!(
            findings(&*class_file_diagnostics(project.db.db())),
            expected,
            "source {name}"
        );
    }
}

/// A `$` in a binary name ends an enclosing class's name or belongs to an
/// identifier, and a class that exists either way is found.
#[test]
fn an_enum_class_with_a_dollar_in_its_name_is_found_however_it_is_nested() {
    let member = |name| ClassFile::enumeration(name, &["X"]);
    let found = |enum_class: &'static str, others: &[ClassFile]| {
        let classes = [
            &[interface(), annotated(&[constant(enum_class, "X")])],
            others,
        ]
        .concat();
        reading_c(&classes, java(25, 25), &[])
    };
    for (enum_class, others) in [
        // A top-level class whose own name holds the sign.
        ("p/E$X", vec![member("p/E$X")]),
        ("p/$E", vec![member("p/$E")]),
        ("p/E$", vec![member("p/E$")]),
        // The same beside a class that could enclose it and doesn't.
        ("p/E$X", vec![member("p/E$X"), ClassFile::class("p/E")]),
    ] {
        assert!(found(enum_class, &others).is_empty(), "{enum_class}");
    }
    assert_eq!(
        found("p/E$Y", &[member("p/E$X"), ClassFile::class("p/E")]),
        ["UnknownEnumConstantReason(N.class, p.E.Y, X)"],
        "the message names it as Java source does"
    );
}

/// The file a message names is the annotation interface's, which javac reads
/// to find the element, and the annotated class's where no class file of the
/// interface exists or the constant is an element's default.
#[test]
fn the_message_names_the_class_file_javac_is_reading() {
    let other = |interface| Note(interface, vec![("e", Value::Enum("gone/E", "A"))]);
    let default = interface().method(
        Method::new("d", "()Lgone/E;", PUBLIC | 0x0400).defaulting(Value::Enum("gone/E", "A")),
    );
    let deep = Note(
        "p/N",
        vec![("e", Value::List(vec![Value::Nested(other("p/Inner"))]))],
    );
    for (what, classes, expected) in [
        (
            "interface",
            vec![interface(), annotated(&[other("p/N")])],
            "N.class",
        ),
        (
            "no interface",
            vec![annotated(&[other("p/Nowhere")])],
            "C.class",
        ),
        (
            "nested",
            vec![
                interface(),
                ClassFile::annotation("p/Inner"),
                annotated(&[deep]),
            ],
            "Inner.class",
        ),
        (
            "default",
            vec![
                default,
                annotated(&[Note("p/N", vec![("e", Value::Text("text"))])]),
            ],
            "N.class",
        ),
    ] {
        assert_eq!(
            reading_c(&classes, java(25, 25), &[]),
            [format!("UnknownEnumConstantReason({expected}, gone.E, A)")],
            "{what}"
        );
    }
}

/// javac reads no annotation of a class file it rejects.
#[test]
fn a_rejected_class_file_reports_nothing_about_its_annotations() {
    let class = |major| annotated(&[constant("gone/E", "A")]).version(major, 0);
    let reported = |major| reading_c(&[interface(), class(major)], java(25, 25), &[]).len();
    assert_eq!([69, 70, 71].map(reported), [1, 2, 0]);
}

/// REQ-7420: javac 27 puts the notes about a missing constant into its
/// `classfile` lint category, and every javac before it gives them always.
#[test]
fn the_javac_that_compiles_decides_the_lint_category_of_a_missing_constant() {
    let classes = [interface(), annotated(&[constant("gone/E", "A")])];
    for (compiler, args, reported) in [
        (26, &[][..], true),
        (26, &["-Xlint:none"], true),
        (27, &[], false),
        (27, &["-Xlint:classfile"], true),
        (27, &["-Xlint:all"], true),
        (27, &["-Xlint:all,-classfile"], false),
    ] {
        let found = reading_c(&classes, java(25, compiler), args);
        assert_eq!(
            !found.is_empty(),
            reported,
            "javac {compiler} with {args:?}"
        );
    }
    let archives = Archives::new();
    let lint = |compiler| {
        let project = Project::new(&[("app/main/Use.java", "class Use { p.C c; }")])
            .archive_class_path(&archives, &[archives.classes("lib", &classes)])
            .versions(java(25, compiler))
            .javac(&["-Xlint:classfile"]);
        let found = class_file_diagnostics(project.db.db());
        found
            .iter()
            .map(|d| (d.lint, d.severity))
            .collect::<Vec<_>>()
    };
    assert_eq!(lint(26), [(Some("always"), Severity::Warning)]);
    assert_eq!(lint(27), [(Some("classfile"), Severity::Warning)]);
}

/// ADR-0571: each compilation reads the classes of its own class path, and
/// its findings name its module.
#[test]
fn each_compilation_reads_its_own_copy_of_a_class() {
    let archives = Archives::new();
    let copy = |name: &str, major| -> JarEntry {
        archives.classes(name, &[ClassFile::class("p/C").version(major, 0)])
    };
    let (old, new) = (copy("old", 65), copy("new", 70));
    let source = "class Use { p.C c; }";
    let project = Project::new(&[("app/main/Use.java", source), ("lib/main/Use.java", source)])
        .archive_class_path(&archives, &[old.clone(), new.clone()])
        .versions(java(25, 25))
        .modules(&[("app", &[]), ("lib", &[])])
        .compilations(&[
            ("app/main", reading(&[&new, &old])),
            ("lib/main", reading(&[&old, &new])),
        ])
        .options(Options::default().module("app", &[]).module("lib", &[]));
    assert_eq!(
        findings(&*class_file_diagnostics(project.db.db())),
        ["app: ClassFileBigMajorVersion(p.C, 70, 69)"]
    );
}

/// A library replaced in place has a new content identity, and its findings
/// change only once the workspace receives the new archive snapshot.
#[test]
fn replacing_an_archive_snapshot_rechecks_completed_class_files() {
    use salsa::Setter as _;

    let archives = Archives::new();
    let newer = archives.classes("lib", &[ClassFile::class("p/C").version(70, 0)]);
    let mut project = Project::new(&[("app/main/Use.java", "class Use { p.C c; }")])
        .archive_class_path(&archives, std::slice::from_ref(&newer))
        .versions(java(25, 25));
    let reported = |project: &Project| findings(&*class_file_diagnostics(project.db.db()));
    assert_eq!(
        reported(&project),
        ["ClassFileBigMajorVersion(p.C, 70, 69)"]
    );

    let current = archives.classes("lib", &[ClassFile::class("p/C").version(69, 0)]);
    assert_eq!(newer.path, current.path);
    assert_ne!(newer.hash, current.hash);
    assert_eq!(
        reported(&project),
        ["ClassFileBigMajorVersion(p.C, 70, 69)"]
    );

    archives.install(&mut project.db);
    let pool = project.db.db().classpath().unwrap();
    pool.set_jars(project.db.db_mut()).to(vec![current].into());
    assert!(reported(&project).is_empty());
}

#[test]
fn a_database_without_a_workspace_or_class_path_reports_nothing() {
    assert!(class_file_diagnostics(TestDb::new().db()).is_empty());
    let project = Project::new(&[("app/main/Use.java", "class Use { p.C c; }")]);
    assert!(class_file_diagnostics(project.db.db()).is_empty());
    let none = CompletedClassFiles::new().into_diagnostics(project.db.db());
    assert!(none.is_empty());
}

/// The static-field constant of an enum class is no enum constant to the
/// class file, and javac looks for a variable of the name alone.
#[test]
fn a_plain_field_of_the_constants_name_counts() {
    let mut class = ClassFile::enumeration("p/E", &[]);
    class = class.field("X", "I", PUBLIC | STATIC);
    let classes = [interface(), annotated(&[constant("p/E", "X")]), class];
    assert!(reading_c(&classes, java(25, 25), &[]).is_empty());
}
