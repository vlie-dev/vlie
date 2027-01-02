// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check` over synced Kotlin multiplatform models, where a common
//! source set's file is read in every compilation that refines it.

use std::path::Path;

use serde_json::{Value, json};

mod inline_callables;

/// A file each source root of a project holds beside the test's own, with one
/// error, which [`check`] expects of every root.
const PROBE: &str = "Probe.kt";

/// A project holding `files` and the model `modules`, never synced again.
pub(crate) fn project(modules: &Value, files: &[(&str, &str)]) -> tempfile::TempDir {
    project_with_jars(modules, &json!([]), files)
}

/// [`project`] with a shared `jar_pool` that compilations reference by index.
fn project_with_jars(
    modules: &Value,
    jar_pool: &Value,
    files: &[(&str, &str)],
) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    for (path, text) in files {
        write(path, text);
    }
    for root in source_roots(modules) {
        write(
            &format!("{root}/{PROBE}"),
            "package probe\n\nimport nowhere.Missing\n",
        );
    }
    let model = json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "module_edges_complete": true,
        "jar_pool": jar_pool,
        "modules": modules,
    });
    write(".vlie/project.json", &model.to_string());
    dir
}

/// The path of every source root `modules` lists.
fn source_roots(modules: &Value) -> Vec<String> {
    let modules = modules.as_array().unwrap().iter();
    modules
        .flat_map(|module| module["source_roots"].as_array().unwrap())
        .map(|root| root["path"].as_str().unwrap().to_owned())
        .collect()
}

/// A module `id` whose source sets are `sets`, each a name, its platform and
/// the sets it refines, with the sources of set `s` under `<id>/<s>`. Each
/// `(set, module, compilation)` of `edges` puts another module's compilation
/// on the class path of `set`.
pub(crate) fn module(
    id: &str,
    sets: &[(&str, &str, &[&str])],
    edges: &[(&str, &str, &str)],
) -> Value {
    let roots: Vec<Value> = sets
        .iter()
        .map(|(set, ..)| {
            json!({ "path": format!("{id}/{set}"), "kind": "source", "language": "kotlin" })
        })
        .collect();
    let compilations: Vec<Value> = sets
        .iter()
        .map(|(set, platform, refines)| {
            let classpath: Vec<Value> = edges
                .iter()
                .filter(|(from, ..)| from == set)
                .map(|(_, module, compilation)| {
                    json!({ "module": module, "compilation": compilation })
                })
                .collect();
            json!({
                "name": set,
                "target_platform": platform,
                "source_roots": [format!("{id}/{set}")],
                "scopes": [set],
                "kmp_depends_on": refines,
                "classpath": classpath,
            })
        })
        .collect();
    let deps: Vec<Value> = edges
        .iter()
        .map(|(set, module, compilation)| {
            json!({ "id": module, "scope": set, "compilation": compilation })
        })
        .collect();
    json!({
        "id": id, "source_roots": roots, "compilations": compilations, "module_deps": deps,
    })
}

/// Each diagnostic of `vlie check` on `root`, as `file:line code` with the
/// line counted from 0, sorted, without the ones [`PROBE`] gives.
fn check(root: &Path) -> Vec<String> {
    positions(&diagnostics(root))
}

/// Each of `found` as `file:line code` with the line counted from 0, sorted.
fn positions(found: &[Value]) -> Vec<String> {
    let mut found: Vec<String> = found
        .iter()
        .map(|d| {
            let (file, code) = (d["file"].as_str().unwrap(), d["code"].as_str().unwrap());
            format!("{file}:{} {code}", d["range"]["start"]["line"])
        })
        .collect();
    found.sort();
    found
}

/// Each diagnostic of `vlie check` on `root` but [`PROBE`]'s. Every source
/// root must give its probe's error in every compilation, so a project whose
/// model is rejected or whose files aren't read fails here.
fn diagnostics(root: &Path) -> Vec<Value> {
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--quiet",
            "--format",
            "json",
            "--project",
        ])
        .arg(root)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    let (mut probes, mut found, mut platform) = (Vec::new(), Vec::new(), Vec::new());
    for line in String::from_utf8(output.stdout).unwrap().lines() {
        let d: Value = serde_json::from_str(line).unwrap();
        let (file, code) = (d["file"].as_str().unwrap(), d["code"].as_str().unwrap());
        if code == "J33062" {
            platform.push(d);
        } else if let Some(root) = file.strip_suffix(&format!("/{PROBE}")) {
            let message = d["message"].as_str().unwrap();
            assert!(!message.contains("[only in"), "{message}");
            probes.push(format!("{root} {code}"));
        } else {
            found.push(d);
        }
    }
    let model = std::fs::read_to_string(root.join(".vlie/project.json")).unwrap();
    let model: Value = serde_json::from_str(&model).unwrap();
    let mut expected: Vec<String> = source_roots(&model["modules"])
        .iter()
        .map(|root| format!("{root} K03001"))
        .collect();
    expected.sort();
    probes.sort();
    assert_eq!(probes, expected);
    assert_eq!(platform.len(), 1, "{platform:?}");
    assert!(
        platform[0]["message"]
            .as_str()
            .unwrap()
            .contains("Kotlin stdlib")
    );
    found
}

const COMMON_AND_JVM: &[(&str, &str, &[&str])] = &[
    ("commonMain", "common", &[]),
    ("jvmMain", "jvm", &["commonMain"]),
];

const SHARED_JVM_AND_ANDROID: &[(&str, &str, &[&str])] = &[
    ("sharedMain", "jvm", &[]),
    ("jvmMain", "jvm", &["sharedMain"]),
    ("androidMain", "android", &["sharedMain"]),
];

const THREE_SETS: &[(&str, &str, &[&str])] = &[
    ("commonMain", "common", &[]),
    ("jvmMain", "jvm", &["commonMain"]),
    ("nativeMain", "native", &["commonMain"]),
];

/// kotlinc compiles a common source set once, so an import of its class
/// names one declaration in every compilation that refines the set.
#[test]
fn a_common_class_is_one_declaration_in_each_refining_compilation() {
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            ("app/commonMain/A.kt", "package p\n\nclass A\n"),
            (
                "app/commonMain/UsesA.kt",
                "package q\n\nimport p.A\n\nclass UsesA(val a: A)\n",
            ),
            (
                "app/jvmMain/J.kt",
                "package q\n\nimport p.A\n\nfun wrap(a: A): UsesA = UsesA(a)\n",
            ),
        ],
    );
    assert_eq!(check(dir.path()), [] as [&str; 0]);
}

/// A consumer reads the source sets its class path edge reaches, each class
/// once, and no sibling platform's class of the same name.
#[test]
fn a_consumer_reads_the_source_sets_its_edge_refines() {
    let edges = &[
        ("commonMain", "lib", "commonMain"),
        ("jvmMain", "lib", "jvmMain"),
        ("nativeMain", "lib", "nativeMain"),
    ];
    let dir = project(
        &json!([
            module("lib", THREE_SETS, &[]),
            module("app", THREE_SETS, edges)
        ]),
        &[
            ("lib/commonMain/A.kt", "package p\n\nclass A\n"),
            ("lib/jvmMain/Os.kt", "package p\n\nclass Os(val pid: Int)\n"),
            ("lib/nativeMain/Os.kt", "package p\n\nclass Os\n"),
            (
                "app/commonMain/C.kt",
                "package q\n\nimport p.A\n\nclass C(val a: A)\n",
            ),
            (
                "app/jvmMain/J.kt",
                "package q\n\nimport p.A\nimport p.Os\n\nclass J(val a: A, val os: Os)\n",
            ),
            (
                "app/nativeMain/N.kt",
                "package q\n\nimport p.A\nimport p.Os\n\nclass N(val a: A, val os: Os)\n",
            ),
        ],
    );
    assert_eq!(check(dir.path()), [] as [&str; 0]);
}

/// An edge to a shared source set stands for the module's metadata, so an
/// intermediate source set reads the dependency's shared sets compiled for
/// all of its own targets, and the common one, compiled for more, doesn't.
#[test]
fn a_shared_source_set_reads_the_shared_sets_of_its_own_targets() {
    let sets: &[(&str, &str, &[&str])] = &[
        ("commonMain", "common", &[]),
        ("threadedMain", "common", &["commonMain"]),
        ("jvmMain", "jvm", &["threadedMain"]),
        ("nativeMain", "native", &["threadedMain"]),
        ("jsMain", "js", &["commonMain"]),
    ];
    let edges = &[
        ("commonMain", "lib", "commonMain"),
        ("threadedMain", "lib", "commonMain"),
        ("jvmMain", "lib", "jvmMain"),
        ("nativeMain", "lib", "nativeMain"),
        ("jsMain", "lib", "jsMain"),
    ];
    let uses = |class: &str| format!("package q\n\nimport p.Lock\n\nclass {class}(val l: Lock)\n");
    let dir = project(
        &json!([module("lib", sets, &[]), module("app", sets, edges)]),
        &[
            ("lib/threadedMain/Lock.kt", "package p\n\nclass Lock\n"),
            ("app/threadedMain/T.kt", &uses("T")),
            ("app/commonMain/C.kt", &uses("C")),
        ],
    );
    let found = check(dir.path());
    assert!(!found.is_empty());
    assert!(
        found.iter().all(|d| d.starts_with("app/commonMain/C.kt:")),
        "{found:?}"
    );
}

/// A common factory function beside a platform class of its name leaves the
/// class's constructor callable, though one declaration names the function
/// in both compilations.
#[test]
fn a_common_factory_function_leaves_a_platform_constructor_callable() {
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            (
                "app/commonMain/Shape.kt",
                "package p\n\ninterface Shape\n\nfun Square(side: Int): Shape = object : Shape {}\n",
            ),
            (
                "app/jvmMain/Square.kt",
                "package p\n\nprivate class Square(val side: Int, val name: String) : Shape\n\n\
                 fun named(): Shape = Square(side = 1, name = \"a\")\n",
            ),
        ],
    );
    assert_eq!(check(dir.path()), [] as [&str; 0]);
}

/// A platform compilation reads one class for an `expect` class and its
/// `actual`, in its own files and in the signatures of common declarations,
/// within the module and across an edge.
#[test]
fn an_actual_class_stands_for_its_expect_class_in_a_platform_compilation() {
    let edges = &[
        ("commonMain", "lib", "commonMain"),
        ("jvmMain", "lib", "jvmMain"),
    ];
    let dir = project(
        &json!([
            module("lib", COMMON_AND_JVM, &[]),
            module("app", COMMON_AND_JVM, edges)
        ]),
        &[
            (
                "lib/commonMain/Clock.kt",
                "package p\n\nexpect class Clock() {\n    class Zone()\n}\n\n\
                 class Holder(val clock: Clock, val zone: Clock.Zone)\n\n\
                 class Box<T>(val held: T)\n\n\
                 fun boxed(): Box<Clock> = Box(Clock())\n",
            ),
            (
                "lib/jvmMain/Clock.kt",
                "package p\n\nactual class Clock actual constructor() {\n    \
                 actual class Zone actual constructor()\n    fun nanos(): Long = 1L\n}\n\n\
                 fun own(h: Holder): Clock = h.clock\n\n\
                 fun zone(h: Holder): Clock.Zone = h.zone\n",
            ),
            (
                "app/jvmMain/J.kt",
                "package q\n\nimport p.Box\nimport p.Clock\nimport p.Holder\nimport p.boxed\n\n\
                 fun read(h: Holder): Long = h.clock.nanos()\n\n\
                 fun all(): Box<Clock> = boxed()\n",
            ),
            (
                "app/commonMain/C.kt",
                "package q\n\nimport p.Clock\n\nfun early(c: Clock): Clock = c\n",
            ),
        ],
    );
    assert_eq!(check(dir.path()), [] as [&str; 0]);
}

/// A common signature that names an `expect` class and an override or type
/// argument that names its `actual` agree in every check: in the common file's
/// own platform view, in the platform source set and in another module.
#[test]
fn an_override_or_bound_over_an_expect_class_accepts_its_actual() {
    let edges = &[
        ("commonMain", "lib", "commonMain"),
        ("jvmMain", "lib", "jvmMain"),
    ];
    let uses = |name: &str| {
        format!(
            "package {name}\n\nimport p.Clock\nimport p.Num\nimport p.Src\n\n\
             class {name}Src : Src {{\n    override fun clock(): Clock = Clock()\n    \
             override val held: Clock = Clock()\n}}\n\n\
             fun {name}Read(n: Num<Clock>): Clock = n.t\n"
        )
    };
    let dir = project(
        &json!([
            module("lib", COMMON_AND_JVM, &[]),
            module("app", COMMON_AND_JVM, edges)
        ]),
        &[
            (
                "lib/commonMain/Clock.kt",
                "package p\n\nexpect class Clock()\n\nclass Num<T : Clock>(val t: T)\n\n\
                 interface Src {\n    fun clock(): Clock\n    val held: Clock\n}\n",
            ),
            (
                "lib/jvmMain/Clock.jvm.kt",
                "package p\n\nactual class Clock actual constructor()\n",
            ),
            ("lib/commonMain/Early.kt", &uses("early")),
            ("lib/jvmMain/Own.kt", &uses("own")),
            ("app/commonMain/Shared.kt", &uses("shared")),
            ("app/jvmMain/Far.kt", &uses("far")),
        ],
    );
    assert_eq!(check(dir.path()), [] as [&str; 0]);
}

/// The Java check of a type argument reads a common class's bound as the
/// `actual` the Java file sees.
#[test]
fn a_java_use_of_a_common_class_checks_its_bound_against_the_actual() {
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            (
                "app/commonMain/Clock.kt",
                "package p\n\nexpect class Clock()\n\nclass Held<T : Clock>\n",
            ),
            (
                "app/jvmMain/Clock.jvm.kt",
                "package p\n\nactual class Clock actual constructor()\n",
            ),
            (
                "app/jvmMain/Use.java",
                "package p;\n\nclass Use {\n    Held<Clock> held;\n    Held<String> wrong;\n}\n",
            ),
        ],
    );
    assert_eq!(check(dir.path()), ["app/jvmMain/Use.java:4 J09003"]);
}

/// The same checks still report a type that isn't the `actual`.
#[test]
fn an_override_or_bound_over_an_expect_class_rejects_another_class() {
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            (
                "app/commonMain/Clock.kt",
                "package p\n\nexpect class Clock()\n\nclass Other\n\n\
                 class Num<T : Clock>(val t: T)\n\n\
                 interface Src {\n    fun clock(): Clock\n    val held: Clock\n}\n",
            ),
            (
                "app/jvmMain/Clock.jvm.kt",
                "package p\n\nactual class Clock actual constructor()\n",
            ),
            (
                "app/jvmMain/J.kt",
                "package p\n\nclass J : Src {\n    override fun clock(): Other = Other()\n    \
                 override val held: Other = Other()\n}\n\nfun read(n: Num<Other>): Int = 1\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/jvmMain/J.kt:3 K13007",
            "app/jvmMain/J.kt:4 K13008",
            "app/jvmMain/J.kt:7 K09006",
        ]
    );
}

/// A common declaration's signature names what the common source set's class
/// path holds, whichever compilation reads it. A library only the platform
/// source set depends on leaves the common signature's type unknown there
/// too, so a use of it reports nothing, not even against a platform function
/// of the member's name, while the platform source set's own use of the
/// library is checked.
#[test]
fn a_common_signature_resolves_against_the_common_class_path() {
    let dir = project(
        &json!([
            module("lib", COMMON_AND_JVM, &[]),
            module("app", COMMON_AND_JVM, &[("jvmMain", "lib", "jvmMain")])
        ]),
        &[
            ("lib/commonMain/Box.kt", "package p\n\nclass Box\n"),
            (
                "app/commonMain/Holder.kt",
                "package q\n\nimport p.Box\n\nclass Holder(val box: Box)\n",
            ),
            (
                "app/jvmMain/J.kt",
                "package q\n\nimport p.Box\n\nfun shared(h: Holder) = h.box.nope()\n\n\
                 fun own(b: Box) = b.gone()\n\n\
                 fun nope(text: String) = text\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Holder.kt:2 K03001",
            "app/commonMain/Holder.kt:4 K06001",
            "app/jvmMain/J.kt:6 K06004",
        ]
    );
}

/// A view's own private, generic and anonymous declarations stay its
/// own, though its file's declarations are named by the common source set.
#[test]
fn a_common_file_reaches_its_private_declarations_in_each_compilation() {
    let source = "package p\n\n\
        private class Hidden(val n: Int)\n\n\
        private fun secret(): Hidden = Hidden(1)\n\n\
        private val shared: Hidden = secret()\n\n\
        private fun named(): Hidden = p.secret()\n\n\
        interface Shape { fun area(): Int }\n\n\
        fun <T> same(t: T): T {\n    val u: T = t\n    return u\n}\n\n\
        fun shape(): Shape = object : Shape {\n    \
        private val side: Int = shared.n\n    \
        override fun area(): Int = same(side)\n}\n";
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[("app/commonMain/Shapes.kt", source)],
    );
    assert_eq!(check(dir.path()), [] as [&str; 0]);
}

/// A common file uses its private type alias, and the private setter of its
/// property, in every compilation. Another file of the source set reaches
/// neither, nor a private class.
#[test]
fn a_common_file_reaches_its_private_aliases_and_setters_in_each_compilation() {
    let own = "package p\n\n\
        private class Hidden(val n: Int)\n\n\
        private typealias Alias = Hidden\n\n\
        var count: Int = 0\n    private set\n\n\
        private fun use(a: Alias): Int {\n    \
        count = a.n\n    return Alias(count).n\n}\n\n\
        fun used(): Int = use(Hidden(1))\n";
    let other = "package p\n\n\
        fun set() {\n    count = 1\n}\n\n\
        fun alias(a: Alias) {}\n\n\
        fun hidden(h: Hidden) {}\n";
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            ("app/commonMain/Own.kt", own),
            ("app/commonMain/Other.kt", other),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Other.kt:3 K04003",
            "app/commonMain/Other.kt:6 K04001",
            "app/commonMain/Other.kt:6 K04004",
            "app/commonMain/Other.kt:8 K04001",
            "app/commonMain/Other.kt:8 K04004",
        ]
    );
}

/// A function of a common file whose implicit return type depends on itself is
/// one error, at its declaration, in every compilation that reads the file.
#[test]
fn a_common_implicit_return_cycle_is_reported_at_its_declaration_alone() {
    let source = "package p\n\n\
        fun own() = own()\n\
        fun first() = second()\n\
        fun second() = first()\n\n\
        class Box {\n    fun member() = member()\n}\n\n\
        fun caller(): Int = own()\n";
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[("app/commonMain/Cycle.kt", source)],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Cycle.kt:10 K10001",
            "app/commonMain/Cycle.kt:2 K10001",
            "app/commonMain/Cycle.kt:3 K10001",
            "app/commonMain/Cycle.kt:4 K10001",
            "app/commonMain/Cycle.kt:7 K10001",
        ]
    );
}

/// A Java file of a source set two JVM targets share uses its own auxiliary
/// and deprecated classes without a warning, and has its own classes checked,
/// in every compilation.
#[test]
fn a_shared_java_file_owns_its_declarations_in_each_compilation() {
    let source = "package p;\n\n\
        public class Use {\n    \
        @Deprecated static class Old { static int n = 1; }\n    \
        int old() { return Old.n; }\n    \
        Helper helper() { return null; }\n    \
        int read() { return Helper.n; }\n}\n\n\
        class Helper implements Runnable2 { static int n = 1; }\n\n\
        interface Runnable2 { void run(); }\n";
    let mut app = module("app", SHARED_JVM_AND_ANDROID, &[]);
    for compilation in app["compilations"].as_array_mut().unwrap() {
        compilation["java_compiler_args"] = json!(["-Xlint:all"]);
    }
    let dir = project(&json!([app]), &[("app/sharedMain/p/Use.java", source)]);
    assert_eq!(check(dir.path()), ["app/sharedMain/p/Use.java:9 J13008"]);
    // No compilation is named, because all of them report it.
    let found = diagnostics(dir.path());
    let message = found[0]["message"].as_str().unwrap();
    assert!(!message.contains("[only in"), "{message}");
}

/// Two classes of one name in the source sets a compilation reads redeclare
/// each other (`K05002`, only in the compilation that sees both) and remain a
/// real import ambiguity (`K03007`), which one identity per declaration must
/// not hide.
#[test]
fn an_import_of_two_declared_classes_stays_ambiguous() {
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            ("app/commonMain/A.kt", "package p\n\nclass A\n"),
            ("app/jvmMain/A.kt", "package p\n\nclass A(val n: Int)\n"),
            (
                "app/jvmMain/J.kt",
                "package q\n\nimport p.A\n\nclass J(val a: A)\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/A.kt:2 K05002",
            "app/jvmMain/A.kt:2 K05002",
            "app/jvmMain/J.kt:2 K03007",
        ]
    );
    let found = diagnostics(dir.path());
    let common_redecl = found
        .iter()
        .find(|d| d["file"] == "app/commonMain/A.kt" && d["code"] == "K05002")
        .expect("commonMain/A.kt should report K05002");
    let message = common_redecl["message"].as_str().unwrap();
    assert!(message.contains("[only in jvmMain]"), "{message}");
}

/// An `actual` extension stands for its `expect`, so a call neither takes has
/// one candidate, and a common file's gets the same report from every
/// compilation that reads it, as kotlinc gives it once.
#[test]
fn an_actual_extension_and_its_expect_are_one_candidate() {
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            (
                "app/commonMain/Pad.kt",
                "package p\n\nclass Sheet\nclass Other\n\nexpect fun Sheet.pad(n: Int): Int\n\n\
                 fun common(s: Sheet, o: Other): Int = s.pad(1) + o.pad(1)\n",
            ),
            (
                "app/jvmMain/Pad.jvm.kt",
                "package p\n\nactual fun Sheet.pad(n: Int): Int = n\n\n\
                 fun platform(s: Sheet, o: Other): Int = s.pad(1) + o.pad(1)\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Pad.kt:7 K06011",
            "app/jvmMain/Pad.jvm.kt:4 K06011"
        ]
    );
}

/// A class name used as a value is its companion object, looked up in the
/// class the reader sees: the `actual` class in a platform compilation, the
/// `expect` class in the common one.
#[test]
fn a_class_name_is_a_value_by_the_companion_the_reader_sees() {
    let dir = project(
        &json!([module("app", COMMON_AND_JVM, &[])]),
        &[
            (
                "app/commonMain/Api.kt",
                "package p\n\nexpect class Plain()\n\n\
                 expect class Named() {\n    companion object\n}\n\n\
                 fun plain(): Any = Plain\n\nfun named(): Any = Named\n",
            ),
            (
                "app/jvmMain/Jvm.kt",
                "package p\n\nactual class Plain actual constructor() {\n    \
                 companion object\n}\n\n\
                 actual class Named actual constructor() {\n    \
                 actual companion object\n}\n\nclass Bare\n\n\
                 fun ownPlain(): Any = Plain\n\nfun ownNamed(): Any = Named\n\n\
                 fun ownBare(): Any = Bare\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Api.kt:8 K06009",
            "app/jvmMain/Jvm.kt:16 K06009"
        ]
    );
}

/// A platform view (`jvmMain`, `androidMain`) refining a shared source set
/// (`javaMain`) resolves inline callables from its own archive copy before
/// diagnosing K19009: valid non-local returns in inline lambdas stay clean,
/// while non-inline and `crossinline` lambdas keep K19009 in every view.
#[test]
fn a_platform_view_resolves_inline_callable_for_non_local_return() {
    inline_callables::run_non_local_return_check();
}

/// The JVM standard library fixture holding `kotlin/*.kotlin_builtins`.
fn stdlib_slice_jar() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
    json!([{
        "id": "org.jetbrains.kotlin:kotlin-stdlib:2.4.20",
        "group": "org.jetbrains.kotlin",
        "artifact": "kotlin-stdlib",
        "version": "2.4.20",
        "path": path.to_string_lossy(),
        "scope": "jvm",
    }])
}

/// Attach jar pool entry 0 to every named compilation of `module`.
fn attach_archive_to(module: &mut Value, compilations: &[&str]) {
    module["dependency_refs"] = json!(
        compilations
            .iter()
            .map(|scope| json!({ "ref": 0, "scope": scope }))
            .collect::<Vec<_>>()
    );
    for compilation in module["compilations"].as_array_mut().unwrap() {
        let name = compilation["name"].as_str().unwrap();
        if compilations.contains(&name) {
            compilation["classpath"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "ref": 0 }));
        }
    }
}

/// A common property declared with `Int` stays compatible with `Int` in a
/// refining JVM view whose classpath supplies the JVM standard library,
/// while an incompatible type (`Boolean`) is still reported uniformly.
#[test]
fn a_common_property_initializer_matches_a_platform_stdlib_type() {
    let mut app = module("app", COMMON_AND_JVM, &[]);
    attach_archive_to(&mut app, &["jvmMain"]);
    let dir = project_with_jars(
        &json!([app]),
        &stdlib_slice_jar(),
        &[
            (
                "app/commonMain/Common.kt",
                "package p\n\n\
                 class Counter {\n    \
                 var current: Int = 0\n    \
                 inner class Mark {\n        \
                 val start: Int = current\n        \
                 val wrong: Boolean = current\n    \
                 }\n\
                 }\n",
            ),
            (
                "app/jvmMain/Jvm.kt",
                "package p\n\n\
                 fun read(counter: Counter): Int {\n    \
                 val ok: Int = counter.current\n    \
                 val bad: Boolean = counter.current\n    \
                 return ok\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Common.kt:6 K08001",
            "app/jvmMain/Jvm.kt:4 K08001",
        ]
    );
    let found = diagnostics(dir.path());
    let common_msg = found
        .iter()
        .find(|d| d["file"] == "app/commonMain/Common.kt")
        .unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(!common_msg.contains("[only in"), "{common_msg}");
}

/// An inherited common method taking `String` parameters stays callable with
/// `String` literals in a refining JVM test view whose classpath supplies
/// the JVM standard library, while an incompatible argument (`Boolean` for
/// `Int`) is still reported uniformly.
#[test]
fn a_common_inherited_call_matches_a_platform_stdlib_parameter_type() {
    let sets: &[(&str, &str, &[&str])] = &[
        ("commonMain", "common", &[]),
        ("jvmMain", "jvm", &["commonMain"]),
        ("commonTest", "common", &[]),
        ("jvmTest", "jvm", &["commonTest"]),
    ];
    let mut app = module("app", sets, &[]);
    for compilation in app["compilations"].as_array_mut().unwrap() {
        match compilation["name"].as_str().unwrap() {
            "commonTest" => {
                compilation["depends_on"] = json!(["commonMain"]);
                compilation["friend_compilations"] = json!(["commonMain"]);
            }
            "jvmTest" => {
                compilation["depends_on"] = json!(["jvmMain"]);
                compilation["friend_compilations"] = json!(["jvmMain"]);
            }
            _ => {}
        }
    }
    attach_archive_to(&mut app, &["jvmMain", "jvmTest"]);
    let dir = project_with_jars(
        &json!([app]),
        &stdlib_slice_jar(),
        &[
            (
                "app/commonTest/Suite.kt",
                "package p\n\n\
                 open class Base {\n    \
                 fun checkName(name: String, expected: String) = name == expected\n    \
                 fun checkCount(n: Int) = n > 0\n\
                 }\n\n\
                 class Suite : Base() {\n    \
                 fun run() = checkName(\"sample\", \"sample\")\n    \
                 fun bad() = checkCount(true)\n\
                 }\n",
            ),
            (
                "app/jvmTest/JvmSuite.kt",
                "package p\n\n\
                 class JvmSuite : Base() {\n    \
                 fun jvmRun() = checkName(\"sample\", \"sample\")\n    \
                 fun jvmBad() = checkCount(true)\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonTest/Suite.kt:9 K11003",
            "app/jvmTest/JvmSuite.kt:4 K11003",
        ]
    );
    let found = diagnostics(dir.path());
    let common_msg = found
        .iter()
        .find(|d| d["file"] == "app/commonTest/Suite.kt")
        .unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(!common_msg.contains("[only in"), "{common_msg}");
}

/// A safe call that forwards a callback over the caller's bounded type
/// parameter infers it for the callee's parameter in every view of the common
/// file, whichever of the views have a standard library, while an invariant
/// argument outside the callee's bound, or two that disagree, stay errors in
/// all of them.
#[test]
fn a_common_safe_call_forwards_a_bounded_callback_in_each_view() {
    let sets: &[(&str, &str, &[&str])] = &[
        ("commonMain", "common", &[]),
        ("jvmMain", "jvm", &["commonMain"]),
        ("nativeMain", "common", &["commonMain"]),
        ("linuxX64Main", "native", &["nativeMain"]),
        ("iosArm64Main", "native", &["nativeMain"]),
    ];
    let with_stdlib: &[&[&str]] = &[
        &[],
        &["jvmMain"],
        &["commonMain", "jvmMain"],
        &["linuxX64Main", "iosArm64Main"],
        &["commonMain", "nativeMain", "linuxX64Main"],
    ];
    for compilations in with_stdlib {
        let mut app = module("app", sets, &[]);
        attach_archive_to(&mut app, compilations);
        let dir = project_with_jars(
            &json!([app]),
            &stdlib_slice_jar(),
            &[(
                "app/commonMain/Server.kt",
                "package p\n\n\
                 interface Note\n\
                 interface Other\n\
                 interface Later<out R>\n\
                 class Box<V>\n\n\
                 open class Protocol {\n    \
                 fun <T : Note> bind(handler: (T) -> Unit) {}\n    \
                 fun <T : Note> bindLater(name: String, handler: (note: T) -> Later<Unit>) {}\n    \
                 fun <T : Note> hold(box: Box<T>) {}\n    \
                 fun <T : Note> pair(first: Box<T>, second: Box<T>) {}\n\
                 }\n\n\
                 class Session : Protocol()\n\n\
                 fun <T : Note> dispatch(session: Session?, handler: (T) -> Unit) {\n    \
                 session?.bind(handler)\n\
                 }\n\n\
                 fun <T : Note> dispatchLater(session: Session?, handler: (T) -> Later<Unit>) {\n    \
                 session?.bindLater(\"name\", handler)\n\
                 }\n\n\
                 fun <T : Other> outsideBound(session: Session?, box: Box<T>) {\n    \
                 session?.hold(box)\n\
                 }\n\n\
                 fun <T : Note, U : Note> twoArguments(session: Session?, a: Box<T>, b: Box<U>) {\n    \
                 session?.pair(a, b)\n\
                 }\n",
            )],
        );
        let found = diagnostics(dir.path());
        assert_eq!(
            positions(&found),
            [
                "app/commonMain/Server.kt:25 K10005",
                "app/commonMain/Server.kt:29 K10004",
            ],
            "standard library in {compilations:?}: {found:?}"
        );
        for d in found {
            let message = d["message"].as_str().unwrap();
            assert!(
                !message.contains("[only in"),
                "standard library in {compilations:?}: {message}"
            );
        }
    }
}

/// The callback a safe call forwards can return a library class that the
/// Native views don't have: they report each written use of its name, as
/// kotlinc does, and the call reports no incompatible bounds in any view.
#[test]
fn a_forwarded_callback_over_an_absent_library_class_has_no_bound_error() {
    let sets: &[(&str, &str, &[&str])] = &[
        ("commonMain", "common", &[]),
        ("nativeMain", "common", &["commonMain"]),
        ("linuxX64Main", "native", &["nativeMain"]),
    ];
    let library = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/kmplib-metadata-1.0.jar");
    let jars = json!([{
        "id": "fixture:kmplib:1.0",
        "group": "fixture",
        "artifact": "kmplib",
        "version": "1.0",
        "path": library.to_string_lossy(),
        "scope": "commonMain",
    }]);
    let mut app = module("app", sets, &[]);
    attach_archive_to(&mut app, &["commonMain"]);
    let dir = project_with_jars(
        &json!([app]),
        &jars,
        &[(
            "app/commonMain/Server.kt",
            "package p\n\n\
             import fixture.lib.CommonApi\n\n\
             interface Note\n\n\
             class Session {\n    \
             fun <T : Note> bind(name: String, handler: (note: T) -> CommonApi) {}\n\
             }\n\n\
             fun <T : Note> dispatch(session: Session?, handler: (T) -> CommonApi) {\n    \
             session?.bind(\"name\", handler)\n\
             }\n",
        )],
    );
    let found = diagnostics(dir.path());
    assert_eq!(
        positions(&found),
        [
            "app/commonMain/Server.kt:10 K06001",
            "app/commonMain/Server.kt:2 K03001",
            "app/commonMain/Server.kt:7 K06001",
        ]
    );
    for d in found {
        let message = d["message"].as_str().unwrap();
        assert!(message.contains("[only in"), "{message}");
    }
}

/// Builtin supertypes (`Number`, `Enum`), generic builtin containers
/// (`List<String>`), and JVM overrides of common members stay compatible when
/// only the platform compilation has the standard library, while real
/// mismatches still fail.
#[test]
fn common_supertypes_generics_and_overrides_match_a_platform_stdlib() {
    let mut app = module("app", COMMON_AND_JVM, &[]);
    attach_archive_to(&mut app, &["jvmMain"]);
    let dir = project_with_jars(
        &json!([app]),
        &stdlib_slice_jar(),
        &[
            (
                "app/commonMain/Common.kt",
                "package p\n\n\
                 enum class Color { RED }\n\n\
                 interface Repo {\n    \
                 val count: Int\n    \
                 fun names(): List<String>\n    \
                 fun label(id: Int): String\n\
                 }\n\n\
                 fun checkCommon(r: Repo, c: Color) {\n    \
                 val n: Number = r.count\n    \
                 val e: Enum<Color> = c\n    \
                 val xs: List<String> = r.names()\n    \
                 val bad: Boolean = r.count\n\
                 }\n",
            ),
            (
                "app/jvmMain/Jvm.kt",
                "package p\n\n\
                 class JvmRepo(override val count: Int, private val items: List<String>) : Repo {\n    \
                 override fun names(): List<String> = items\n    \
                 override fun label(id: Int): String = id.toString()\n\
                 }\n\n\
                 class BadRepo(private val items: List<String>) : Repo {\n    \
                 override val count: String = \"\"\n    \
                 override fun names(): List<String> = items\n    \
                 override fun label(id: Int): Int = id\n\
                 }\n\n\
                 fun checkJvm(r: Repo, c: Color) {\n    \
                 val n: Number = r.count\n    \
                 val e: Enum<Color> = c\n    \
                 val xs: List<String> = r.names()\n    \
                 val s: String = r.label(1)\n    \
                 val bad: Boolean = r.count\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Common.kt:14 K08001",
            "app/jvmMain/Jvm.kt:10 K13007",
            "app/jvmMain/Jvm.kt:18 K08001",
            "app/jvmMain/Jvm.kt:8 K13008",
        ]
    );
    let found = diagnostics(dir.path());
    let common_msg = found
        .iter()
        .find(|d| d["file"] == "app/commonMain/Common.kt")
        .unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(!common_msg.contains("[only in"), "{common_msg}");
}

/// Locate a `kotlinc` distribution library (`kotlin-stdlib-js.klib`,
/// `kotlin-stdlib-wasm-js.klib`) beside the detected Kotlin stdlib or
/// alongside `kotlinc` on `PATH`.
fn kotlinc_lib(name: &str) -> Option<std::path::PathBuf> {
    if let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib()
        && let Some(candidate) = stdlib.parent().map(|dir| dir.join(name))
        && candidate.is_file()
    {
        return Some(candidate);
    }
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let bin = dir.join(if cfg!(windows) {
            "kotlinc.bat"
        } else {
            "kotlinc"
        });
        if !bin.is_file() {
            continue;
        }
        let resolved = std::fs::canonicalize(&bin).unwrap_or(bin);
        if let Some(candidate) = resolved
            .parent()
            .and_then(|p| p.parent())
            .map(|root| root.join("lib").join(name))
            && candidate.is_file()
        {
            return Some(candidate);
        }
    }
    None
}

/// `kotlin.Any` members (`toString`, `hashCode`, `equals`) work across
/// classes, data classes, enums, interfaces, and objects in both a stdlib-less
/// common compilation and a refining JVM view, and written builtin supertypes
/// (`Throwable`, `kotlin.Throwable`, `Comparable<T>`) keep their hierarchy and
/// open modality in both views.
#[test]
fn common_any_members_and_written_builtin_supertypes_work_across_views() {
    let mut app = module("app", COMMON_AND_JVM, &[]);
    attach_archive_to(&mut app, &["jvmMain"]);
    let dir = project_with_jars(
        &json!([app]),
        &stdlib_slice_jar(),
        &[
            (
                "app/commonMain/Common.kt",
                "package p\n\n\
                 class C\n\
                 data class D(val x: Int)\n\
                 enum class E { A }\n\
                 interface I\n\
                 object O\n\n\
                 class Custom {\n    \
                 override fun toString(): String = \"custom\"\n    \
                 override fun hashCode(): Int = 1\n    \
                 override fun equals(other: Any?): Boolean = other is Custom\n\
                 }\n\n\
                 open class MyError : Throwable()\n\
                 open class QualError : kotlin.Throwable()\n\
                 class V(val n: Int) : Comparable<V> {\n    \
                 override fun compareTo(other: V): Int = 0\n\
                 }\n\n\
                 fun useCommon(c: C, d: D, e: E, i: I, o: O) {\n    \
                 val s1: String = c.toString()\n    \
                 val h1: Int = c.hashCode()\n    \
                 val eq1: Boolean = c.equals(c)\n    \
                 val s2: String = d.toString()\n    \
                 val h2: Int = d.hashCode()\n    \
                 val eq2: Boolean = d.equals(d)\n    \
                 val s3: String = e.toString()\n    \
                 val h3: Int = e.hashCode()\n    \
                 val eq3: Boolean = e.equals(e)\n    \
                 val s4: String = i.toString()\n    \
                 val h4: Int = i.hashCode()\n    \
                 val eq4: Boolean = i.equals(i)\n    \
                 val s5: String = o.toString()\n    \
                 val h5: Int = o.hashCode()\n    \
                 val eq5: Boolean = o.equals(o)\n    \
                 val t1: Throwable = MyError()\n    \
                 val t2: Throwable = QualError()\n    \
                 val cmp: Comparable<V> = V(1)\n    \
                 val bad: Boolean = c.hashCode()\n\
                 }\n\n\
                 fun throwOk() {\n    \
                 throw MyError()\n\
                 }\n\n\
                 fun throwBad() {\n    \
                 throw C()\n\
                 }\n",
            ),
            (
                "app/jvmMain/Jvm.kt",
                "package p\n\n\
                 fun useJvm(c: C, d: D, e: E, i: I, o: O) {\n    \
                 val s1: String = c.toString()\n    \
                 val h1: Int = c.hashCode()\n    \
                 val eq1: Boolean = c.equals(c)\n    \
                 val s2: String = d.toString()\n    \
                 val h2: Int = d.hashCode()\n    \
                 val eq2: Boolean = d.equals(d)\n    \
                 val s3: String = e.toString()\n    \
                 val h3: Int = e.hashCode()\n    \
                 val eq3: Boolean = e.equals(e)\n    \
                 val s4: String = i.toString()\n    \
                 val h4: Int = i.hashCode()\n    \
                 val eq4: Boolean = i.equals(i)\n    \
                 val s5: String = o.toString()\n    \
                 val h5: Int = o.hashCode()\n    \
                 val eq5: Boolean = o.equals(o)\n    \
                 val t1: Throwable = MyError()\n    \
                 val t2: Throwable = QualError()\n    \
                 val cmp: Comparable<V> = V(1)\n    \
                 val bad: Int = i.toString()\n\
                 }\n\n\
                 fun jvmThrowOk() {\n    \
                 throw MyError()\n\
                 }\n\n\
                 fun jvmThrowBad() {\n    \
                 throw C()\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Common.kt:39 K08001",
            "app/commonMain/Common.kt:47 K23001",
            "app/jvmMain/Jvm.kt:21 K08001",
            "app/jvmMain/Jvm.kt:29 K23001",
        ]
    );
    for d in diagnostics(dir.path()) {
        let msg = d["message"].as_str().unwrap();
        assert!(!msg.contains("[only in"), "{msg}");
    }
}

/// Functional interfaces extending common interfaces with builtin parameter
/// and return types, plus local classes and anonymous objects implementing
/// common or builtin supertypes, stay compatible across common and JVM views.
#[test]
fn common_fun_interface_local_and_anonymous_supertypes_match_platform_stdlib() {
    let mut app = module("app", COMMON_AND_JVM, &[]);
    attach_archive_to(&mut app, &["jvmMain"]);
    let dir = project_with_jars(
        &json!([app]),
        &stdlib_slice_jar(),
        &[
            (
                "app/commonMain/Common.kt",
                "package p\n\n\
                 interface BaseMapper {\n    \
                 fun map(x: Int): String\n\
                 }\n\n\
                 fun interface StringMapper : BaseMapper\n\n\
                 fun checkCommon() {\n    \
                 val mapper = StringMapper { n -> n.toString() }\n    \
                 val ok: String = mapper.map(1)\n    \
                 val anon: Comparable<Int> = object : Comparable<Int> {\n        \
                 override fun compareTo(other: Int): Int = 0\n    \
                 }\n    \
                 class Local : BaseMapper {\n        \
                 override fun map(x: Int): String = x.toString()\n    \
                 }\n    \
                 val localOk: String = Local().map(2)\n    \
                 val bad: Boolean = mapper.map(1).hashCode()\n\
                 }\n",
            ),
            (
                "app/jvmMain/Jvm.kt",
                "package p\n\n\
                 fun checkJvm() {\n    \
                 val mapper = StringMapper { n -> n.toString() }\n    \
                 val ok: String = mapper.map(1)\n    \
                 val anon: Comparable<Int> = object : Comparable<Int> {\n        \
                 override fun compareTo(other: Int): Int = 0\n    \
                 }\n    \
                 class Local : BaseMapper {\n        \
                 override fun map(x: Int): String = x.toString()\n    \
                 }\n    \
                 val localOk: String = Local().map(2)\n    \
                 val bad: Boolean = mapper.map(1).hashCode()\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Common.kt:18 K08001",
            "app/jvmMain/Jvm.kt:12 K08001",
        ]
    );
    for d in diagnostics(dir.path()) {
        let msg = d["message"].as_str().unwrap();
        assert!(!msg.contains("[only in"), "{msg}");
    }
}

/// Common Kotlin declarations stay compatible in JS and Wasm platform views
/// whose classpaths supply `kotlin-stdlib-js.klib` and
/// `kotlin-stdlib-wasm-js.klib` while `commonMain` has no standard library.
#[test]
fn common_types_stay_compatible_in_js_and_wasm_stdlib_views() {
    let Some(js_stdlib) = kotlinc_lib("kotlin-stdlib-js.klib") else {
        vlie_test_support::lacks("a kotlinc distribution's kotlin-stdlib-js.klib", true);
        return;
    };
    let Some(wasm_stdlib) = kotlinc_lib("kotlin-stdlib-wasm-js.klib") else {
        vlie_test_support::lacks("a kotlinc distribution's kotlin-stdlib-wasm-js.klib", true);
        return;
    };
    let sets: &[(&str, &str, &[&str])] = &[
        ("commonMain", "common", &[]),
        ("jsMain", "js", &["commonMain"]),
        ("wasmJsMain", "wasm", &["commonMain"]),
    ];
    let mut app = module("app", sets, &[]);
    app["dependency_refs"] = json!([
        { "ref": 0, "scope": "jsMain" },
        { "ref": 1, "scope": "wasmJsMain" },
    ]);
    for compilation in app["compilations"].as_array_mut().unwrap() {
        match compilation["name"].as_str().unwrap() {
            "jsMain" => compilation["classpath"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "ref": 0 })),
            "wasmJsMain" => compilation["classpath"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "ref": 1 })),
            _ => {}
        }
    }
    let jars = json!([
        {
            "id": "kotlin:kotlin-stdlib-js:2.4.20",
            "group": "kotlin",
            "artifact": "kotlin-stdlib-js",
            "version": "2.4.20",
            "path": js_stdlib.to_string_lossy(),
            "scope": "jsMain",
        },
        {
            "id": "kotlin:kotlin-stdlib-wasm-js:2.4.20",
            "group": "kotlin",
            "artifact": "kotlin-stdlib-wasm-js",
            "version": "2.4.20",
            "path": wasm_stdlib.to_string_lossy(),
            "scope": "wasmJsMain",
        },
    ]);
    let dir = project_with_jars(
        &json!([app]),
        &jars,
        &[
            (
                "app/commonMain/Common.kt",
                "package p\n\n\
                 open class MyError : Throwable()\n\
                 class Counter {\n    \
                 var current: Int = 0\n    \
                 fun describe(label: String): String = label\n\
                 }\n\n\
                 fun checkCommon(c: Counter) {\n    \
                 val n: Int = c.current\n    \
                 val s: String = c.describe(\"ok\")\n    \
                 val t: Throwable = MyError()\n    \
                 val bad: Boolean = c.current\n\
                 }\n",
            ),
            (
                "app/jsMain/Js.kt",
                "package p\n\n\
                 fun checkJs(c: Counter) {\n    \
                 val n: Int = c.current\n    \
                 val s: String = c.describe(\"js\")\n    \
                 val t: Throwable = MyError()\n    \
                 val bad: Boolean = c.current\n\
                 }\n",
            ),
            (
                "app/wasmJsMain/Wasm.kt",
                "package p\n\n\
                 fun checkWasm(c: Counter) {\n    \
                 val n: Int = c.current\n    \
                 val s: String = c.describe(\"wasm\")\n    \
                 val t: Throwable = MyError()\n    \
                 val bad: Boolean = c.current\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Common.kt:12 K08001",
            "app/jsMain/Js.kt:6 K08001",
            "app/wasmJsMain/Wasm.kt:6 K08001",
        ]
    );
    for d in diagnostics(dir.path()) {
        let msg = d["message"].as_str().unwrap();
        assert!(!msg.contains("[only in"), "{msg}");
    }
}

/// Declarations read from a composite metadata archive (`kmplib-metadata-1.0.jar`)
/// in a stdlib-less `commonMain` stay compatible with `String` in a refining
/// `jsMain` view carrying `kmplib-js-1.0.klib` and `kotlin-stdlib-js.klib`.
#[test]
fn common_metadata_klib_types_stay_compatible_with_platform_stdlib() {
    let Some(js_stdlib) = kotlinc_lib("kotlin-stdlib-js.klib") else {
        vlie_test_support::lacks("a kotlinc distribution's kotlin-stdlib-js.klib", true);
        return;
    };
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let sets: &[(&str, &str, &[&str])] = &[
        ("commonMain", "common", &[]),
        ("jsMain", "js", &["commonMain"]),
    ];
    let mut app = module("app", sets, &[]);
    app["dependency_refs"] = json!([
        { "ref": 0, "scope": "commonMain" },
        { "ref": 1, "scope": "jsMain" },
        { "ref": 2, "scope": "jsMain" },
    ]);
    for compilation in app["compilations"].as_array_mut().unwrap() {
        match compilation["name"].as_str().unwrap() {
            "commonMain" => compilation["classpath"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "ref": 0 })),
            "jsMain" => {
                let cp = compilation["classpath"].as_array_mut().unwrap();
                cp.push(json!({ "ref": 1 }));
                cp.push(json!({ "ref": 2 }));
            }
            _ => {}
        }
    }
    let jars = json!([
        {
            "id": "fixture:kmplib:1.0",
            "group": "fixture",
            "artifact": "kmplib",
            "version": "1.0",
            "path": fixtures.join("kmplib-metadata-1.0.jar").to_string_lossy(),
            "scope": "commonMain",
        },
        {
            "id": "fixture:kmplib-js:1.0",
            "group": "fixture",
            "artifact": "kmplib-js",
            "version": "1.0",
            "path": fixtures.join("kmplib-js-1.0.klib").to_string_lossy(),
            "scope": "jsMain",
        },
        {
            "id": "kotlin:kotlin-stdlib-js:2.4.20",
            "group": "kotlin",
            "artifact": "kotlin-stdlib-js",
            "version": "2.4.20",
            "path": js_stdlib.to_string_lossy(),
            "scope": "jsMain",
        },
    ]);
    let dir = project_with_jars(
        &json!([app]),
        &jars,
        &[
            (
                "app/commonMain/Common.kt",
                "package p\n\n\
                 import fixture.lib.CommonApi\n\
                 import fixture.lib.commonFun\n\n\
                 fun take(s: String): String = s\n\n\
                 fun checkCommon() {\n    \
                 val a: String = CommonApi().greet()\n    \
                 val b: Int = commonFun()\n    \
                 val c: String = take(a)\n    \
                 val bad: Boolean = commonFun()\n\
                 }\n",
            ),
            (
                "app/jsMain/Js.kt",
                "package p\n\n\
                 import fixture.lib.CommonApi\n\
                 import fixture.lib.commonFun\n\n\
                 fun checkJs() {\n    \
                 val a: String = CommonApi().greet()\n    \
                 val b: Int = commonFun()\n    \
                 val c: String = take(a)\n    \
                 val bad: Int = CommonApi().greet()\n\
                 }\n",
            ),
        ],
    );
    assert_eq!(
        check(dir.path()),
        [
            "app/commonMain/Common.kt:11 K08001",
            "app/jsMain/Js.kt:9 K08001",
        ]
    );
    for d in diagnostics(dir.path()) {
        let msg = d["message"].as_str().unwrap();
        assert!(!msg.contains("[only in"), "{msg}");
    }
}
