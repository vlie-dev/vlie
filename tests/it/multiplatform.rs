// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check` over synced Kotlin multiplatform models, where a common
//! source set's file is read in every compilation that refines it.

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};

/// A project holding `files` and the model `modules`, never synced again.
fn project(modules: &Value, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    for (path, text) in files {
        write(path, text);
    }
    let model = json!({ "version": 3, "module_edges_complete": true, "modules": modules });
    write(".vlie/project.json", &model.to_string());
    dir
}

/// A module `id` whose source sets are `sets`, each a name, its platform and
/// the sets it refines, with the sources of set `s` under `<id>/<s>`. Each
/// `(set, module, compilation)` of `edges` puts another module's compilation
/// on the class path of `set`.
fn module(id: &str, sets: &[(&str, &str, &[&str])], edges: &[(&str, &str, &str)]) -> Value {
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
/// line counted from 0, sorted.
fn check(root: &Path) -> Vec<String> {
    let output = Command::new(crate::vlie_bin())
        .args(["check", "--no-sync", "--quiet", "--format", "json"])
        .arg(root)
        .output()
        .unwrap();
    let mut found: Vec<String> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|d| {
            format!(
                "{}:{} {}",
                d["file"].as_str().unwrap(),
                d["range"]["start"]["line"],
                d["code"].as_str().unwrap()
            )
        })
        .collect();
    found.sort();
    found
}

const COMMON_AND_JVM: &[(&str, &str, &[&str])] = &[
    ("commonMain", "common", &[]),
    ("jvmMain", "jvm", &["commonMain"]),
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

/// A view's own private, generic and anonymous declarations stay its
/// own, though its file's declarations are named by the common source set.
#[test]
fn a_common_file_reaches_its_private_declarations_in_each_compilation() {
    let source = "package p\n\n\
        private class Hidden(val n: Int)\n\n\
        private fun secret(): Hidden = Hidden(1)\n\n\
        private val shared: Hidden = secret()\n\n\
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

/// Two classes of one name in the source sets a compilation reads are a real
/// ambiguity, which one identity per declaration must not hide.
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
    assert_eq!(check(dir.path()), ["app/jvmMain/J.kt:2 K03007"]);
}
