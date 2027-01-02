// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The annotation processors and plugins javac finds for a compilation and
//! what it reports about them before it runs one, from hand-written class
//! files on a class path and a processor path.

use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::JarEntry;

use crate::class_dirs::{ABSTRACT, Archives, ClassFile, INTERFACE, Method, Note, PUBLIC, Value};
use crate::project::{Options, Project, captured, java, reading};

const FILE: &str = "app/main/A.java";
const PROCESSOR: &str = "javax.annotation.processing.Processor";
const PLUGIN: &str = "com.sun.source.util.Plugin";
const ABSTRACT_PROCESSOR: &str = "javax/annotation/processing/AbstractProcessor";

/// The platform's `AbstractProcessor`.
fn platform() -> ClassFile {
    ClassFile::of(ABSTRACT_PROCESSOR, PUBLIC | ABSTRACT)
        .implements("javax/annotation/processing/Processor")
}

/// A processor javac can create, which supports every source version and
/// says nothing about annotations.
fn processor(name: &'static str) -> ClassFile {
    ClassFile::class(name)
        .extends(ABSTRACT_PROCESSOR)
        .note(source_version("RELEASE_25"))
}

fn source_version(version: &'static str) -> Note {
    Note(
        "javax/annotation/processing/SupportedSourceVersion",
        vec![(
            "value",
            Value::Enum("javax/lang/model/SourceVersion", version),
        )],
    )
}

fn supports(what: &'static str, values: &[&'static str]) -> Note {
    let interface = match what {
        "types" => "javax/annotation/processing/SupportedAnnotationTypes",
        _ => "javax/annotation/processing/SupportedOptions",
    };
    let values = values.iter().map(|value| Value::Text(value)).collect();
    Note(interface, vec![("value", Value::List(values))])
}

/// What a compilation at source level 25 reports that compiles with `args`
/// against `classes`, whose service files are `services`.
fn found(classes: &[ClassFile], services: &[(&str, &str)], args: &[&str]) -> Vec<String> {
    let archives = Archives::new();
    let classes = [&[platform()], classes].concat();
    Project::new(&[(FILE, "class A {}")])
        .archive_class_path(&archives, &[archives.services("lib", &classes, services)])
        .versions(java(25, 25))
        .javac(args)
        .all_found()
}

/// [`found`] for `class` named with `-processor`.
fn named(class: ClassFile) -> Vec<String> {
    found(&[class], &[], &["-processor", "q.P"])
}

/// REQ-6935, REQ-6936: `NameProcessIterator` loads the class a `-processor`
/// names, asks for a `Processor` and creates it.
#[test]
fn a_named_processor_must_be_a_processor_javac_can_create() {
    let wrong_type = ["ProcessorWrongType(q.P)"];
    let cant_create = ["ProcessorCantInstantiate(q.P)"];
    let none: [&str; 0] = [];
    let extends = |access| ClassFile::of("q/P", access).extends(ABSTRACT_PROCESSOR);
    let constructor = |descriptor, access| Method::new("<init>", descriptor, access);
    for (what, class, expected) in [
        ("a processor", processor("q/P"), &none[..]),
        ("no processor", ClassFile::class("q/P"), &wrong_type),
        (
            "the interface itself",
            ClassFile::class("q/P")
                .implements("javax/annotation/processing/Processor")
                .note(source_version("RELEASE_25")),
            &none,
        ),
        (
            "abstract",
            extends(PUBLIC | ABSTRACT).method(constructor("()V", PUBLIC)),
            &cant_create,
        ),
        (
            "not public",
            extends(0).method(constructor("()V", PUBLIC)),
            &cant_create,
        ),
        (
            "private constructor",
            extends(PUBLIC).method(constructor("()V", 2)),
            &cant_create,
        ),
        (
            "constructor with a parameter",
            extends(PUBLIC).method(constructor("(I)V", PUBLIC)),
            &cant_create,
        ),
        ("no constructor", extends(PUBLIC), &cant_create),
        (
            "an interface",
            ClassFile::of("q/P", PUBLIC | INTERFACE | ABSTRACT)
                .implements("javax/annotation/processing/Processor"),
            &cant_create,
        ),
        // A supertype no class path entry holds leaves the answer open.
        (
            "unknown supertype",
            ClassFile::class("q/P").extends("gone/Base"),
            &none,
        ),
    ] {
        assert_eq!(named(class), expected, "{what}");
    }
}

/// javac creates the processors in order, and the one it reports stops it.
#[test]
fn only_the_first_named_processor_is_created_before_a_round() {
    let classes = [processor("q/P"), ClassFile::class("q/Q")];
    assert!(found(&classes, &[], &["-processor", "q.P,q.Q"]).is_empty());
    assert_eq!(
        found(&classes, &[], &["-processor", "q.Q,q.P"]),
        ["ProcessorWrongType(q.Q)"]
    );
    assert!(found(&classes, &[], &["-processor", "q.Gone"]).is_empty());
}

/// REQ-6952: `ServiceLoader` rejects a provider it can't create, which javac
/// reports as a bad service file and stops at.
#[test]
fn a_service_files_provider_is_rejected_with_the_loaders_reason() {
    let service = [(PROCESSOR, "# The one processor.\nq.P\n")];
    let bad = |reason: &str| vec![format!("ProcessorBadConfigFile(q.P, {reason})")];
    let extends = |access| ClassFile::of("q/P", access).extends(ABSTRACT_PROCESSOR);
    for (what, class, expected) in [
        ("a processor", processor("q/P"), vec![]),
        (
            "no processor",
            ClassFile::class("q/P"),
            bad("it isn't a subtype of the service"),
        ),
        (
            "no constructor",
            extends(PUBLIC),
            bad("it has no public constructor that takes no argument"),
        ),
        (
            "abstract",
            extends(PUBLIC | ABSTRACT).method(Method::new("<init>", "()V", PUBLIC)),
            bad("it can't be instantiated"),
        ),
    ] {
        // `-proc:only` would add that there are none, had javac gone on.
        assert_eq!(
            found(&[class], &service, &["-proc:only"]),
            expected,
            "{what}"
        );
    }
    let broken = ClassFile::class("q/P");
    for args in [&[][..], &["-proc:none", "-proc:none"]] {
        let quiet = found(std::slice::from_ref(&broken), &service, args);
        assert!(quiet.is_empty(), "no one asked for processing: {args:?}");
    }
}

/// REQ-6937: `-proc:only` with no processor does nothing at all.
#[test]
fn processing_alone_without_a_processor_is_reported() {
    let only = ["ProcOnlyWithoutProcessors()"];
    assert_eq!(found(&[], &[], &["-proc:only"]), only);
    assert_eq!(
        found(&[], &[], &["-proc:only", "-processor", "q.Gone"]),
        only
    );
    assert!(found(&[], &[], &["-proc:full"]).is_empty());
    assert!(
        found(&[], &[], &["-proc:only", "-Xprint"]).is_empty(),
        "the printer runs"
    );
    let args = ["-proc:only", "-processor", "q.P"];
    assert!(found(&[processor("q/P")], &[], &args).is_empty());
    let unknown = ClassFile::class("q/P").extends("gone/Base");
    assert!(found(&[unknown], &[], &args).is_empty(), "it may be one");
}

/// `AbstractProcessor.getSupportedSourceVersion` answers from the class's own
/// annotation, and `RELEASE_6` without one, unless a class overrides it.
#[test]
fn a_processor_older_than_the_source_level_is_reported() {
    let extends = || ClassFile::class("q/P").extends(ABSTRACT_PROCESSOR);
    let old = |version: &str| {
        vec![format!(
            "ProcessorIncompatibleSourceVersion(Annotation processor 'q.P' supports source \
             version {version}, older than source level 25 of this compilation, so it may not \
             read every construct of the code. Update the processor, or its \
             @SupportedSourceVersion.)"
        )]
    };
    let overriding = || {
        let descriptor = "()Ljavax/lang/model/SourceVersion;";
        Method::new("getSupportedSourceVersion", descriptor, PUBLIC)
    };
    let same_name = Method::new("getSupportedSourceVersion", "(I)V", PUBLIC);
    for (what, class, expected) in [
        (
            "older",
            extends().note(source_version("RELEASE_17")),
            old("RELEASE_17"),
        ),
        (
            "as old",
            extends().note(source_version("RELEASE_25")),
            vec![],
        ),
        (
            "newer",
            extends().note(source_version("RELEASE_26")),
            vec![],
        ),
        ("unstated", extends(), old("RELEASE_6")),
        (
            "unreadable",
            extends().note(source_version("LATEST")),
            vec![],
        ),
        ("overridden", extends().method(overriding()), vec![]),
        ("an overload", extends().method(same_name), old("RELEASE_6")),
    ] {
        assert_eq!(named(class), expected, "{what}");
    }

    // A superclass between them answers for it when it overrides the method,
    // and its annotation, which isn't inherited, never does.
    let args = ["-processor", "q.P"];
    let child = || ClassFile::class("q/P").extends("q/Base");
    let base = || ClassFile::class("q/Base").extends(ABSTRACT_PROCESSOR);
    assert!(found(&[child(), base().method(overriding())], &[], &args).is_empty());
    let annotated = base().note(source_version("RELEASE_25"));
    assert_eq!(found(&[child(), annotated], &[], &args), old("RELEASE_6"));
}

/// A class file can name itself among its superclasses, which no class
/// loader loads: the walk ends, and the class answers for nothing.
#[test]
fn a_cycle_of_superclasses_ends_the_walk() {
    let interface = "javax/annotation/processing/Processor";
    let classes = [
        ClassFile::class("q/P").extends("q/Q").implements(interface),
        ClassFile::class("q/Q").extends("q/P"),
    ];
    assert!(found(&classes, &[], &["-processor", "q.P"]).is_empty());
    let plugins = [("com.sun.source.util.Plugin", "q.P")];
    assert!(found(&classes, &plugins, &["-Xplugin:Name"]).is_empty());
}

/// What the class's annotations say about its annotation types and options
/// reaches the checks, and the class's absent annotations say there are none.
#[test]
fn the_supported_types_and_options_are_read_from_the_class() {
    let types = processor("q/P").note(supports("types", &["*", "a*"]));
    let reported = found(
        std::slice::from_ref(&types),
        &[],
        &["-processor", "q.P", "-Xlint:processing"],
    );
    let kinds: Vec<&str> = reported
        .iter()
        .map(|f| f.split('(').next().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "ProcessorMalformedSupportedString",
            "ProcessorRedundantTypesWithWildcard"
        ]
    );

    let args = [
        "-processor",
        "q.P",
        "-Aread",
        "-Aunread",
        "-Xlint:processing",
    ];
    let option = |class: ClassFile| {
        found(&[class], &[], &args)
            .iter()
            .filter(|f| f.contains("[unread]"))
            .count()
    };
    let every = processor("q/P").note(supports("types", &["*"]));
    assert_eq!(
        option(every.clone().note(supports("options", &["read"]))),
        1
    );
    let both = every.clone().note(supports("options", &["read", "unread"]));
    assert_eq!(option(both), 0);
    let descriptor = "()Ljava/util/Set;";
    let computed = every.method(Method::new("getSupportedOptions", descriptor, PUBLIC));
    assert_eq!(option(computed), 0, "only running it tells");
}

/// javac initializes the next processor while none before it can claim an
/// annotation, here because its one pattern matches nothing.
#[test]
fn a_later_processor_is_read_where_the_first_claims_nothing() {
    let first = processor("q/P").note(supports("types", &["a*"]));
    let old = ClassFile::class("q/Q")
        .extends(ABSTRACT_PROCESSOR)
        .note(source_version("RELEASE_8"))
        .note(supports("types", &["a.B"]));
    let count = |first: &ClassFile| {
        found(
            &[first.clone(), old.clone()],
            &[],
            &["-processor", "q.P,q.Q"],
        )
        .iter()
        .filter(|f| f.contains("'q.Q' supports source version RELEASE_8"))
        .count()
    };
    assert_eq!(count(&first), 1);
    let claiming = processor("q/P").note(supports("types", &["a.B", "a.C"]));
    assert_eq!(count(&claiming), 0);
}

/// The processors need a source level to be compared with, which a model
/// with no Java file doesn't have.
#[test]
fn a_processor_is_not_checked_against_an_unknown_source_level() {
    let archives = Archives::new();
    let old = ClassFile::class("q/P").extends(ABSTRACT_PROCESSOR);
    let project = |args| {
        Project::new(&[])
            .archive_class_path(
                &archives,
                &[archives.classes("lib", &[platform(), old.clone()])],
            )
            .javac(args)
            .all_found()
    };
    assert!(project(&["-processor", "q.P"]).is_empty());
    assert_eq!(project(&["-processor", "q.P", "-source", "21"]).len(), 1);
}

/// A processor path replaces the class path as the place of processors, and
/// its class loader asks the platform's first.
#[test]
fn a_processor_path_is_read_in_place_of_the_class_path() {
    let found = |on_class_path: &[ClassFile], on_path: &[ClassFile], read: bool| {
        let archives = Archives::new();
        let class_path = archives.classes("lib", on_class_path);
        let path = archives.classes("path", on_path);
        let argument = path.path.display().to_string();
        let jdk = archives.classes("platform", &[platform()]);
        let jdk = JarEntry::jdk_companion(jdk.path, jdk.hash);
        let options = Options::default()
            .every(&["-processor", "q.P", "-processorpath", &argument])
            .processors(if read {
                std::slice::from_ref(&path)
            } else {
                &[]
            });
        Project::new(&[(FILE, "class A {}")])
            .archive_class_path(&archives, &[jdk, class_path])
            .versions(java(25, 25))
            .options(options)
            .all_found()
    };
    let no_processor = ClassFile::class("q/P");
    let wrong_type = ["ProcessorWrongType(q.P)"];
    let both = (std::slice::from_ref(&no_processor), &[processor("q/P")]);
    assert!(
        found(both.0, both.1, true).is_empty(),
        "the path's own is one"
    );
    assert_eq!(found(both.1, both.0, true), wrong_type);
    assert!(
        found(both.0, &[], true).is_empty(),
        "the class path's is never loaded"
    );
    assert!(
        found(&[], both.0, false).is_empty(),
        "no archive was read from the path"
    );

    // The platform's copy of a class comes first.
    let shadowed = ClassFile::class(ABSTRACT_PROCESSOR);
    assert!(found(&[], &[processor("q/P"), shadowed], true).is_empty());
}

/// A processor module path is read through the module system, which no check
/// models, and a workspace without a class path has no service file.
#[test]
fn nothing_is_decided_where_no_processor_can_be_looked_up() {
    let name = Method::new("getName", "()Ljava/lang/String;", PUBLIC).returning("Clean");
    let archives = Archives::new();
    let wrong = archives.services(
        "lib",
        &[
            platform(),
            ClassFile::class("q/P"),
            ClassFile::class("q/L").method(name),
        ],
        &[(PLUGIN, "q.L"), (PROCESSOR, "q.P")],
    );
    let module_path = [
        "--processor-module-path",
        "mods",
        "-proc:only",
        "-Xplugin:Tidy",
        "q.C",
    ];
    let project = || Project::new(&[(FILE, "class A {}")]).versions(java(25, 25));
    let project_with = |args: &[&str]| {
        project()
            .archive_class_path(&archives, std::slice::from_ref(&wrong))
            .javac(args)
    };
    assert!(project_with(&module_path).all_found().is_empty());
    assert_eq!(
        project_with(&module_path[2..]).all_found(),
        [
            "ProcessorBadConfigFile(q.P, it isn't a subtype of the service)",
            "PluginNotFound(Tidy)",
        ]
    );
    assert_eq!(
        project().javac(&["-proc:only"]).all_found(),
        ["ProcOnlyWithoutProcessors()"]
    );
}

/// REQ-6927: `BasicJavacTask.initPlugins` compares a `-Xplugin:` with the
/// name each provider gives itself.
#[test]
fn a_plugin_no_provider_answers_to_is_reported() {
    let name = |constant: &'static str| {
        Method::new("getName", "()Ljava/lang/String;", PUBLIC).returning(constant)
    };
    let computed = Method::new("getName", "()Ljava/lang/String;", PUBLIC);
    let service = [(PLUGIN, "q.L")];
    let plugin = || ClassFile::class("q/L");
    let missing = ["PluginNotFound(Tidy)"];
    let none: [&str; 0] = [];
    for (what, classes, services, expected) in [
        ("no provider", vec![], &[][..], &missing[..]),
        (
            "its name",
            vec![plugin().method(name("Tidy"))],
            &service,
            &none,
        ),
        (
            "another name",
            vec![plugin().method(name("Clean"))],
            &service,
            &missing,
        ),
        (
            "not in a service file",
            vec![plugin().method(name("Tidy"))],
            &[],
            &missing,
        ),
        (
            "an inherited name",
            vec![
                plugin().extends("q/Base"),
                ClassFile::class("q/Base").method(name("Tidy")),
            ],
            &service,
            &none,
        ),
        (
            "an overridden name",
            vec![
                plugin().extends("q/Base").method(name("Clean")),
                ClassFile::class("q/Base").method(name("Tidy")),
            ],
            &service,
            &missing,
        ),
        // A name its class file doesn't give could be this one.
        (
            "a computed name",
            vec![plugin().method(computed)],
            &service,
            &none,
        ),
        ("no name", vec![plugin()], &service, &none),
        ("no class file", vec![], &service, &none),
    ] {
        assert_eq!(
            found(&classes, services, &["-Xplugin:Tidy"]),
            expected,
            "{what}"
        );
    }
    let two = found(
        &[plugin().method(name("Tidy"))],
        &service,
        &["-Xplugin:Tidy with arguments", "-Xplugin:Other"],
    );
    assert_eq!(two, ["PluginNotFound(Other)"]);
}

/// REQ-6944, REQ-6945: the class names after the options are for processing,
/// which has to run and to find each of them.
#[test]
fn a_class_name_operand_needs_processing_and_a_class() {
    let named = ClassFile::class("q/C");
    let classes = [processor("q/P"), named, ClassFile::class("q/C$D")];
    let missing = |name: &str| format!("ProcCantFindClass({name})");
    for (args, expected) in [
        (
            &["q.C"][..],
            vec!["ProcClassNamesWithoutProcessing(q.C)".to_owned()],
        ),
        (
            &["-proc:none", "q.C", "q.Gone"],
            vec!["ProcClassNamesWithoutProcessing(q.C, q.Gone)".to_owned()],
        ),
        (&["-processor", "q.P", "q.C", "q.C$D", "q.C.D", "A"], vec![]),
        (
            &["-processor", "q.P", "q.Gone", "q.C", "gone.C"],
            vec![missing("q.Gone"), missing("gone.C")],
        ),
        // The module a name starts with is one the model doesn't record.
        (&["-processor", "q.P", "m/q.Gone"], vec![]),
        (&["-Xprint", "q.Gone"], vec![missing("q.Gone")]),
    ] {
        assert_eq!(found(&classes, &[], args), expected, "{args:?}");
    }
    let unknown = ClassFile::class("q/P").extends("gone/Base");
    let args = ["-processor", "q.P", "q.Gone"];
    assert!(
        found(&[unknown], &[], &args).is_empty(),
        "processing may not run"
    );
}

/// REQ-6946: with `-XDprocess.packages` a name may be a package's.
#[test]
fn a_package_operand_is_found_where_packages_are_processed() {
    let classes = [processor("q/P"), ClassFile::class("q/C")];
    let args = |name| ["-processor", "q.P", "-XDprocess.packages", name];
    assert!(found(&classes, &[], &args("q")).is_empty());
    assert!(found(&classes, &[], &args("q.C")).is_empty());
    assert_eq!(
        found(&classes, &[], &args("gone")),
        ["ProcPackageDoesNotExist(gone)"]
    );
    assert_eq!(
        found(&classes, &[], &["-processor", "q.P", "q"]),
        ["ProcCantFindClass(q)"]
    );
}

/// ADR-0622: an operand is looked up on the class path of the compilation it
/// is an argument of.
#[test]
fn an_operand_is_found_only_on_the_compilations_own_class_path() {
    let archives = Archives::new();
    let shared = archives.classes("shared", &[platform(), processor("q/P")]);
    let other = archives.classes("other", &[ClassFile::class("q/C")]);
    let found = |reads: &[&JarEntry]| {
        Project::new(&[(FILE, "class A {}")])
            .archive_class_path(&archives, &[shared.clone(), other.clone()])
            .versions(java(25, 25))
            .modules(&[("app", &[])])
            .compilations(&[("app/main", reading(reads))])
            .options(Options::default().module("app", &["-processor", "q.P", "q.C"]))
            .all_found()
    };
    assert!(found(&[&shared, &other]).is_empty());
    assert_eq!(found(&[&shared]), ["app: ProcCantFindClass(q.C)"]);
}

/// ADR-0591: what the last sync reported about a processor gives way to the
/// answer its class file gives now, and stays for one only running tells.
#[test]
fn a_decided_answer_replaces_the_captured_one() {
    let key = "compiler.warn.proc.processor.incompatible.source.version";
    let archives = Archives::new();
    let count = |class: ClassFile| {
        Project::new(&[(FILE, "class A {}")])
            .archive_class_path(&archives, &[archives.classes("lib", &[platform(), class])])
            .versions(java(25, 25))
            .javac(&["-processor", "q.P"])
            .captured(vec![captured(None, key, Some("q.P"))], Vec::new())
            .found(&[DiagnosticKind::ProcessorIncompatibleSourceVersion])
            .len()
    };
    assert_eq!(
        count(processor("q/P")),
        0,
        "the processor was updated since"
    );
    let descriptor = "()Ljavax/lang/model/SourceVersion;";
    let overriding = Method::new("getSupportedSourceVersion", descriptor, PUBLIC);
    assert_eq!(count(processor("q/P").method(overriding)), 1);
}
