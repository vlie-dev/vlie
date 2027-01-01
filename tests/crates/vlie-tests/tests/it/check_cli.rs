// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write as _;
use std::path::Path;
use std::process::{Output, Stdio};

use serde_json::Value;

fn dump_cst(dir: &Path, name: &str, text: &str) -> (Output, Option<Value>) {
    let file = dir.join(name);
    std::fs::write(&file, text).expect("write source");
    let output = crate::vlie_command()
        .current_dir(dir)
        .args(["check", "--dump-cst", "--file"])
        .arg(&file)
        .output()
        .expect("failed to run vlie binary");
    let tree = serde_json::from_slice(&output.stdout).ok();
    (output, tree)
}

fn contains_kind(node: &Value, needle: &str) -> bool {
    node["kind"] == needle
        || node["children"]
            .as_array()
            .is_some_and(|c| c.iter().any(|child| contains_kind(child, needle)))
}

/// REQ-3220: the dump is a JSON tree whose root range covers the file.
#[test]
fn dump_cst_prints_a_java_tree_covering_the_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let text = "class A { String s = \"é\"; }\n";
    let (output, tree) = dump_cst(dir.path(), "A.java", text);
    assert!(output.status.success(), "{output:?}");
    let tree = tree.expect("stdout is JSON");
    assert_eq!(tree["start"], 0);
    assert_eq!(tree["end"], text.len());
    assert!(
        tree["kind"].as_str().is_some_and(|k| k == "SOURCE_FILE"),
        "{}",
        tree["kind"]
    );
    assert!(output.stderr.is_empty(), "no analysis output");
}

/// REQ-3220: syntax errors do not change the exit code and show error nodes.
#[test]
fn dump_cst_exits_zero_and_shows_error_nodes_for_broken_sources() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, text) in [
        ("A.java", "class A { int x = ; ) }\n"),
        ("A.kt", "class ) { ] }\n"),
    ] {
        let (output, tree) = dump_cst(dir.path(), name, text);
        assert!(output.status.success(), "{name}: {output:?}");
        let tree = tree.expect("stdout is JSON");
        assert!(contains_kind(&tree, "ERROR"), "{name}: {tree}");
    }
}

/// REQ-3220: `--dump-cst` needs `--file` and rejects the analysis flags.
#[test]
fn dump_cst_rejects_missing_file_and_conflicting_flags() {
    for args in [
        &["check", "--dump-cst"][..],
        &["check", "--dump-cst", "--file", "A.java", "--watch"],
        &[
            "check",
            "--dump-cst",
            "--file",
            "A.java",
            "--output",
            "out.json",
        ],
        &[
            "check",
            "--dump-cst",
            "--file",
            "A.java",
            "--fail-on",
            "error",
        ],
        &[
            "check",
            "--dump-cst",
            "--file",
            "A.java",
            "--min-severity",
            "error",
        ],
        &["check", "--dump-cst", "--file", "A.java", "--limit", "1"],
    ] {
        let output = crate::vlie_command()
            .args(args)
            .output()
            .expect("failed to run vlie binary");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}

/// REQ-3220: a file that cannot be dumped exits 2 with `Error:` and no stdout.
#[test]
fn dump_cst_failures_exit_two_with_an_error_and_no_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("Binary.java"), b"class A { }\0").expect("write");
    std::fs::write(dir.path().join("notes.txt"), "text").expect("write");
    for name in ["Missing.java", "Binary.java", "notes.txt"] {
        let output = crate::vlie_command()
            .current_dir(dir.path())
            .args(["check", "--dump-cst", "--file", name])
            .output()
            .expect("failed to run vlie binary");
        assert_eq!(output.status.code(), Some(2), "{name}");
        assert!(output.stdout.is_empty(), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with("Error: "),
            "{name}: {output:?}"
        );
    }
}

/// REQ-3220: a very deep tree streams out and tears down without overflowing
/// the stack, and the run still exits 0.
#[test]
fn dump_cst_handles_a_very_long_operator_chain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("A.java");
    let chain = vec!["1"; 125_000].join(" + ");
    std::fs::write(&file, format!("class A {{ int x = {chain}; }}\n")).expect("write");
    let output = crate::vlie_command()
        .env("VLIE_STACK_SIZE", "64")
        .args(["check", "--dump-cst", "--file"])
        .arg(&file)
        .output()
        .expect("failed to run vlie binary");
    assert_eq!(output.status.code(), Some(0), "{}", output.status);
    assert!(output.stdout.ends_with(b"]}\n"));
}

fn check_stdin(dir: &Path, args: &[&str], text: &str) -> Output {
    let mut child = crate::vlie_command()
        .current_dir(dir)
        .args(["check", "--stdin"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to run vlie binary");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(text.as_bytes())
        .expect("write the source");
    child.wait_with_output().expect("vlie exits")
}

fn json_lines(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("a JSON line"))
        .collect()
}

/// The one diagnostic of a failed `--format json` run, which names `<stdin>`.
fn only_stdin_diagnostic(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let mut objects = json_lines(output);
    assert_eq!(objects.len(), 1, "{objects:?}");
    assert_eq!(objects[0]["file"], "<stdin>");
    objects.remove(0)
}

/// REQ-3225, REQ-8851: a faulty snippet of each language is reported as
/// `<stdin>`, without a file being written.
#[test]
fn stdin_check_reports_a_java_and_a_kotlin_error_as_stdin() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (language, text) in [
        ("java", "class A { int x = \"s\"; }\n"),
        ("kotlin", "val x: Int = \"s\"\n"),
    ] {
        let output = check_stdin(
            dir.path(),
            &["--language", language, "--format", "json"],
            text,
        );
        let diagnostic = only_stdin_diagnostic(&output);
        assert_eq!(diagnostic["severity"], "error", "{language}: {diagnostic}");
    }
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .expect("read the directory")
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// REQ-3225: every output format names `<stdin>`.
#[test]
fn stdin_check_names_stdin_in_every_format() {
    let dir = tempfile::tempdir().expect("tempdir");
    for format in ["text", "compact", "json", "sarif", "agent"] {
        let output = check_stdin(
            dir.path(),
            &["--language", "java", "--format", format],
            "class A { int x = \"s\"; }\n",
        );
        assert_eq!(output.status.code(), Some(1), "{format}: {output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("<stdin>"), "{format}: {stdout}");
        assert!(
            !stdout.contains("/<stdin>") && !stdout.contains("%3Cstdin"),
            "{format}: {stdout}"
        );
    }
}

/// REQ-3226: clean text exits `0`, whatever file name a public class would
/// need, and `--fail-on` and `--min-severity` apply as to a file.
#[test]
fn stdin_check_exits_as_a_file_check_does() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (language, text) in [
        ("java", "public class Anything {}\n"),
        ("kotlin", "class Anything\n"),
    ] {
        let output = check_stdin(dir.path(), &["--language", language], text);
        assert_eq!(output.status.code(), Some(0), "{language}: {output:?}");
        assert!(output.stdout.is_empty(), "{language}: {output:?}");
    }
    let unused = "import java.util.List;\nclass A {}\n";
    let args = ["--language", "java", "--format", "json"];
    let reported = check_stdin(dir.path(), &args, unused);
    assert_eq!(reported.status.code(), Some(0), "{reported:?}");
    assert_eq!(json_lines(&reported)[0]["severity"], "information");
    let failed = check_stdin(
        dir.path(),
        &["--language", "java", "--fail-on", "information"],
        unused,
    );
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let filtered = check_stdin(
        dir.path(),
        &["--language", "java", "--min-severity", "error"],
        unused,
    );
    assert!(filtered.stdout.is_empty(), "{filtered:?}");
}

/// Outside a workspace the text is checked alone: a neighboring source file
/// is neither read nor reported.
#[test]
fn stdin_check_outside_a_workspace_ignores_neighboring_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("B.java"), "class B { int x = \"s\"; }\n").expect("write");
    let output = check_stdin(
        dir.path(),
        &["--language", "java", "--format", "json"],
        "class A { B b; }\n",
    );
    let diagnostic = only_stdin_diagnostic(&output);
    assert!(
        diagnostic["message"]
            .as_str()
            .is_some_and(|m| m.contains('B')),
        "{diagnostic}"
    );
}

/// From a directory below a workspace root, the text resolves against the
/// workspace's sources, and only the text is reported.
#[test]
fn stdin_check_inside_a_workspace_resolves_its_sources() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sources = dir.path().join("src/main/java/p");
    std::fs::create_dir_all(&sources).expect("source directories");
    std::fs::write(dir.path().join(".vlie.toml"), "").expect("write");
    std::fs::write(
        sources.join("B.java"),
        "package p;\npublic class B { public static int ONE = \"s\"; }\n",
    )
    .expect("write");
    for directory in [dir.path(), sources.as_path()] {
        let output = check_stdin(
            directory,
            &["--language", "java", "--format", "json"],
            "package p;\nclass A { int x = B.ONE; }\n",
        );
        // `B.ONE` resolves, and the error in B.java isn't the text's. The
        // unsynced workspace itself draws a warning.
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        for object in json_lines(&output) {
            assert_eq!(object["file"], "<stdin>", "{object}");
            assert_eq!(object["severity"], "warning", "{object}");
        }
    }
}

/// A missing or misplaced `--language`, a conflicting option and text that
/// isn't UTF-8 exit `2`.
#[test]
fn stdin_check_refuses_bad_usage() {
    let dir = tempfile::tempdir().expect("tempdir");
    for args in [
        &["check", "--stdin"][..],
        &["check", "--language", "java"],
        &["check", "--stdin", "--language", "scala"],
        &["check", "--stdin", "--language", "java", "--watch"],
        &["check", "--stdin", "--language", "java", "--file", "A.java"],
        &["check", "--stdin", "--language", "java", "--output", "o"],
    ] {
        let output = crate::vlie_command()
            .current_dir(dir.path())
            .args(args)
            .stdin(Stdio::null())
            .output()
            .expect("failed to run vlie binary");
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    }
    let mut child = crate::vlie_command()
        .current_dir(dir.path())
        .args(["check", "--stdin", "--language", "java"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to run vlie binary");
    child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(b"class \xFF")
        .expect("write the source");
    let output = child.wait_with_output().expect("vlie exits");
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}

/// From the root of a project, where no source file lies above the text, it
/// compiles at the language level of the project's sources.
#[test]
fn stdin_check_takes_the_language_level_of_the_workspace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sources = dir.path().join("src/main/java");
    std::fs::create_dir_all(&sources).expect("source directories");
    std::fs::write(
        dir.path().join("pom.xml"),
        "<project><modelVersion>4.0.0</modelVersion><groupId>g</groupId>\
         <artifactId>a</artifactId><version>1</version><properties>\
         <maven.compiler.release>8</maven.compiler.release></properties></project>",
    )
    .expect("write");
    std::fs::write(sources.join("B.java"), "class B {}\n").expect("write");
    let output = check_stdin(
        dir.path(),
        &["--language", "java", "--no-sync", "--format", "json"],
        "class A { int f = switch (1) { default -> 2; }; }\n",
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

/// REQ-3225: a quickfix code action edits `<stdin>`, not the path the text is checked at.
#[test]
fn stdin_check_diagnostic_code_actions_edit_stdin() {
    let dir = tempfile::tempdir().expect("tempdir");
    let output = check_stdin(
        dir.path(),
        &["--language", "java", "--format", "json"],
        "import java.util.List;\nclass A {}\n",
    );
    let objects = json_lines(&output);
    let changes = &objects[0]["codeActions"][0]["edit"]["changes"];
    assert!(changes["<stdin>"].is_array(), "{objects:?}");
}

/// A compilation error of a sibling module is not the text's: only the text's
/// own module reports it.
#[test]
fn stdin_check_reports_the_compilation_errors_of_its_own_module_only() {
    let dir = tempfile::tempdir().expect("tempdir");
    let module = |id: &str, args: &[&str]| {
        serde_json::json!({
            "id": id, "path": id, "dependencies": [],
            "source_roots": [{"path": format!("{id}/src"), "kind": "source", "language": "java"}],
            "compiler": {"java_compiler_args": args}
        })
    };
    let model = serde_json::json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [
        module("good", &[]),
        module("bad", &["-encoding", "nosuch"]),
    ]});
    std::fs::create_dir_all(dir.path().join(".vlie")).expect("directory");
    std::fs::write(dir.path().join(".vlie/project.json"), model.to_string()).expect("model");
    for (id, class) in [("good", "Good"), ("bad", "Bad")] {
        let sources = dir.path().join(id).join("src");
        std::fs::create_dir_all(&sources).expect("source directory");
        std::fs::write(
            sources.join(format!("{class}.java")),
            format!("class {class} {{}}\n"),
        )
        .expect("source");
    }
    let args = ["--language", "java", "--no-sync", "--format", "json"];
    let healthy = check_stdin(&dir.path().join("good/src"), &args, "class A {}\n");
    assert_eq!(healthy.status.code(), Some(0), "{healthy:?}");
    let faulty = check_stdin(&dir.path().join("bad/src"), &args, "class A {}\n");
    assert_eq!(faulty.status.code(), Some(1), "{faulty:?}");
}

#[test]
fn overlay_checks_changed_file_and_dependents_without_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let original = "class A { static int value = 1; }";
    std::fs::write(root.join("A.java"), original).unwrap();
    std::fs::write(root.join("B.java"), "class B { int x = A.value; }").unwrap();
    std::fs::write(root.join("Unrelated.java"), "class Unrelated {").unwrap();
    std::fs::write(root.join("new.txt"), "class A { static String value = 1; }").unwrap();
    let result = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--format",
            "json",
            "--overlay",
            "A.java=new.txt",
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let stdout = String::from_utf8_lossy(&result.stdout);
    let items = overlay_items(&result);
    assert!(
        items
            .iter()
            .any(|item| item["file"] == "A.java" && item["code"] == "J08001")
    );
    assert!(
        items
            .iter()
            .any(|item| item["file"] == "B.java" && item["code"] == "J08001")
    );
    assert!(!stdout.contains("Unrelated.java"), "{stdout}");
    let dependent = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--format",
            "json",
            "--overlay",
            "A.java=new.txt",
            "--file",
            "B.java",
        ])
        .output()
        .unwrap();
    assert_eq!(dependent.status.code(), Some(1), "{dependent:?}");
    let items = overlay_items(&dependent);
    assert!(
        items
            .iter()
            .any(|item| item["file"] == "B.java" && item["code"] == "J08001")
    );
    assert!(
        !items
            .iter()
            .any(|item| item["file"] == "A.java" && item.get("code").is_some())
    );
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        original
    );
    let result = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--overlay",
            "Added.java=new.txt",
            "--file",
            "Added.java",
        ])
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(!root.join("Added.java").exists());
    assert!(!String::from_utf8_lossy(&result.stdout).contains("B.java"));
}

#[test]
fn overlay_rejects_invalid_inputs() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("new.txt"), "class A {}").unwrap();
    std::fs::write(
        dir.path().join("large.txt"),
        vec![b' '; 8 * 1024 * 1024 + 1],
    )
    .unwrap();
    for value in [
        "../A.java=new.txt",
        "A.txt=new.txt",
        "A.java=large.txt",
        "A.java=missing.txt",
    ] {
        let output = crate::vlie_command()
            .current_dir(dir.path())
            .args(["check", "--no-sync", "--overlay", value])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{value}: {output:?}");
    }
}

#[test]
fn overlay_accepts_repeated_proposals_including_kotlin_stdin() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("java.txt"), "class A { int n = 1; }").unwrap();
    let mut child = crate::vlie_command()
        .current_dir(root.path())
        .args([
            "check",
            "--no-sync",
            "--overlay",
            "A.java=java.txt",
            "--format",
            "json",
            "--overlay",
            "B.kt=-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"class B { val x: Int = \"s\" }")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        overlay_items(&output)
            .iter()
            .any(|item| item["file"] == "B.kt" && item["code"] == "K08001"),
        "{output:?}"
    );
    assert!(!root.path().join("A.java").exists());
    assert!(!root.path().join("B.kt").exists());
}

fn overlay_items(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid JSON diagnostics"))
        .collect()
}

#[test]
fn overlay_default_scope_respects_working_set_even_when_search_widens() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for module in ["core", "web"] {
        std::fs::create_dir_all(root.join(module)).unwrap();
    }
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let module = |name: &str| {
        serde_json::json!({"id": format!(":{name}"), "path": name,
        "source_roots": [{"path": root.join(name), "kind": "source", "language": "java"}]})
    };
    std::fs::write(
        root.join(".vlie/project.json"),
        serde_json::json!({"version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
        "modules": [module("core"), module("web")], "working_set": [":core"]})
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        root.join("core/A.java"),
        "class A { static int value = 1; public void close() {} }",
    )
    .unwrap();
    std::fs::write(root.join("core/B.java"), "class B { int x = A.value; }").unwrap();
    std::fs::write(root.join("core/U.java"), "class U { int n = \"s\"; }").unwrap();
    std::fs::write(
        root.join("web/W.java"),
        "class W { int x = A.value; int n = \"s\"; }",
    )
    .unwrap();
    std::fs::write(root.join("web/WebU.java"), "class WebU { int n = \"s\"; }").unwrap();
    let run = |target: &str, proposal: &str| {
        std::fs::write(root.join("new.txt"), proposal).unwrap();
        let output = crate::vlie_command()
            .current_dir(root)
            .args([
                "check",
                "--no-sync",
                "--format",
                "json",
                "--overlay",
                target,
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        overlay_items(&output)
    };
    let named = run(
        "core/A.java=new.txt",
        "class A { static long value = 1; public void close() {} }",
    );
    assert!(
        named
            .iter()
            .any(|item| item["file"] == "core/B.java" && item["code"] == "J08002"),
        "{named:?}"
    );
    assert!(
        !named.iter().any(|item| item["file"]
            .as_str()
            .is_some_and(|path| path.starts_with("web/") || path == "core/U.java")),
        "{named:?}"
    );
    let widened = run(
        "core/A.java=new.txt",
        "class A { static int value = 1; public int close() { return 1; } }",
    );
    assert!(
        widened
            .iter()
            .any(|item| item["file"] == "core/U.java" && item["code"] == "J08001"),
        "{widened:?}"
    );
    assert!(
        !widened.iter().any(|item| item["file"]
            .as_str()
            .is_some_and(|path| path.starts_with("web/"))),
        "{widened:?}"
    );
    let explicit = run("web/WebU.java=new.txt", "class WebU { int n = \"s\"; }");
    assert!(
        explicit
            .iter()
            .any(|item| item["file"] == "web/WebU.java" && item["code"] == "J08001"),
        "{explicit:?}"
    );
}

#[test]
fn overlay_checks_source_excluded_from_discovery() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join(".hidden")).unwrap();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    std::fs::write(root.join("new.txt"), "class T { int n = \"s\"; }").unwrap();
    let output = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "--no-sync",
            "--format",
            "json",
            "--overlay",
            ".hidden/T.java=new.txt",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        overlay_items(&output)
            .iter()
            .any(|item| item["file"] == ".hidden/T.java" && item["code"] == "J08001"),
        "{output:?}"
    );
    assert!(!root.join(".hidden/T.java").exists());
}

#[test]
fn strict_check_clean_project_and_stdin() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("A.java"),
        "class A { int f() { return 1; } }",
    )
    .unwrap();
    std::fs::write(dir.path().join("B.kt"), "fun f(): Int = 1").unwrap();
    for strict in [false, true] {
        let mut command = crate::vlie_command();
        command
            .current_dir(dir.path())
            .args(["check", "--all", "--no-sync"]);
        if strict {
            command.arg("--strict");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
    }
    for strict in [false, true] {
        let mut args = vec!["--language", "java", "--no-sync"];
        if strict {
            args.push("--strict");
        }
        let output = check_stdin(dir.path(), &args, "class C { int f() { return \"bad\"; } }");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
    }
    let output = check_stdin(
        dir.path(),
        &["--strict", "--language", "java", "--no-sync"],
        "class C { int f() { return 1; } }",
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}
