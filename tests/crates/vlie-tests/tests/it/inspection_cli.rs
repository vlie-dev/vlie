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
    // Follow every emitted target dynamically. The stable listing and filters
    // are recorded in the command golds.
    round_trips(root, &found);
    let limited = query(root, &["symbols", "885", "--limit", "2"]);
    assert_eq!(rows(&limited), found[..2]);
    let left = format!("{} more results in 2 files not shown", found.len() - 2);
    assert!(stderr(&limited).contains(&left), "{left}: {limited:?}");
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
}

#[test]
fn inspection_matches_the_daemon() {
    let dir = workspace();
    let root = dir.path();
    std::fs::write(root.join("j/Other.java"), "package q; class Shape885 {}\n").expect("source");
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
