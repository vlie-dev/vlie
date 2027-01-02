// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac reports about class files in a workspace of several
//! compilations: each is one run of javac, with its own class path, options
//! and JDK, and each says everything its own run would.

use vlie_analysis_compilation::class_files::class_file_diagnostics;
use vlie_salsa::JarEntry;

use crate::class_dirs::{Archives, ClassFile, Note, Value};
use crate::project::{Options, Project, findings, java, reading};

const USE: &str = "class Use { p.C c; }";

/// The modules `app` and `lib`, each with the one file `USE`, which read the
/// class paths `app` and `lib` and know nothing of each other.
fn two_modules(archives: &Archives, app: &[&JarEntry], lib: &[&JarEntry]) -> Project {
    let mut pool: Vec<JarEntry> = Vec::new();
    for entry in app.iter().chain(lib) {
        if !pool.contains(entry) {
            pool.push((*entry).clone());
        }
    }
    Project::new(&[("app/main/Use.java", USE), ("lib/main/Use.java", USE)])
        .archive_class_path(archives, &pool)
        .versions(java(25, 25))
        .modules(&[("app", &[]), ("lib", &[])])
        .compilations(&[("app/main", reading(app)), ("lib/main", reading(lib))])
        .options(Options::default().module("app", &[]).module("lib", &[]))
}

fn found(project: &Project) -> Vec<String> {
    findings(&*class_file_diagnostics(project.db.db()))
}

/// `p.C`, annotated with the constant `A` of the enum class `class`.
fn marked(class: &'static str) -> ClassFile {
    ClassFile::class("p/C").note(Note("p/N", vec![("e", Value::Enum(class, "A"))]))
}

/// `ClassReader` marks a class it can't find as missing for its own run, so
/// another compilation's first look gives the reason again.
#[test]
fn each_compilation_gives_the_reason_for_a_class_it_misses() {
    let archives = Archives::new();
    let lib = archives.classes("lib", &[marked("gone/E")]);
    assert_eq!(
        found(&two_modules(&archives, &[&lib], &[&lib])),
        [
            "app: UnknownEnumConstantReason(C.class, gone.E, A)",
            "lib: UnknownEnumConstantReason(C.class, gone.E, A)",
        ]
    );
}

/// An enum class on the class path of one compilation is on no other's.
#[test]
fn an_enum_class_is_looked_for_on_the_compilations_own_class_path() {
    let archives = Archives::new();
    let lib = archives.classes("lib", &[marked("q/E")]);
    let whole = archives.classes("whole", &[ClassFile::enumeration("q/E", &["A"])]);
    let older = archives.classes("older", &[ClassFile::enumeration("q/E", &["B"])]);
    let missing = "UnknownEnumConstantReason(C.class, q.E, A)";
    let undeclared = "UnknownEnumConstant(C.class, q.E, A)";
    for (app, beside, expected) in [
        (
            vec![&lib, &whole],
            vec![&lib],
            vec![format!("lib: {missing}")],
        ),
        (
            vec![&lib],
            vec![&lib, &whole],
            vec![format!("app: {missing}")],
        ),
        (
            vec![&lib, &older],
            vec![&lib, &whole],
            vec![format!("app: {undeclared}")],
        ),
        // The first copy on the class path is the one javac reads.
        (
            vec![&lib, &whole, &older],
            vec![&lib, &older, &whole],
            vec![format!("lib: {undeclared}")],
        ),
        (vec![&lib, &whole], vec![&lib, &whole], vec![]),
    ] {
        assert_eq!(found(&two_modules(&archives, &app, &beside)), expected);
    }
}

/// The lint options of a module are those of its own compilations.
#[test]
fn the_lint_options_of_one_compilation_decide_nothing_for_another() {
    let archives = Archives::new();
    let class = ClassFile::class("p/C").version(57, 0).attribute("Record");
    let lib = archives.classes("lib", &[class]);
    let report = "ClassFileFutureAttribute(p.C, Record, 57.0)";
    for (app, beside, expected) in [
        (
            &["-Xlint:classfile"][..],
            &[][..],
            vec![format!("app: {report}")],
        ),
        (&[], &["-Xlint:all"], vec![format!("lib: {report}")]),
        (&["-Xlint:all,-classfile"], &[], vec![]),
        (
            &["-Xlint:classfile"],
            &["-Xlint:classfile"],
            vec![format!("app: {report}"), format!("lib: {report}")],
        ),
    ] {
        let options = Options::default().module("app", app).module("lib", beside);
        let project = two_modules(&archives, &[&lib], &[&lib]).options(options);
        assert_eq!(found(&project), expected, "{app:?} and {beside:?}");
    }
}

/// REQ-9473: the newest class file a compilation reads in silence is its own
/// JDK's.
#[test]
fn each_compilation_is_read_by_the_jdk_that_compiles_it() {
    let archives = Archives::new();
    let version =
        |name: &str, major| archives.classes(name, &[ClassFile::class("p/C").version(major, 0)]);
    let (of_22, of_26) = (version("of_22", 66), version("of_26", 70));
    for (entry, expected) in [
        (&of_22, ["lib: ClassFileBigMajorVersion(p.C, 66, 65)"]),
        (&of_26, ["app: ClassFileBigMajorVersion(p.C, 70, 69)"]),
    ] {
        let project = two_modules(&archives, &[entry], &[entry])
            .file_versions(java(17, 25), &[("lib/main/Use.java", java(17, 21))]);
        assert_eq!(found(&project), expected);
    }
}

/// The compilations of one module are runs of their own: a class both read is
/// reported by both, and one only the tests read is reported once.
#[test]
fn the_main_and_test_compilations_of_a_module_each_report() {
    let archives = Archives::new();
    let newer =
        |name: &str, class| archives.classes(name, &[ClassFile::class(class).version(70, 0)]);
    let (shared, tests) = (newer("shared", "p/C"), newer("tests", "p/T"));
    let project = |test: &str| {
        Project::new(&[("app/main/Use.java", USE), ("app/test/UseTest.java", test)])
            .archive_class_path(&archives, &[shared.clone(), tests.clone()])
            .versions(java(25, 25))
            .modules(&[("app", &[])])
            .compilations(&[
                ("app/main", reading(&[&shared])),
                ("app/test", reading(&[&shared, &tests])),
            ])
            .options(Options::default().module("app", &[]))
    };
    let report = |class: &str| format!("app: ClassFileBigMajorVersion({class}, 70, 69)");
    assert_eq!(
        found(&project("class UseTest { p.T t; }")),
        [report("p.C"), report("p.T")]
    );
    assert_eq!(
        found(&project("class UseTest { p.T t; p.C c; }")),
        [report("p.C"), report("p.C"), report("p.T")]
    );
    assert_eq!(found(&project("class UseTest {}")), [report("p.C")]);
}

/// A compilation reports a class file once, however many of its files use
/// the class.
#[test]
fn two_files_of_one_compilation_read_a_class_file_once() {
    let archives = Archives::new();
    let lib = archives.classes("lib", &[ClassFile::class("p/C").version(70, 0)]);
    let project = Project::new(&[
        ("app/main/Use.java", USE),
        ("app/main/Other.java", "class Other { p.C c; }"),
    ])
    .archive_class_path(&archives, std::slice::from_ref(&lib))
    .versions(java(25, 25))
    .modules(&[("app", &[])])
    .compilations(&[("app/main", reading(&[&lib]))])
    .options(Options::default().module("app", &[]));
    assert_eq!(
        found(&project),
        ["app: ClassFileBigMajorVersion(p.C, 70, 69)"]
    );
}
