// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `symbols`, `outline`, `hover` and `type-at`.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn run(mut vlie: Command, root: &Path, args: &[&str]) -> Output {
    vlie.current_dir(root)
        .args(args)
        .arg("--no-sync")
        .output()
        .expect("query command")
}

fn query(root: &Path, args: &[&str]) -> Output {
    let mut vlie = crate::vlie_command();
    vlie.args(["--format", "json"]);
    run(vlie, root, args)
}

fn rows(output: &Output) -> Vec<Value> {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("JSON result"))
        .collect()
}

fn text(root: &Path, args: &[&str]) -> String {
    let output = run(crate::vlie_command(), root, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("workspace");
    let write = |path: &str, source: &str| {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("directory");
        std::fs::write(path, source).expect("source");
    };
    write(
        "j/Shape885.java",
        concat!(
            "package p;\n",
            "/** A <b>shape</b> with an {@code area}. */\n",
            "public class Shape885 {\n",
            "    int sides885;\n",
            "    public Shape885() {}\n",
            "    public double area885(int scale) { var half = scale / 2.0; return half; }\n",
            "    static class Inner885 {}\n",
            "    record Point885(int x) {}\n",
            "}\n",
        ),
    );
    write(
        "k/Use885.kt",
        concat!(
            "package p\n",
            "class Use885 {\n",
            "    val names885 = listOf(\"a\")\n",
            "    companion object\n",
            "    fun count885(): Int {\n",
            "        val total885 = names885.size + 1\n",
            "        val ints885 = intArrayOf(total885)\n",
            "        return total885\n",
            "    }\n",
            "}\n",
            "fun top885(shape: Shape885) = shape.area885(2)\n",
            "typealias Alias885 = Shape885\n",
        ),
    );
    dir
}

/// Every target printed selects the declaration on the line it was printed for.
fn round_trips(root: &Path, found: &[Value]) {
    for row in found {
        let Some(target) = row["target"].as_str() else {
            continue;
        };
        let definition = rows(&query(root, &["def", target]));
        assert_eq!(definition[0]["path"], row["path"], "{target}");
        assert_eq!(definition[0]["line"], row["line"], "{target}");
    }
}

#[test]
fn symbols_searches_java_and_kotlin() {
    let dir = workspace();
    let root = dir.path();
    let found = rows(&query(root, &["symbols", "885"]));
    for (name, kind) in [
        ("Shape885", "class"),
        ("area885", "method"),
        ("sides885", "field"),
        ("names885", "property"),
        ("top885", "function"),
        ("Alias885", "type-alias"),
        ("Point885", "record"),
    ] {
        assert!(
            found
                .iter()
                .any(|row| row["name"] == name && row["kind"] == kind && row["target"].is_string()),
            "{name} {kind}: {found:?}"
        );
    }
    round_trips(root, &found);
    assert_eq!(rows(&query(root, &["symbols", "885"])), found);

    let methods = rows(&query(root, &["symbols", "885", "--kind", "method"]));
    assert!(!methods.is_empty());
    assert!(
        methods.iter().all(|row| row["kind"] == "method"),
        "{methods:?}"
    );

    let java = rows(&query(
        root,
        &[
            "symbols",
            "885",
            "--scope",
            "source-root",
            "--source-root",
            "j",
        ],
    ));
    assert!(!java.is_empty());
    assert!(
        java.iter().all(|row| row["path"] == "j/Shape885.java"),
        "{java:?}"
    );

    let limited = query(root, &["symbols", "885", "--limit", "2"]);
    assert_eq!(rows(&limited), found[..2]);
    let left = format!("{} more results in 2 files not shown", found.len() - 2);
    assert!(
        String::from_utf8_lossy(&limited.stderr).contains(&left),
        "{left}: {limited:?}"
    );

    let line = text(root, &["symbols", "Shape885", "--kind", "class"]);
    assert_eq!(line, "j/Shape885.java:3:14 class p.Shape885\n");
    assert!(rows(&query(root, &["symbols", "zzzzzzzzzzzzzzzzzzzz"])).is_empty());
    for flags in [
        &["--scope", "source-root"][..],
        &["--source-root", "j"],
        &["--scope", "source-root", "--source-root", "missing"],
    ] {
        let args = [&["symbols", "885"][..], flags].concat();
        assert_eq!(query(root, &args).status.code(), Some(2), "{flags:?}");
    }
}

#[test]
fn symbols_lists_library_declarations_under_deps() {
    let dir = workspace();
    let root = dir.path();
    let platform = tempfile::tempdir().expect("platform");
    let jdk = platform.path().join("jdk");
    let stdlib = platform.path().join("kotlin-stdlib.jar");
    crate::script_cli::write_jar_with(
        &jdk.join("lib/rt.jar"),
        &[
            ("java/lang/Object", None),
            ("lib885/Gadget885", None),
            ("lib885/Widget885", None),
        ],
        &[("spin885", "(J)V"), ("spin885", "(I)V")],
    );
    crate::script_cli::write_jar(&stdlib, &[("kotlin/Unit", None)]);
    let search = |name: &str, scope: &str| {
        let mut vlie = crate::vlie_command();
        vlie.env("JAVA_HOME", &jdk)
            .env("KOTLIN_STDLIB", &stdlib)
            .args(["--format", "json"]);
        rows(&run(vlie, root, &["symbols", name, "--scope", scope]))
    };
    assert!(search("Widget885", "workspace").is_empty());
    // Each overload is listed with its own target, the members of one class
    // in declaration order.
    let methods = search("spin885", "deps");
    let targets: Vec<_> = methods
        .iter()
        .map(|row| row["target"].as_str().expect("target"))
        .collect();
    assert_eq!(
        targets,
        [
            "lib885.Gadget885#spin885(long)",
            "lib885.Gadget885#spin885(int)",
            "lib885.Widget885#spin885(long)",
            "lib885.Widget885#spin885(int)",
        ]
    );
    // A limit cuts that order, and counts every declaration it leaves out.
    for (limit, notice) in [
        (1, "3 more results in 2 files not shown"),
        (2, "2 more results in 1 file not shown"),
        (3, "1 more result in 1 file not shown"),
    ] {
        let mut vlie = crate::vlie_command();
        vlie.env("JAVA_HOME", &jdk)
            .env("KOTLIN_STDLIB", &stdlib)
            .args(["--format", "json"]);
        let limit_text = limit.to_string();
        let args = [
            "symbols",
            "spin885",
            "--scope",
            "deps",
            "--limit",
            &limit_text,
        ];
        let cut = run(vlie, root, &args);
        assert_eq!(rows(&cut), methods[..limit], "{limit}");
        assert!(stderr(&cut).contains(notice), "{limit}: {}", stderr(&cut));
    }
    let found = search("Widget885", "deps");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["target"], "lib885.Widget885");
    assert_eq!(found[0]["kind"], "class");
    assert!(
        found[0]["path"]
            .as_str()
            .is_some_and(|path| path.ends_with("/lib885/Widget885.java")),
        "{found:?}"
    );
}

#[test]
fn outline_prints_the_declaration_tree() {
    let dir = workspace();
    let root = dir.path();
    for path in ["j/Shape885.java", "k/Use885.kt"] {
        let found = rows(&query(root, &["outline", path]));
        assert!(found.iter().all(|row| row["path"] == path), "{found:?}");
        assert!(
            found.iter().all(|row| row["target"].is_string()),
            "{found:?}"
        );
        round_trips(root, &found);
    }
    let java = text(root, &["outline", "j/Shape885.java"]);
    assert!(
        java.starts_with("j/Shape885.java:3:14 class p.Shape885\n  j/Shape885.java:4:9 field "),
        "{java}"
    );
    let absolute = root.join("j/Shape885.java");
    assert_eq!(
        text(root, &["outline", absolute.to_str().expect("path")]),
        java
    );
    let limited = query(root, &["outline", "j/Shape885.java", "--limit", "1"]);
    assert_eq!(rows(&limited).len(), 1);
    assert!(
        String::from_utf8_lossy(&limited.stderr).contains("more results in 1 file not shown"),
        "{limited:?}"
    );
    assert_eq!(
        query(root, &["outline", "Missing.java"]).status.code(),
        Some(3)
    );
}

#[test]
fn hover_prints_plain_text_and_markdown() {
    let dir = workspace();
    let root = dir.path();
    assert_eq!(
        text(root, &["hover", "p.Shape885"]),
        "public class Shape885\n\np\n\nA shape with an area.\n"
    );
    let json = rows(&query(root, &["hover", "p.Shape885"]));
    let markdown = json[0]["markdown"].as_str().expect("markdown");
    assert!(
        markdown.starts_with("```java\npublic class Shape885\n```"),
        "{markdown}"
    );
    // A position answers for the name there, a local included.
    let local = text(root, &["hover", "k/Use885.kt:6:13"]);
    assert_eq!(local, "val total885: Int\n");
    let companion = text(root, &["hover", "p.Use885.Companion"]);
    assert!(companion.starts_with("companion object"), "{companion}");
    let function = text(root, &["hover", "p.top885"]);
    assert!(
        function.starts_with("fun top885(shape: Shape885)"),
        "{function}"
    );

    for (target, code) in [
        ("p.Missing885", 3),
        ("k/Use885.kt:1:40", 3),
        ("Missing.java:1:1", 3),
        ("k/Use885.kt:0:1", 2),
    ] {
        assert_eq!(
            query(root, &["hover", target]).status.code(),
            Some(code),
            "{target}"
        );
    }
}

#[test]
fn type_at_prints_inferred_and_declared_types() {
    let dir = workspace();
    let root = dir.path();
    for (target, expected) in [
        // An inferred Kotlin local, on its name and on a use of it.
        ("k/Use885.kt:6:13", "kotlin.Int"),
        ("k/Use885.kt:8:16", "kotlin.Int"),
        ("k/Use885.kt:7:13", "kotlin.IntArray"),
        (
            "p.Use885#names885",
            "kotlin.collections.List<kotlin.String>",
        ),
        ("p.top885", "kotlin.Double"),
        ("j/Shape885.java:6:44", "double"),
        ("j/Shape885.java:6:51", "int"),
        ("p.Shape885#area885", "double"),
        ("p.Shape885#sides885", "int"),
        ("p.Shape885", "p.Shape885"),
    ] {
        assert_eq!(
            text(root, &["type-at", target]),
            format!("{expected}\n"),
            "{target}"
        );
        assert_eq!(
            rows(&query(root, &["type-at", target]))[0]["type"],
            expected,
            "{target}"
        );
    }
    assert_eq!(
        query(root, &["type-at", "p.Missing885"]).status.code(),
        Some(3)
    );
}

#[test]
fn inspection_lists_ambiguous_candidates_and_matches_the_daemon() {
    let dir = workspace();
    let root = dir.path();
    std::fs::write(root.join("j/Other.java"), "package q; class Shape885 {}\n").expect("source");
    for verb in ["hover", "type-at"] {
        let output = query(root, &[verb, "Shape885"]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout).lines().count(), 2);
    }
    let home = crate::daemon::Home::new();
    let queries = [
        &["symbols", "885"][..],
        &["outline", "k/Use885.kt"],
        &["hover", "p.Shape885"],
        &["type-at", "k/Use885.kt:6:13"],
    ];
    for args in queries {
        let standalone = query(root, args);
        let mut vlie = home.vlie();
        vlie.args(["--format", "json"]);
        let daemon = run(vlie, root, args);
        assert_eq!(daemon.status, standalone.status, "{daemon:?}");
        assert_eq!(daemon.stdout, standalone.stdout, "{args:?}");
        assert_eq!(daemon.stderr, standalone.stderr, "{args:?}");
    }
    assert_eq!(home.answered(), queries.len());
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A class with 30 fields and 30 methods: 61 declarations.
#[test]
fn symbols_and_outline_stop_at_fifty_unless_told_otherwise() {
    use std::fmt::Write as _;
    let dir = tempfile::tempdir().expect("workspace");
    let root = dir.path();
    let mut source = String::from("class Bulk885 {\n");
    for i in 0..30 {
        writeln!(
            source,
            "    int bulk885f{i:02};\n    void bulk885m{i:02}() {{}}"
        )
        .expect("source");
    }
    source.push_str("}\n");
    std::fs::write(root.join("Bulk885.java"), source).expect("source");
    for args in [&["symbols", "bulk885"][..], &["outline", "Bulk885.java"]] {
        let all = rows(&query(root, &[args, &["--limit", "0"]].concat()));
        assert_eq!(all.len(), 61, "{args:?}");
        let cut = query(root, args);
        assert_eq!(rows(&cut), all[..50], "{args:?}");
        assert!(
            stderr(&cut).contains("11 more results in 1 file not shown"),
            "{}",
            stderr(&cut)
        );
        // A code-scanning format lifts the default, not a limit given.
        let mut vlie = crate::vlie_command();
        vlie.args(["--format", "sarif"]);
        let lifted = run(vlie, root, args);
        assert_eq!(String::from_utf8_lossy(&lifted.stdout).lines().count(), 61);
        let mut vlie = crate::vlie_command();
        vlie.args(["--format", "sarif"]);
        let given = run(vlie, root, &[args, &["--limit", "3"]].concat());
        assert_eq!(String::from_utf8_lossy(&given.stdout).lines().count(), 3);
    }
    // The kind filters before the limit, so the class that ranks first and
    // the fields take none of its places.
    let methods = query(
        root,
        &["symbols", "bulk885", "--kind", "method", "--limit", "3"],
    );
    let found = rows(&methods);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found.iter().all(|row| row["kind"] == "method"), "{found:?}");
    assert!(
        stderr(&methods).contains("27 more results in 1 file not shown"),
        "{}",
        stderr(&methods)
    );
}

/// A file two compilations read is listed, and counted, once.
#[test]
fn symbols_counts_a_shared_source_once() {
    let sets: &[(&str, &str, &[&str])] = &[
        ("sharedMain", "jvm", &[]),
        ("jvmMain", "jvm", &["sharedMain"]),
        ("androidMain", "android", &["sharedMain"]),
    ];
    let modules = serde_json::json!([crate::multiplatform::module("app", sets, &[])]);
    let dir = crate::multiplatform::project(
        &modules,
        &[(
            "app/sharedMain/S.kt",
            "package p\nclass Shared885A\nclass Shared885B\n",
        )],
    );
    let root = dir.path();
    let all = rows(&query(root, &["symbols", "Shared885", "--limit", "0"]));
    assert_eq!(all.len(), 2, "{all:?}");
    let cut = query(root, &["symbols", "Shared885", "--limit", "1"]);
    assert_eq!(rows(&cut), all[..1]);
    assert!(
        stderr(&cut).contains("1 more result in 1 file not shown"),
        "{}",
        stderr(&cut)
    );
}

#[test]
fn paths_through_a_parent_directory_name_the_same_files() {
    let dir = workspace();
    let root = dir.path();
    let absolute = root.join("k/../j");
    let absolute = absolute.to_str().expect("path");
    let scoped = |directory: &str| {
        rows(&query(
            root,
            &[
                "symbols",
                "885",
                "--scope",
                "source-root",
                "--source-root",
                directory,
            ],
        ))
    };
    let expected = scoped("j");
    assert!(!expected.is_empty());
    assert_eq!(scoped("k/../j"), expected);
    assert_eq!(scoped(absolute), expected);
    let outline = rows(&query(root, &["outline", "j/Shape885.java"]));
    for path in ["k/../j/Shape885.java", &format!("{absolute}/Shape885.java")] {
        assert_eq!(rows(&query(root, &["outline", path])), outline, "{path}");
        let target = format!("{path}:6:44");
        assert_eq!(text(root, &["type-at", &target]), "double\n", "{path}");
    }
}

#[test]
fn an_unnamed_companion_answers_at_its_keywords() {
    let dir = workspace();
    let root = dir.path();
    for verb in ["hover", "type-at"] {
        let named = text(root, &[verb, "p.Use885.Companion"]);
        assert!(!named.is_empty(), "{verb}");
        for position in ["k/Use885.kt:4:5", "k/Use885.kt:4:15"] {
            assert_eq!(text(root, &[verb, position]), named, "{verb} {position}");
        }
    }
    assert_eq!(
        text(root, &["type-at", "p.Use885.Companion"]),
        "p.Use885.Companion\n"
    );
}
