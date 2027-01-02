// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which plugins run on a Java file, in what order, what each is asked, and
//! what of that an edit asks again.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_extension_abi::{self as api, CallError, Member, PluginFailure, PluginOutput};
use vlie_extension_declarations::extensions::java_declarations;
use vlie_salsa::{
    Compilation, CompilationId, CompilerOptions, FileCompilations, FileId, JarEntry, JavacOptions,
    SourceFile, TestDb,
};
use vlie_test_mocks::MockExtensionHost;

use crate::support::*;

const SERVICE: &str = "META-INF/services/javax.annotation.processing.Processor";

/// A plugin output with one method `name`.
fn adds(name: &str) -> PluginOutput {
    members([Member::Method(method(name, &[]))])
}

fn calls(host: &MockExtensionHost) -> Vec<String> {
    host.recorded_calls()
        .into_iter()
        .map(|(id, class)| format!("{id} {class}"))
        .collect()
}

/// The extension `gen`, which stands for the annotation processor `p.Proc`,
/// and a class that asks for it.
struct Processor {
    db: TestDb,
    file: SourceFile,
    id: FileId,
    host: Arc<MockExtensionHost>,
    dir: tempfile::TempDir,
}

impl Processor {
    fn new() -> Self {
        let mut db = TestDb::new();
        let (file, id) = db.add_java("@p.Gen class C {}");
        db.seal_workspace();
        let host = Arc::new(MockExtensionHost::new(vec![api::ExtensionInfo {
            processor: Some("p.Proc".into()),
            ..extension("gen", &["p.Gen"])
        }]));
        host.script("gen", "C", Ok(adds("made")));
        install(&mut db, &host);
        Processor {
            db,
            file,
            id,
            host,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// A jar that lists the processors `providers`.
    fn jar(&self, name: &str, providers: &str) -> JarEntry {
        jar(self.dir.path(), name, &[(SERVICE, providers.as_bytes())])
    }

    fn pass(&mut self, options: JavacOptions, processor_archives: Vec<JarEntry>) {
        let options = CompilerOptions::new(
            self.db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(options),
            BTreeMap::new(),
            Arc::from(processor_archives),
        );
        self.db.db_mut().set_compiler_options(options);
    }

    fn runs(&self) -> bool {
        let declarations = java_declarations(self.db.db(), self.file);
        assert!(declarations.failures().is_empty());
        !declarations.synthetic_members().is_empty()
    }
}

/// javac runs the processors its `-processor` names, or every provider on
/// the processor path or class path, unless `-proc:none` stops them all.
#[test]
fn a_processor_runs_as_the_javac_options_say() {
    let named = |names: &[&str]| JavacOptions {
        processors: Some(names.iter().map(|&name| name.into()).collect()),
        ..JavacOptions::default()
    };
    let proc = |value: &str| JavacOptions {
        proc: Some(value.into()),
        ..JavacOptions::default()
    };
    for (what, options, runs) in [
        ("no option", JavacOptions::default(), true),
        ("-proc:none", proc("none"), false),
        ("-proc:only", proc("only"), true),
        ("-proc:full", proc("full"), true),
        ("-processor p.Proc", named(&["p.Proc"]), true),
        (
            "-processor q.Other,p.Proc",
            named(&["q.Other", "p.Proc"]),
            true,
        ),
        ("-processor q.Other", named(&["q.Other"]), false),
        ("-processor with nothing", named(&[]), false),
        (
            "--processor-module-path",
            JavacOptions {
                processor_module_path: true,
                ..JavacOptions::default()
            },
            false,
        ),
        (
            "-proc:none and -processor p.Proc",
            JavacOptions {
                proc: Some("none".into()),
                ..named(&["p.Proc"])
            },
            false,
        ),
    ] {
        let mut processor = Processor::new();
        let jar = processor.jar("proc.jar", "p.Proc\n");
        set_classpath(&mut processor.db, vec![jar]);
        processor.pass(options, Vec::new());
        assert_eq!(processor.runs(), runs, "{what}");
        assert_eq!(
            calls(&processor.host).len(),
            usize::from(runs),
            "{what}: a processor that doesn't run is not asked"
        );
    }
}

#[test]
fn a_processor_runs_only_where_a_jar_lists_it() {
    for (what, providers, runs) in [
        ("listed", Some("p.Proc\n"), true),
        (
            "one of several",
            Some("q.A\n# a comment\np.Proc # ours\n"),
            true,
        ),
        ("another", Some("p.Proc2\n"), false),
        ("nothing", Some(""), false),
        ("no jar", None, false),
    ] {
        let mut processor = Processor::new();
        if let Some(providers) = providers {
            let jar = processor.jar("proc.jar", providers);
            set_classpath(&mut processor.db, vec![jar]);
        }
        assert_eq!(processor.runs(), runs, "{what}");
    }
    let processor = Processor::new();
    assert!(!processor.runs(), "no class path at all");
}

/// A processor path takes the place of the class path, also an empty one.
#[test]
fn a_processor_path_replaces_the_class_path() {
    let with_path = |path: Vec<PathBuf>| JavacOptions {
        processor_path: Some(path),
        ..JavacOptions::default()
    };
    for (what, on_path, lists, runs) in [
        ("the jar on the path", &["good.jar"][..], "good.jar", true),
        ("a second entry", &["bad.jar", "good.jar"], "good.jar", true),
        ("a jar without it", &["bad.jar"], "good.jar", false),
        ("an empty path", &[], "good.jar", false),
        (
            "an entry that isn't built yet beside it",
            &["missing.jar", "good.jar"],
            "good.jar",
            true,
        ),
        (
            "only an entry not built yet",
            &["missing.jar"],
            "good.jar",
            false,
        ),
    ] {
        let mut processor = Processor::new();
        let good = processor.jar(lists, "p.Proc\n");
        let bad = processor.jar("bad.jar", "q.Other\n");
        // The class path has the processor all the while.
        set_classpath(&mut processor.db, vec![good.clone()]);
        let path = on_path
            .iter()
            .map(|name| processor.dir.path().join(name))
            .collect();
        processor.pass(with_path(path), vec![good, bad]);
        assert_eq!(processor.runs(), runs, "{what}");
    }
}

/// A compilation reads the processors of its own archives, and not those
/// another module has on its class path.
#[test]
fn a_processor_runs_only_from_the_archives_of_the_files_compilation() {
    let mut processor = Processor::new();
    let own = processor.jar("own.jar", "q.Other\n");
    let other = processor.jar("other.jar", "p.Proc\n");
    let (own_path, other_path) = (own.path.clone(), other.path.clone());
    set_classpath(&mut processor.db, vec![own, other]);
    let compilation = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let mut reads = |archives: Vec<PathBuf>| {
        let table = FileCompilations::new(
            processor.db.db(),
            BTreeMap::from([(processor.id, compilation.clone())]),
            BTreeMap::from([(
                compilation.clone(),
                Compilation {
                    archives: Some(Arc::from(archives)),
                    ..Compilation::default()
                },
            )]),
        );
        processor.db.db_mut().set_file_compilations(table);
        processor.runs()
    };
    assert!(!reads(vec![own_path.clone()]));
    assert!(reads(vec![own_path, other_path]));
}

/// A project's own lists go before what the build says, and `disable` before
/// `enable`.
#[test]
fn the_lists_of_a_project_decide_before_the_javac_options() {
    for (enable, disable, listed, runs) in [
        (&[][..], &[][..], false, false),
        (&["gen"], &[], false, true),
        (&["other"], &[], false, false),
        (&[], &[], true, true),
        (&[], &["gen"], true, false),
        (&[], &["other"], true, true),
        (&["gen"], &["gen"], true, false),
    ] {
        let mut processor = Processor::new();
        let jar = processor.jar("proc.jar", if listed { "p.Proc" } else { "q.Other" });
        set_classpath(&mut processor.db, vec![jar]);
        let host = Arc::clone(&processor.host);
        activate(&mut processor.db, &host, enable, disable);
        assert_eq!(
            processor.runs(),
            runs,
            "enable {enable:?}, disable {disable:?}, listed {listed}"
        );
    }
    // `enable` runs a processor that `-proc:none` stops.
    let mut processor = Processor::new();
    let host = Arc::clone(&processor.host);
    activate(&mut processor.db, &host, &["gen"], &[]);
    processor.pass(
        JavacOptions {
            proc: Some("none".into()),
            ..JavacOptions::default()
        },
        Vec::new(),
    );
    assert!(processor.runs());
}

/// Plugins apply in the order of the host, whatever order the lists of the
/// project have.
#[test]
fn plugins_apply_in_the_order_of_the_host() {
    let ids = ["zeta", "alpha", "mid"];
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(MockExtensionHost::new(
        ids.iter().map(|id| extension(id, &["p.Gen"])).collect(),
    ));
    for id in ids {
        host.script(id, "C", Ok(adds(id)));
    }
    let added = |db: &TestDb| -> Vec<String> {
        java_declarations(db.db(), file)
            .synthetic_members()
            .iter()
            .map(|member| member.extension.to_string())
            .collect()
    };
    install(&mut db, &host);
    assert_eq!(added(&db), ids);
    activate(&mut db, &host, &["alpha", "mid", "zeta"], &[]);
    assert_eq!(added(&db), ids);
    activate(&mut db, &host, &[], &["alpha"]);
    assert_eq!(added(&db), ["zeta", "mid"]);
}

/// Each plugin reads the class as the source declares it, so no plugin's
/// answer depends on another's.
#[test]
fn a_plugin_reads_no_other_plugins_members() {
    let run = plugins("@p.Gen class C { int f; }", [adds("x"), adds("y")]);
    assert_eq!(run.failures(), [""; 0]);
    let read = |id| run.host.class_read_by(id, "C").expect("the class");
    assert_eq!(read("one"), read("two"));
    assert_eq!(read("two").methods, []);
    assert_eq!(read("two").fields.len(), 1);
}

/// A plugin is asked about a class when an annotation of the class, or of a
/// component, field, method or constructor of it, means one of the plugin's.
#[test]
fn a_plugin_is_asked_about_the_classes_with_its_annotations() {
    for (what, source, asked) in [
        ("a class", "@p.Gen class C {}", &["C"][..]),
        ("an interface", "@p.Gen interface C {}", &["C"]),
        ("a component", "record C(@p.Gen int x) {}", &["C"]),
        ("a field", "class C { @p.Gen int f; }", &["C"]),
        ("a method", "class C { @p.Gen void m() {} }", &["C"]),
        ("a constructor", "class C { @p.Gen C() {} }", &["C"]),
        ("a nested class", "class C { @p.Gen class N {} }", &["N"]),
        ("two deep", "class C { class N { @p.Gen int f; } }", &["N"]),
        (
            "two classes",
            "@p.Gen class C { @p.Gen class N {} } @p.Gen class D {}",
            &["C", "D", "N"],
        ),
        ("an import", "import p.Gen; @Gen class C {}", &["C"]),
        ("another package's", "@q.Gen class C {}", &[]),
        ("an unknown name", "@Gen class C {}", &[]),
        ("another name", "@p.Other class C {}", &[]),
        ("a parameter", "class C { void m(@p.Gen int a) {} }", &[]),
        ("a local", "class C { void m() { @p.Gen int a; } }", &[]),
        ("an enum constant", "enum C { @p.Gen A }", &[]),
        (
            "an initializer's class",
            "class C { { @p.Gen class L {} } }",
            &[],
        ),
        (
            "a class without a name",
            "@p.Gen class { @p.Gen int f; }",
            &[],
        ),
    ] {
        let (mut db, file) = TestDb::single_java(source);
        let host = Arc::new(MockExtensionHost::new(vec![extension("one", &["p.Gen"])]));
        for class in ["C", "D", "N"] {
            host.script("one", class, Ok(PluginOutput::default()));
        }
        install(&mut db, &host);
        let declarations = java_declarations(db.db(), file);
        assert!(declarations.failures().is_empty(), "{what}");
        let mut found: Vec<_> = host.recorded_calls().into_iter().map(|(_, c)| c).collect();
        found.sort();
        assert_eq!(found, asked, "{what}");
    }
}

/// An annotation of a default package, and one of several, is found by its
/// whole name.
#[test]
fn each_annotation_of_a_plugin_finds_its_classes() {
    let (mut db, file) = TestDb::single_java(concat!(
        "@Top class C {} @a.b.Deep class D {} ",
        "@Deep class N {} @interface Top {}",
    ));
    let host = Arc::new(MockExtensionHost::new(vec![extension(
        "one",
        &["Top", "a.b.Deep"],
    )]));
    install(&mut db, &host);
    java_declarations(db.db(), file);
    let mut found = calls(&host);
    found.sort();
    assert_eq!(found, ["one C", "one D"]);
}

#[test]
fn a_class_is_read_with_the_classes_around_it() {
    let (mut db, file) = TestDb::single_java(concat!(
        "package p.q;\n",
        "class A { class B { @x.Gen class C {} } @x.Gen class D {} }\n",
    ));
    let host = Arc::new(MockExtensionHost::new(vec![extension("one", &["x.Gen"])]));
    install(&mut db, &host);
    java_declarations(db.db(), file);
    for (class, enclosing) in [("C", &["A", "B"][..]), ("D", &["A"])] {
        let read = host.class_read_by("one", class).expect("the class");
        assert_eq!(read.enclosing, enclosing, "{class}");
        assert_eq!(read.package, "p.q");
    }
}

/// A Kotlin file is no Java file, so no plugin is asked about it.
#[test]
fn no_plugin_reads_a_kotlin_file() {
    let (mut db, file) = TestDb::single_kotlin("@p.Gen class C");
    let host = Arc::new(MockExtensionHost::new(vec![extension("one", &["p.Gen"])]));
    install(&mut db, &host);
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.synthetic_members().is_empty());
    assert_eq!(calls(&host), [""; 0]);
}

/// A plugin that fails gets none of its members and says why, on each class
/// it fails on, and the other plugins' members stand.
#[test]
fn a_failing_plugin_is_reported_and_stops_no_other() {
    for (failure, message) in [
        (
            PluginFailure::NotLoaded("gone".into()),
            "extension gone is not loaded",
        ),
        (
            PluginFailure::Error("boom".into()),
            "it raised an error: boom",
        ),
        (PluginFailure::StepBudget(5), "it ran more than 5 ticks"),
        (PluginFailure::HeapBudget(64), "its heap grew past 64 bytes"),
        (
            PluginFailure::Invalid("no list".into()),
            "it returned invalid output: no list",
        ),
    ] {
        let (mut db, file) = TestDb::single_java("@p.Gen class C {} @p.Gen class D {}");
        let host = Arc::new(MockExtensionHost::new(vec![
            extension("bad", &["p.Gen"]),
            extension("good", &["p.Gen"]),
        ]));
        host.script("bad", "C", Err(failure.into()));
        host.script("bad", "D", Ok(adds("fine")));
        host.script("good", "C", Ok(adds("good")));
        host.script("good", "D", Ok(adds("good")));
        install(&mut db, &host);
        let declarations = java_declarations(db.db(), file);
        let [found] = declarations.failures() else {
            panic!("one failure: {:?}", declarations.failures());
        };
        assert_eq!(
            (found.extension.as_str(), found.class_name.as_str()),
            ("bad", "C")
        );
        assert_eq!(found.message, message);
        assert_eq!(found.class, class(&declarations.tree, "C").ast_id);
        let added: Vec<_> = declarations
            .synthetic_members()
            .iter()
            .map(|m| (m.class.top_level, m.extension.as_str()))
            .collect();
        assert_eq!(added, [(0, "good"), (1, "bad"), (1, "good")]);
    }
}

/// A revision cancelled while a plugin runs ends the query with Salsa's own
/// unwind, never with a failure, and the next read asks the plugin again.
#[test]
fn a_call_cancelled_midway_leaves_no_answer() {
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(MockExtensionHost::new(vec![extension("one", &["p.Gen"])]));
    host.script("one", "C", Ok(adds("made")));
    install(&mut db, &host);
    let token = salsa::Database::cancellation_token(db.db());
    let first = AtomicBool::new(true);
    host.during_call(move || {
        if first.swap(false, Ordering::Relaxed) {
            token.cancel();
        }
    });
    let read = salsa::Cancelled::catch(AssertUnwindSafe(|| {
        java_declarations(db.db(), file).synthetic_members().len()
    }));
    assert!(
        matches!(read, Err(salsa::Cancelled::Local)),
        "{read:?}: the probe of the host and the query agree"
    );
    assert_eq!(calls(&host), ["one C"]);
    let declarations = java_declarations(db.db(), file);
    assert!(declarations.failures().is_empty());
    assert_eq!(declarations.synthetic_members().len(), 1);
    assert_eq!(calls(&host), ["one C", "one C"]);
}

/// A host that says it was cancelled when nothing cancelled it has failed.
#[test]
fn a_cancellation_nobody_asked_for_is_a_failure() {
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(MockExtensionHost::new(vec![extension("one", &["p.Gen"])]));
    host.script("one", "C", Err(CallError::Cancelled));
    install(&mut db, &host);
    let failures = java_declarations(db.db(), file).failures();
    assert_eq!(failures.len(), 1);
    assert_eq!(
        failures[0].message,
        "it raised an error: the plugin call was cancelled"
    );
}

/// The extensions of the tests of reuse: `one` and `two` read `@p.Gen`.
fn two_plugins(hashes: [u8; 2]) -> MockExtensionHost {
    let info = |id: &str, hash: u8| api::ExtensionInfo {
        content_hash: [hash; 32],
        ..extension(id, &["p.Gen"])
    };
    let host = MockExtensionHost::new(vec![info("one", hashes[0]), info("two", hashes[1])]);
    for (id, method) in [("one", "a"), ("two", "b")] {
        host.script(id, "C", Ok(adds(method)));
    }
    host
}

const QUERIES: [&str; 4] = [
    "loaded_extension",
    "enabled_extensions",
    "plugin_outputs",
    "java_declarations",
];

/// When one plugin's code changes, that plugin alone is asked again, and
/// when its answer is the same the declarations stand.
#[test]
fn a_change_of_one_plugin_reruns_that_plugin_alone() {
    let executed = Executed::default();
    let mut db = executed.database();
    let (file, _) = db.add_java("@p.Gen class C {}");
    db.seal_workspace();
    install(&mut db, &Arc::new(two_plugins([1, 1])));
    let before = java_declarations(db.db(), file).clone();

    let host = Arc::new(two_plugins([1, 2]));
    install(&mut db, &host);
    let ran = executed.during(&QUERIES, || {
        assert_eq!(java_declarations(db.db(), file), &before);
    });
    assert_eq!(calls(&host), ["two C"]);
    assert_eq!(
        ran,
        [
            ("loaded_extension", 2),
            ("enabled_extensions", 1),
            ("plugin_outputs", 1)
        ]
    );

    // Another answer changes the declarations, still without the first.
    let host = Arc::new(two_plugins([1, 3]));
    host.script("two", "C", Ok(adds("other")));
    install(&mut db, &host);
    let ran = executed.during(&QUERIES, || {
        assert_ne!(java_declarations(db.db(), file), &before);
    });
    assert_eq!(calls(&host), ["two C"]);
    assert_eq!(ran[2..], [("plugin_outputs", 1), ("java_declarations", 1)]);
}

/// A plugin reads declarations, so an edit inside a body asks none of them,
/// and one to a declaration asks each.
#[test]
fn an_edit_inside_a_body_asks_no_plugin() {
    let executed = Executed::default();
    let mut db = executed.database();
    let (file, _) = db.add_java("@p.Gen class C { void m() { int a = 1; } }");
    db.seal_workspace();
    let host = Arc::new(two_plugins([1, 1]));
    install(&mut db, &host);
    java_declarations(db.db(), file);
    assert_eq!(calls(&host).len(), 2);
    for (what, text) in [
        ("a body", "@p.Gen class C { void m() { int b = 2; f(); } }"),
        (
            "a comment",
            "@p.Gen class C { void m() { int b = 2; f(); /* c */ } }",
        ),
    ] {
        db.set_file_text(file, text);
        let ran = executed.during(&QUERIES, || {
            java_declarations(db.db(), file);
        });
        assert_eq!(ran, [], "{what}");
    }
    db.set_file_text(file, "@p.Gen class C { void n() {} }");
    let ran = executed.during(&QUERIES, || {
        java_declarations(db.db(), file);
    });
    assert_eq!(ran, [("plugin_outputs", 2), ("java_declarations", 1)]);
    assert_eq!(calls(&host).len(), 4);
    let read = host.class_read_by("one", "C").expect("the class");
    assert_eq!(read.methods[0].name, "n");
}

/// An edit to one file asks no plugin about another.
#[test]
fn an_edit_to_one_file_asks_no_plugin_about_another() {
    let executed = Executed::default();
    let mut db = executed.database();
    let (edited, _) = db.add_java("@p.Gen class D {}");
    let (file, _) = db.add_java("@p.Gen class C {}");
    db.seal_workspace();
    let host = Arc::new(two_plugins([1, 1]));
    install(&mut db, &host);
    java_declarations(db.db(), file);
    db.set_file_text(edited, "@p.Gen class D { int f; void m() {} }");
    let ran = executed.during(&["plugin_outputs", "java_declarations"], || {
        java_declarations(db.db(), file);
    });
    assert_eq!(ran, []);
}

/// Turning a plugin off takes its members away and asks no other again.
#[test]
fn disabling_a_plugin_asks_no_other_again() {
    let (mut db, file) = TestDb::single_java("@p.Gen class C {}");
    let host = Arc::new(two_plugins([1, 1]));
    install(&mut db, &host);
    assert_eq!(
        java_declarations(db.db(), file).synthetic_members().len(),
        2
    );
    activate(&mut db, &host, &[], &["one"]);
    let left: Vec<_> = java_declarations(db.db(), file)
        .synthetic_members()
        .iter()
        .map(|m| m.extension.to_string())
        .collect();
    assert_eq!(left, ["two"]);
    assert_eq!(calls(&host), ["one C", "two C"]);
}
