use std::path::{Path, PathBuf};

/// A synced Java project whose source layout has a complete classpath.
pub(crate) fn configured_java_project() -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let model = serde_json::json!({
        "version": 2, "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {}, "modules": [{
        "id": ":app", "path": ".", "source_roots": [{"path": ".", "kind": "source", "language": "java"}], "dependencies": []
    }]});
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    tmp
}

/// `VLIE_PHASES=1` reports the forcing pass's estimate and force records on
/// stderr beside the phase totals, and leaves stdout to the diagnostics.
#[test]
fn check_reports_the_forcing_pass_under_vlie_phases() {
    let tmp = configured_java_project();
    std::fs::write(
        tmp.path().join("A.java"),
        "class A { int a() { return 1; } int b() { return a(); } }\n",
    )
    .unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--jobs",
            "1",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .env("VLIE_PHASES", "1")
        .env("VLIE_LOG", "off")
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    let record = |prefix: &str| {
        stderr
            .lines()
            .find(|line| line.starts_with(prefix))
            .unwrap_or_else(|| panic!("no `{prefix}` record in: {stderr}"))
            .to_owned()
    };
    // The estimate counts every body it lowered: the two methods, and
    // whatever bodies the class holds besides them.
    let estimate = record("  forcing estimate ");
    let bodies: u64 = estimate
        .rsplit_once("s bodies=")
        .and_then(|(_, count)| count.parse().ok())
        .unwrap_or_else(|| panic!("no body count in: {estimate}"));
    assert!(bodies >= 2, "{estimate}");
    let force = record("  forcing force ");
    assert!(force.contains("s passes=1 cycle_initials="), "{force}");
    assert!(stderr.contains("  phase inference "), "{stderr}");
}

/// Write a JAR of one stored entry of `size` bytes, so its size on disk is
/// `size` plus the zip headers.
fn write_jar(path: &std::path::Path, size: usize) {
    use std::io::Write as _;

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut jar = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    jar.start_file("padding.bin", stored).unwrap();
    jar.write_all(&vec![0; size]).unwrap();
    jar.finish().unwrap();
}

/// REQ-8884, REQ-8885: the check waits for the classpath prefetch only when
/// the analyzed source, weighted 8 to 1, reaches the classpath bytes, never
/// for `--file`, and says which on the `Cold run` line and in the
/// `VLIE_PHASES=1` record. The classpath is a fixture JDK `rt.jar` of 1 MiB
/// and a near-empty Kotlin stdlib, so a 256 KiB source (2 MiB weighted) covers
/// it and a few bytes don't.
#[test]
fn check_reports_whether_it_joined_the_classpath_prefetch() {
    let tmp = tempfile::TempDir::new().unwrap();
    let jdk = tmp.path().join("jdk");
    write_jar(&jdk.join("lib/rt.jar"), 1024 * 1024);
    let stdlib = tmp.path().join("kotlin-stdlib.jar");
    write_jar(&stdlib, 1);
    let small = tmp.path().join("small");
    let large = tmp.path().join("large");
    for root in [&small, &large] {
        std::fs::create_dir_all(root).unwrap();
        std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    }
    let big = large.join("B.java");
    let comment = "x".repeat(256 * 1024);
    std::fs::write(&big, format!("/* {comment} */\nclass B {{}}\n")).unwrap();

    for (case, root, file, joined) in [
        ("source under the classpath", &small, None, false),
        ("source over the classpath", &large, None, true),
        ("--file of that source", &large, Some(&big), false),
    ] {
        let mut command = crate::vlie_command();
        command
            .args(["check", "--jobs", "1", "--project"])
            .arg(root);
        if let Some(file) = file {
            command.arg("--file").arg(file);
        } else {
            command.arg("--all");
        }
        let output = command
            .env("JAVA_HOME", &jdk)
            .env("KOTLIN_STDLIB", &stdlib)
            .env("XDG_CACHE_HOME", tmp.path().join("cache"))
            .env("VLIE_PHASES", "1")
            .env("VLIE_STORE", "0")
            .output()
            .expect("failed to run vlie binary");

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{case}: {stderr}");
        assert!(
            stderr.contains("2 classpath jar(s), 1.0 MiB."),
            "{case}: the fixtures are the whole classpath: {stderr}"
        );
        let cold = stderr
            .lines()
            .find(|line| line.starts_with("Cold run "))
            .unwrap_or_else(|| panic!("{case}: no `Cold run` line: {stderr}"));
        let said = if joined {
            ", prefetch joined before analysis."
        } else {
            ", prefetch left in the background."
        };
        assert!(cold.contains(said), "{case}: {cold}");
        let record = format!("  prefetch joined={joined}");
        assert!(
            stderr.lines().any(|line| line == record),
            "{case}: no `{record}` record: {stderr}"
        );
    }
}

/// A project with the `Single` type in `p` and `A.java`, whose unresolved
/// `Single` offers an import fix, with `vlie_toml` as the `.vlie.toml`.
pub(crate) fn import_fix_project(vlie_toml: &str) -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Single.java"),
        "package p;\npublic class Single {}\n",
    )
    .unwrap();
    std::fs::write(root.join("A.java"), "class A { Single s; }\n").unwrap();
    std::fs::write(root.join(".vlie.toml"), vlie_toml).unwrap();
    let model = serde_json::json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    tmp
}

/// REQ-9801: repeated imports share an edit, with separate edits per type and candidate.
#[test]
fn check_json_reuses_identical_import_fixes() {
    check_json_import_work(false);
}

/// REQ-9801: alternative qualifications share validation across independent sites.
#[test]
fn check_json_batches_qualification_fixes() {
    check_json_import_work(true);
}

fn check_json_import_work(qualify: bool) {
    use std::fmt::Write as _;

    const OCCURRENCES: usize = 24;
    let candidates: &[_] = if qualify {
        &["p", "r", "s"]
    } else {
        &["p", "r"]
    };
    for (extension, language, terminator) in [("java", "java", ";"), ("kt", "kotlin", "")] {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let mut source = format!("package q{terminator}\n");
        for &package in candidates {
            std::fs::create_dir(root.join(package)).unwrap();
            for name in ["Single", "Other"] {
                let visibility = if language == "java" { "public " } else { "" };
                std::fs::write(
                    root.join(format!("{package}/{name}.{extension}")),
                    format!("package {package}{terminator}\n{visibility}class {name} {{}}\n"),
                )
                .unwrap();
            }
        }
        if qualify {
            source.push_str(&format!(
                "import missing.Single{terminator}\nimport missing.Other{terminator}\n"
            ));
        }
        source.push_str("class A {\n");
        let first_use = source.lines().count();
        for index in 0..OCCURRENCES {
            for name in ["Single", "Other"] {
                if language == "java" {
                    writeln!(source, "  void use{name}{index}() {{ new {name}(); }}").unwrap();
                } else {
                    writeln!(source, "  fun use{name}{index}(value: {name}) {{}}").unwrap();
                }
            }
        }
        source.push_str("}\n");
        std::fs::write(root.join(format!("A.{extension}")), &source).unwrap();
        let model = serde_json::json!({"version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [{"path": ".", "kind": "source", "language": language}],
            "dependencies": []
        }]});
        std::fs::create_dir(root.join(".vlie")).unwrap();
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

        let (_, diagnostics_lexed) = check_fix_work(root, "compact");
        let (json, with_fixes_lexed) = check_fix_work(root, "json");
        let mut uses = 0;
        for diagnostic in json
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        {
            let range = &diagnostic["range"];
            let line = range["start"]["line"].as_u64().unwrap() as usize;
            if line < first_use {
                continue;
            }
            uses += 1;
            let start = range["start"]["character"].as_u64().unwrap() as usize;
            let end = range["end"]["character"].as_u64().unwrap() as usize;
            let name = &source.lines().nth(line).unwrap()[start..end];
            assert!(
                ["Single", "Other"].contains(&name),
                "{language}: {diagnostic}"
            );
            let fixes = diagnostic["codeActions"].as_array().unwrap();
            assert_eq!(fixes.len(), candidates.len(), "{language}: {diagnostic}");
            for (fix, package) in fixes.iter().zip(candidates) {
                let fqn = format!("{package}.{name}");
                let changes = fix["edit"]["changes"].as_object().unwrap();
                assert_eq!(changes.len(), 1);
                let edits = changes.values().next().unwrap().as_array().unwrap();
                assert_eq!(edits.len(), 1);
                if qualify {
                    assert_eq!(fix["title"], format!("Qualify as '{fqn}'"));
                    assert_eq!(edits[0]["range"], *range);
                    assert_eq!(edits[0]["newText"], fqn);
                } else {
                    assert_eq!(fix["title"], format!("Import '{fqn}'"));
                    assert_eq!(
                        edits[0]["newText"].as_str().unwrap().trim(),
                        format!("import {fqn}{terminator}")
                    );
                }
            }
        }
        assert_eq!(uses, 2 * OCCURRENCES, "{language}");
        // Four distinct imports each need formatting and validation. The
        // three qualification candidates per site share three validation passes.
        let expected = if qualify { 3 } else { 8 };
        let extra = with_fixes_lexed.saturating_sub(diagnostics_lexed);
        assert!(
            extra <= expected,
            "{language} fixes lexed the file {extra} extra times"
        );
    }
}

fn check_fix_work(root: &Path, format: &str) -> (String, usize) {
    // The fixtures supply all named types. Pin class-free platform archives
    // so the host JDK and Kotlin stdlib cannot add candidates or packages.
    let platform = tempfile::tempdir().unwrap();
    let jdk = platform.path().join("jdk");
    let stdlib = platform.path().join("kotlin-stdlib.jar");
    write_jar(&jdk.join("lib/rt.jar"), 1);
    write_jar(&stdlib, 1);
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--jobs",
            "1",
            "--min-severity",
            "error",
            "--format",
            format,
            "--project",
        ])
        .arg(root)
        .env("JAVA_HOME", &jdk)
        .env("KOTLIN_STDLIB", &stdlib)
        .env("XDG_CACHE_HOME", platform.path().join("cache"))
        .env("VLIE_PHASES", "1")
        .env("VLIE_STORE", "0")
        .output()
        .expect("run vlie check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    let lexed = stderr
        .split_whitespace()
        .find_map(|field| field.strip_prefix("files_lexed="))
        .expect("lexing work count")
        .parse::<usize>()
        .unwrap();
    (String::from_utf8(output.stdout).unwrap(), lexed)
}

/// REQ-9801: imports can be removed and library calls rewritten at many
/// independent sites without lexing the whole file per diagnostic.
#[test]
fn check_json_batches_removals_and_replacements() {
    use std::fmt::Write as _;

    const OCCURRENCES: usize = 24;
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    write_source(
        root,
        ".vlie.toml",
        "[lint.rules]\nJ50001 = \"error\"\nJ54001 = \"error\"\n",
    );
    write_source(
        root,
        "java/lang/Object.java",
        "package java.lang; public class Object {}",
    );
    write_source(
        root,
        "java/lang/String.java",
        "package java.lang; public class String {}",
    );
    write_source(
        root,
        "java/lang/Integer.java",
        "package java.lang; public class Integer {
            public static Integer valueOf(String value) { return null; }
            public static int parseInt(String value) { return 0; }
            public int intValue() { return 0; }
        }",
    );
    let mut source = String::new();
    for index in 0..OCCURRENCES {
        write_source(
            root,
            &format!("p/Unused{index}.java"),
            &format!("package p; public class Unused{index} {{}}\n"),
        );
        writeln!(source, "import p.Unused{index};").unwrap();
    }
    source.push_str("class A {\n");
    for index in 0..OCCURRENCES {
        writeln!(
            source,
            "  int f{index}(String value) {{ return Integer.valueOf(value).intValue(); }}"
        )
        .unwrap();
    }
    source.push_str("}\n");
    write_source(root, "A.java", &source);

    let (_, compact_lexed) = check_fix_work(root, "compact");
    let (json, json_lexed) = check_fix_work(root, "json");
    let mut removals = 0;
    let mut replacements = 0;
    for line in json.lines() {
        let diagnostic: serde_json::Value = serde_json::from_str(line).unwrap();
        let fixes = diagnostic["codeActions"].as_array().unwrap();
        assert_eq!(fixes.len(), 1, "{diagnostic}");
        let files = fixes[0]["edit"]["changes"].as_object().unwrap();
        assert_eq!(files.len(), 1);
        let edits = files.values().next().unwrap().as_array().unwrap();
        assert_eq!(edits.len(), 1);
        let edit = &edits[0];
        match diagnostic["code"].as_str().unwrap() {
            "J50001" => {
                removals += 1;
                let start = diagnostic["range"]["start"]["line"].as_u64().unwrap();
                assert_eq!(
                    edit["range"]["start"],
                    serde_json::json!({"line": start, "character": 0})
                );
                assert_eq!(
                    edit["range"]["end"],
                    serde_json::json!({"line": start + 1, "character": 0})
                );
                assert_eq!(edit["newText"], "");
            }
            "J54001" => {
                replacements += 1;
                assert_eq!(edit["range"], diagnostic["range"]);
                assert_eq!(edit["newText"], "Integer.parseInt(value)");
            }
            _ => panic!("unexpected diagnostic: {diagnostic}"),
        }
    }
    assert_eq!(removals, OCCURRENCES);
    assert_eq!(replacements, OCCURRENCES);
    let extra = json_lexed.saturating_sub(compact_lexed);
    // Consecutive import lines touch, so they use two disjoint groups.
    assert!(
        extra <= 2,
        "removals and replacements lexed the file {extra} extra times"
    );
}

/// Writes `text` to `root/name`, creating its directories.
fn write_source(root: &std::path::Path, name: &str, text: &str) -> std::path::PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// A running `vlie check --watch`, killed on drop, with its stdout
/// delivered as one parsed JSON value per line.
pub(crate) struct Watch {
    child: std::process::Child,
    diagnostics: std::sync::mpsc::Receiver<serde_json::Result<serde_json::Value>>,
    /// Every line of stderr after the ones `start_format` consumed.
    stderr: std::sync::mpsc::Receiver<String>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Watch {
    /// Starts the watch over `root` and returns once it announces readiness,
    /// which follows the initial report; fails if that takes over 60 seconds.
    pub(crate) fn start(root: &std::path::Path, args: &[&str]) -> Self {
        Self::start_format(root, "json", args)
    }

    pub(crate) fn start_format(root: &std::path::Path, format: &str, args: &[&str]) -> Self {
        let watch = Self::spawn(root, &[&["--format", format], args].concat());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !watch
            .stderr_line(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("vlie check --watch did not announce readiness on stderr")
            .contains("Watching for changes")
        {}
        watch
    }

    /// Starts the watch over `root` with `args`, which name the format, and
    /// returns at once.
    pub(crate) fn spawn(root: &std::path::Path, args: &[&str]) -> Self {
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;
        use std::sync::mpsc;

        let mut child = crate::vlie_command()
            .args(["check", "--watch"])
            .args(args)
            .arg("--project")
            .arg(root)
            .env("VLIE_STORE", "0")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn vlie check --watch");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let (line_tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = line_tx.send(line);
            }
        });
        let (tx, diagnostics) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(serde_json::from_str(&line)).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            diagnostics,
            stderr: lines,
        }
    }

    /// The next line of stderr, if one arrives within `timeout`.
    pub(crate) fn stderr_line(&self, timeout: std::time::Duration) -> Option<String> {
        self.stderr.recv_timeout(timeout).ok()
    }

    /// The diagnostics printed until half a second passes with none more,
    /// which lets the reader thread deliver what was written.
    pub(crate) fn drain(&self) -> Vec<serde_json::Value> {
        std::iter::from_fn(|| {
            self.diagnostics
                .recv_timeout(std::time::Duration::from_millis(500))
                .ok()
                .map(|line| line.expect("each stdout line is a complete JSON value"))
        })
        .collect()
    }

    /// Waits up to 20 seconds for a diagnostic and returns it.
    pub(crate) fn next(&self) -> Option<serde_json::Value> {
        self.diagnostics
            .recv_timeout(std::time::Duration::from_secs(20))
            .ok()
            .map(|line| line.expect("each stdout line is a complete JSON value"))
    }
}

/// REQ-3227: unreadable source discovery fails both on startup and during
/// membership reconciliation. A new watch succeeds when access is restored.
#[cfg(unix)]
#[test]
fn check_watch_reports_unreadable_sources_and_recovers() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    for during_watch in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let locked = root.join("sources");
        std::fs::create_dir(&locked).unwrap();
        std::fs::write(locked.join("A.kt"), "class A").unwrap();
        let watch = during_watch.then(|| Watch::start(&root, &["--all", "--no-sync"]));
        let permissions = locked.metadata().unwrap().permissions();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
        if std::fs::read_dir(&locked).is_ok() {
            std::fs::set_permissions(&locked, permissions).unwrap();
            continue;
        }
        if during_watch {
            // An unrelated arrival forces a membership discovery while the
            // directory is unreadable.
            std::fs::write(root.join("B.java"), "class B {}").unwrap();
        }
        let mut watch = watch
            .unwrap_or_else(|| Watch::spawn(&root, &["--all", "--no-sync", "--format", "json"]));
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut error = None;
        while let Some(line) = watch.stderr_line(deadline.saturating_duration_since(Instant::now()))
        {
            if line.contains("Error: could not read workspace source or directory") {
                error = Some(line);
                break;
            }
        }
        std::fs::set_permissions(&locked, permissions).unwrap();
        assert!(error.is_some_and(|line| line.contains(locked.to_str().unwrap())));
        assert_eq!(watch.child.wait().unwrap().code(), Some(2));
        let recovered = Watch::start(&root, &["--all", "--no-sync"]);
        assert!(recovered.next().is_some());
    }
}

/// REQ-9501: the initial SARIF report and each subsequent watch batch are
/// independent JSON lines, including a batch with no diagnostics.
#[test]
fn check_watch_sarif_batches_are_json_lines() {
    let tmp = configured_java_project();
    let source = tmp.path().join("Bad.java");
    std::fs::write(&source, "class Bad {\n").unwrap();
    let watch = Watch::start_format(tmp.path(), "sarif", &["--min-severity", "error"]);
    let initial = watch.next().expect("initial SARIF document");
    assert_eq!(initial["version"], "2.1.0");
    assert!(!initial["runs"][0]["results"].as_array().unwrap().is_empty());
    assert!(watch.drain().is_empty(), "one document per batch");

    std::fs::write(&source, "class Bad {}\n").unwrap();
    let batch = watch.next().expect("SARIF document after edit");
    assert_eq!(batch["version"], "2.1.0");
    assert_eq!(batch["runs"][0]["results"], serde_json::json!([]));
    assert!(watch.drain().is_empty(), "one document per batch");
}

/// REQ-9501: each GitLab watch batch is a complete JSON array on one line,
/// including an empty array after the last diagnostic is repaired.
#[test]
fn check_watch_gitlab_batches_are_json_lines() {
    let tmp = configured_java_project();
    let source = tmp.path().join("Bad.java");
    std::fs::write(&source, "class Bad {\n").unwrap();
    let watch = Watch::start_format(tmp.path(), "gitlab", &["--min-severity", "error"]);
    let initial = watch.next().expect("initial GitLab array");
    let items = initial.as_array().unwrap();
    assert!(!items.is_empty());
    assert_eq!(items[0]["location"]["path"], "Bad.java");
    assert_eq!(items[0]["severity"], "major");
    assert!(watch.drain().is_empty(), "one array per batch");

    std::fs::write(&source, "class Bad {}\n").unwrap();
    let batch = watch.next().expect("GitLab array after edit");
    assert_eq!(batch, serde_json::json!([]));
    assert!(watch.drain().is_empty(), "one array per batch");
}

/// REQ-9501: SARIF file output stays pretty and replaces the previous batch.
#[test]
fn check_watch_sarif_file_replaces_the_pretty_document() {
    use std::time::{Duration, Instant};

    let tmp = configured_java_project();
    let source = tmp.path().join("Bad.java");
    let report = tmp.path().join("report.sarif");
    std::fs::write(&source, "class Bad {\n").unwrap();
    let watch = Watch::start_format(
        tmp.path(),
        "sarif",
        &[
            "--min-severity",
            "error",
            "--output",
            report.to_str().unwrap(),
        ],
    );
    let previous = tmp.path().join("previous.sarif");
    std::fs::hard_link(&report, &previous).unwrap();
    let initial = std::fs::read_to_string(&report).unwrap();
    let log: serde_json::Value = serde_json::from_str(&initial).unwrap();
    assert!(initial.lines().count() > 1);
    assert_eq!(log["version"], "2.1.0");
    assert!(!log["runs"][0]["results"].as_array().unwrap().is_empty());

    std::fs::write(&source, "class Bad {}\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = std::fs::read_to_string(&report).unwrap();
        let log: serde_json::Value = serde_json::from_str(&current).unwrap();
        assert!(current.lines().count() > 1);
        assert_eq!(log["version"], "2.1.0");
        if log["runs"][0]["results"] == serde_json::json!([]) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "watch did not replace SARIF report"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        std::fs::read_to_string(&previous).unwrap(),
        initial,
        "replacement leaves the previous batch intact"
    );
    assert!(watch.drain().is_empty(), "--output leaves stdout empty");
}

/// The initial report of `vlie check --watch <args>` over `root`.
fn watch_initial_report(root: &std::path::Path, args: &[&str]) -> Vec<serde_json::Value> {
    Watch::start(root, args).drain()
}

/// REQ-3212 and REQ-7514: a watch's initial JSON report includes the
/// skipped-extension notice alongside the classpath advisory.
#[test]
fn check_watch_reports_skipped_extensions_in_initial_json() {
    let tmp = tempfile::tempdir().unwrap();
    let extension = tmp.path().join(".vlie/extensions/own");
    std::fs::create_dir_all(&extension).unwrap();
    std::fs::write(extension.join("vlie-extension.toml"), "").unwrap();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();
    let report = watch_initial_report(tmp.path(), &["--no-sync"]);
    assert_eq!(report.len(), 2, "{report:?}");
    assert_eq!(report[0]["code"], "J33061");
    let notice = &report[1];
    assert_eq!(notice["skipped_extensions"].as_array().unwrap().len(), 1);
    assert!(
        notice["skipped_extensions"][0]
            .as_str()
            .unwrap()
            .ends_with("own")
    );
    assert!(
        notice["message"]
            .as_str()
            .unwrap()
            .contains("trust --grant")
    );
}

fn file_name_of(diagnostic: &serde_json::Value) -> String {
    diagnostic["file"]
        .as_str()
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

const WARNING_KT: &str = "class Consumer<in T>\nclass S\nfun f(): Consumer<in S>? = null\n";

/// REQ-3211: `--min-severity error` keeps a watch's initial report and each
/// change batch's report to errors.
#[test]
fn check_watch_honors_min_severity() {
    let tmp = tempfile::TempDir::new().unwrap();
    let a = tmp.path().join("A.java");
    std::fs::write(&a, "class A { boolean bad = 1; }\n").unwrap();
    std::fs::write(tmp.path().join("W.kt"), WARNING_KT).unwrap();
    let all = watch_initial_report(tmp.path(), &[]);
    assert!(
        all.iter().any(|d| d["severity"] != "error"),
        "the project must report a lesser diagnostic: {all:?}"
    );

    let watch = Watch::start(tmp.path(), &["--min-severity", "error"]);
    let initial = watch.drain();
    assert!(!initial.is_empty(), "the project has an error");
    assert!(
        initial.iter().all(|d| d["severity"] == "error"),
        "{initial:?}"
    );

    // A declaration edit checks the whole project again.
    std::fs::write(&a, "class A { boolean bad = 1; int more; }\n").unwrap();
    let first = watch.next().expect("the batch reports the error");
    let mut batch = vec![first];
    batch.extend(watch.drain());
    assert!(batch.iter().all(|d| d["severity"] == "error"), "{batch:?}");
}

/// REQ-1132: a watch of a stale model reports it in the initial report only,
/// and `--no-sync` starts no build for it.
#[cfg(unix)]
#[test]
fn check_watch_reports_a_stale_model_once() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let a = root.join("A.java");
    std::fs::write(&a, "class A { boolean bad = 1; }\n").unwrap();
    let build = root.join("build.gradle");
    std::fs::write(&build, "plugins { id 'java' }\n").unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(&wrapper, "#!/bin/sh\ntouch ran.marker\n").unwrap();
    let mut model: vlie_sync_dispatch::ProjectConfig = serde_json::from_str(
        r#"{"version":2,"build_system":"gradle","modules":[{"id":":app","path":".",
            "source_roots":[{"path":".","kind":"source","language":"java"}]}]}"#,
    )
    .unwrap();
    model.model_features = vlie_sync_dispatch::MODEL_FEATURES;
    model.build_files = Some(vlie_sync_dispatch::collect_build_file_hashes(
        root,
        Some(&model),
    ));
    vlie_sync_dispatch::write_project_config(root, &model).unwrap();
    std::fs::write(&build, "plugins { id 'application' }\n").unwrap();

    let stale = |d: &&serde_json::Value| d["code"] == "J33063";
    let watch = Watch::start(root, &["--no-sync"]);
    let initial = watch.drain();
    assert_eq!(initial.iter().filter(stale).count(), 1, "{initial:?}");

    std::fs::write(&a, "class A { boolean bad = 1; int more; }\n").unwrap();
    let first = watch.next().expect("the batch reports the error");
    let mut batch = vec![first];
    batch.extend(watch.drain());
    assert_eq!(batch.iter().filter(stale).count(), 0, "{batch:?}");
    assert!(!root.join("ran.marker").exists());
}

/// REQ-3210: `--file` limits a watch's initial report and each change batch
/// to that file, however many others change.
#[test]
fn check_watch_honors_file() {
    let tmp = configured_java_project();
    let (a, b) = (tmp.path().join("A.java"), tmp.path().join("B.java"));
    std::fs::write(&a, "class A { boolean x = 1; }\n").unwrap();
    std::fs::write(&b, "class B { boolean y = 1; }\n").unwrap();
    let watch = Watch::start(tmp.path(), &["--file", a.to_str().unwrap()]);
    let initial = watch.drain();
    assert!(!initial.is_empty());
    assert!(
        initial.iter().all(|d| file_name_of(d) == "A.java"),
        "{initial:?}"
    );

    // B changes first, then A, so a leak of B's report would arrive before
    // A's.
    std::fs::write(&b, "class B { boolean y = 1; int more; }\n").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    std::fs::write(&a, "class A { boolean x = 1; int more; }\n").unwrap();
    let first = watch.next().expect("the batch reports A");
    let mut batch = vec![first];
    batch.extend(watch.drain());
    assert!(
        batch.iter().all(|d| file_name_of(d) == "A.java"),
        "{batch:?}"
    );
}

/// Runs `vlie` with an open stdin that never receives a byte, and fails
/// the test when the command is still running after the deadline, so a
/// command that waits for an answer cannot pass.
fn run_with_silent_stdin(args: &[&str], xdg: &std::path::Path) -> std::process::Output {
    use std::time::{Duration, Instant};
    let mut child = crate::vlie_command()
        .args(args)
        .env("VLIE_STORE", "0")
        .env("XDG_CONFIG_HOME", xdg)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("failed to run vlie binary");
    let stdin = child.stdin.take();
    let deadline = Instant::now() + Duration::from_secs(60);
    while child.try_wait().expect("poll vlie").is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("{args:?} waited on stdin");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    drop(stdin);
    child.wait_with_output().expect("collect vlie output")
}

/// REQ-0735: no command waits on stdin off a terminal; the one question a
/// command could ask, trusting a workspace, is a refusal with exit 2 that
/// names the answering option.
#[test]
fn commands_do_not_wait_on_stdin_off_a_terminal() {
    let xdg = tempfile::tempdir().unwrap();
    let clean = tempfile::tempdir().unwrap();
    std::fs::write(clean.path().join("Good.java"), "class Good {}\n").unwrap();
    let dir = clean.path().to_str().unwrap();
    for (args, code) in [
        (vec!["check", "--all", "--project", dir], 0),
        (vec!["trust"], 0),
        (vec!["fmt", "--check", dir], 0),
    ] {
        let output = run_with_silent_stdin(&args, xdg.path());
        assert_eq!(output.status.code(), Some(code), "{args:?}");
    }

    let untrusted = clean.path().join("untrusted");
    std::fs::create_dir_all(&untrusted).unwrap();
    std::fs::write(untrusted.join("pom.xml"), "<project/>").unwrap();
    let output = run_with_silent_stdin(
        &["sync", "--project-dir", untrusted.to_str().unwrap()],
        xdg.path(),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--trust"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn project_with_missing_archive() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let src = root.join("src/main/java");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Bad.java"), "class Bad {").unwrap();
    let missing = root.join("libs/missing-1.0.jar");
    let present = root.join("libs/present-1.0.jar");
    write_jar(&present, 0);
    let model = serde_json::json!({
        "version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [{
                "path": src.to_string_lossy(),
                "kind": "source",
                "language": "java",
                "generated": false
            }],
            "dependencies": [
                {
                    "id": "g:missing:1.0",
                    "group": "g",
                    "artifact": "missing",
                    "version": "1.0",
                    "path": missing.to_string_lossy(),
                    "scope": "compile"
                },
                {
                    "id": "g:present:1.0",
                    "group": "g",
                    "artifact": "present",
                    "version": "1.0",
                    "path": present.to_string_lossy(),
                    "scope": "compile"
                }
            ]
        }]
    });
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    (tmp, missing)
}

/// REQ-8661: `vlie bench workspace` and `vlie check` (even when `.vlie.toml`
/// fails to parse) both report missing dependency archives on stderr.
#[test]
fn missing_archive_is_reported_by_bench_workspace_and_on_config_failure() {
    let (tmp, missing) = project_with_missing_archive();
    let expected = format!("warning: JAR not found: {}", missing.display());

    let format = format!("format-{}", vlie_store::STORE_FORMAT_VERSION);
    let workspace_store = tmp.path().join(".vlie/cache/index").join(&format);
    let library_cache = tmp.path().join(".vlie/cache/workspace-bench");
    let store_marker = workspace_store.join("data.mdb");
    let library_marker = library_cache.join("previous-run");
    for (cache, marker) in [
        (&workspace_store, &store_marker),
        (&library_cache, &library_marker),
    ] {
        std::fs::create_dir_all(cache).unwrap();
        std::fs::write(marker, "").unwrap();
    }

    std::fs::write(workspace_store.join("lock.mdb"), "").unwrap();
    std::fs::write(workspace_store.join("recovery.lock"), "").unwrap();

    let bench_command = || {
        let mut command = crate::vlie_command();
        command
            .args(["bench", "workspace"])
            .arg(tmp.path())
            .args(["--runs", "1", "--sample", "1"])
            .env("XDG_CACHE_HOME", tmp.path().join("user-cache"));
        command
    };
    let disabled = bench_command().env("VLIE_STORE", "0").output().unwrap();
    let disabled_stderr = String::from_utf8_lossy(&disabled.stderr);
    assert_eq!(disabled.status.code(), Some(2), "{disabled_stderr}");
    assert!(
        disabled_stderr.contains("workspace startup measurements require the persistent store"),
        "{disabled_stderr}"
    );
    assert!(store_marker.is_file() && library_marker.is_file());

    let bench_out = bench_command()
        .arg("-v")
        .env("VLIE_LOG", "[")
        .env("VLIE_STACK_SIZE", "invalid")
        .env_remove("VLIE_STORE")
        .output()
        .expect("failed to run vlie bench workspace");
    let bench_stderr = String::from_utf8_lossy(&bench_out.stderr);
    assert!(
        bench_out.status.success(),
        "bench workspace failed: {bench_stderr}"
    );
    assert!(bench_stderr.contains(&expected), "{bench_stderr}");
    assert_eq!(
        bench_stderr.matches("Ignoring the log filter").count(),
        1,
        "{bench_stderr}"
    );
    assert_eq!(
        bench_stderr.matches("VLIE_STACK_SIZE=invalid").count(),
        1,
        "{bench_stderr}"
    );
    assert_eq!(
        bench_stderr.matches("INFO running command").count(),
        3,
        "{bench_stderr}"
    );
    assert!(
        !store_marker.exists(),
        "benchmark kept the previous workspace store"
    );
    assert!(
        !library_marker.exists(),
        "benchmark kept the previous library cache"
    );
    assert!(
        library_cache
            .join("vlie/stubs")
            .join(format)
            .join("data.mdb")
            .is_file(),
        "benchmark did not populate its workspace-local library cache"
    );

    let json_out = bench_command()
        .args(["--log-format", "json", "-v"])
        .env("VLIE_LOG", "info")
        .env_remove("VLIE_STACK_SIZE")
        .env_remove("VLIE_STORE")
        .output()
        .unwrap();
    assert!(json_out.status.success(), "{json_out:?}");
    assert_eq!(json_out.stdout, bench_out.stdout);
    let json_stderr = String::from_utf8(json_out.stderr).unwrap();
    let startup: Vec<serde_json::Value> = json_stderr
        .lines()
        .filter(|line| line.contains("running command"))
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    assert_eq!(startup.len(), 3, "{json_stderr}");
    assert!(
        startup
            .iter()
            .all(|record| record["level"] == "INFO"
                && record["fields"]["message"] == "running command"),
        "{json_stderr}"
    );
    assert!(json_stderr.contains(&expected), "{json_stderr}");
    for prefix in ["Workspace of ", "Cache state: ", "Retained "] {
        let human_line = bench_stderr
            .lines()
            .find(|line| line.starts_with(prefix))
            .unwrap();
        assert!(
            json_stderr.lines().any(|line| line == human_line),
            "{json_stderr}"
        );
    }

    // Now break `.vlie.toml` and confirm neither `check` nor `check --watch`
    // drops the already-discovered missing-archive warning before exiting 2.
    std::fs::write(tmp.path().join(".vlie.toml"), "invalid toml [[[").unwrap();

    for args in [
        &["check", "--all", "--project", tmp.path().to_str().unwrap()][..],
        &[
            "check",
            "--all",
            "--watch",
            "--project",
            tmp.path().to_str().unwrap(),
        ][..],
    ] {
        let out = crate::vlie_command()
            .args(args)
            .env("VLIE_STORE", "0")
            .output()
            .expect("failed to run vlie binary");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&expected),
            "{args:?} dropped warning: {stderr}"
        );
        assert!(stderr.contains("Error:"), "{args:?}: {stderr}");
    }
}

/// REQ-3227, SPC-0750: `vlie check --watch` exits 2 (never Rust's panic code
/// 101) when writing to stdout or stderr fails, such as `/dev/full`.
#[cfg(target_os = "linux")]
#[test]
fn check_watch_exits_2_when_stdout_or_stderr_write_fails() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let open_dev_full = || {
        std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("/dev/full must open for writing on Linux")
    };

    let stdout_status = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--watch",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::from(open_dev_full()))
        .stderr(std::process::Stdio::null())
        .status()
        .expect("failed to run vlie check --watch with /dev/full stdout");
    assert_eq!(
        stdout_status.code(),
        Some(2),
        "stdout -> /dev/full must exit 2, got {stdout_status}"
    );

    let stderr_status = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--watch",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::from(open_dev_full()))
        .status()
        .expect("failed to run vlie check --watch with /dev/full stderr");
    assert_eq!(
        stderr_status.code(),
        Some(2),
        "stderr -> /dev/full must exit 2, got {stderr_status}"
    );
}

/// The one salted workspace store below the user cache `cache`, whose
/// repository group and salt must both be digests.
fn only_workspace_store(cache: &Path) -> PathBuf {
    let only_directory = |parent: &Path, digits: usize| {
        let directories: Vec<_> = std::fs::read_dir(parent)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect();
        assert_eq!(directories.len(), 1, "{directories:?}");
        let name = directories[0].file_name().unwrap().to_str().unwrap();
        assert_eq!(name.len(), digits, "{name}");
        assert!(name.bytes().all(|byte| byte.is_ascii_hexdigit()), "{name}");
        directories[0].clone()
    };
    only_directory(&only_directory(&cache.join("vlie/repos"), 64), 16)
}

/// REQ-6223, REQ-8304: two worktrees of one repository check against one
/// store, and each reports what a check without a store reports there, cold,
/// warm, warmed by its sibling alone, after its sibling's edit, and at any
/// number of jobs.
#[test]
fn sibling_worktrees_share_a_store_and_report_what_a_cold_check_does() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let cache = base.join("cache");
    let (main, linked) = (base.join("main"), base.join("linked"));
    std::fs::create_dir(&main).unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&main)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    std::fs::write(
        main.join("A.java"),
        "class A extends B { int f() { return g(); } }",
    )
    .unwrap();
    std::fs::write(
        main.join("B.java"),
        "class B { String g() { return null; } }",
    )
    .unwrap();
    std::fs::write(main.join("C.kt"), "class C : A() {").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "first"]);
    git(&[
        "worktree",
        "add",
        "-q",
        linked.to_str().unwrap(),
        "-b",
        "other",
    ]);

    let check = |root: &Path, enabled: bool, jobs: &str| {
        let out = crate::vlie_command()
            .args(["check", "--all", "--project"])
            .arg(root)
            .args(["--format", "json", "--jobs", jobs])
            .env("VLIE_STORE", if enabled { "1" } else { "0" })
            .env("XDG_CACHE_HOME", &cache)
            .output()
            .unwrap();
        assert!(
            matches!(out.status.code(), Some(0 | 1)),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        // The two worktrees differ in their directory alone.
        let text = String::from_utf8(out.stdout).unwrap();
        (
            out.status.code(),
            text.replace(root.to_str().unwrap(), "$ROOT"),
        )
    };
    let cold = check(&main, false, "1");
    assert_eq!(cold.0, Some(1));
    assert_eq!(check(&main, true, "1"), cold, "filling the store");
    for jobs in ["1", "2", "4"] {
        assert_eq!(check(&main, true, jobs), cold, "warm, {jobs} jobs");
        assert_eq!(check(&linked, true, jobs), cold, "sibling, {jobs} jobs");
    }
    only_workspace_store(&cache);

    std::fs::write(linked.join("B.java"), "class B { int g() { return 1; } }").unwrap();
    let edited = check(&linked, false, "1");
    assert_ne!(edited, cold);
    for jobs in ["1", "4"] {
        assert_eq!(check(&linked, true, jobs), edited, "edited, {jobs} jobs");
        assert_eq!(
            check(&main, true, jobs),
            cold,
            "beside an edit, {jobs} jobs"
        );
    }
}

/// A native cached check creates one versioned store for the workspace.
#[test]
fn stored_check_creates_one_workspace_store() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {").unwrap();
    std::fs::write(root.path().join("B.java"), "class B {}").unwrap();
    std::fs::write(root.path().join("C.kt"), "class C {").unwrap();
    let output = crate::vlie_command()
        .args(["check", "--all", "--project"])
        .arg(root.path())
        .args(["--format", "json"])
        .env("VLIE_STORE", "1")
        .env("XDG_CACHE_HOME", cache.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let store = only_workspace_store(cache.path());
    let format = format!("format-{}", vlie_store::STORE_FORMAT_VERSION);
    assert!(store.join(format).join("data.mdb").is_file());
    assert!(!root.path().join(".vlie/cache/index").exists());
}

/// REQ-8265, REQ-8266: `vlie check --watch --format json` runs the full
/// check on the initial pass, type and flow diagnostics included,
/// re-analyzes cross-file dependents when a referenced declaration changes
/// on disk, and exits 0 cleanly on Ctrl+C: `SIGINT` on Unix, the console's
/// Ctrl+Break on Windows.
#[test]
fn check_watch_reports_full_and_dependent_diagnostics_and_exits_on_interrupt() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    struct KillOnDrop(Option<std::process::Child>);
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            if let Some(mut child) = self.0.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }

    let tmp = configured_java_project();
    let dep = tmp.path().join("Dep.java");
    let use_file = tmp.path().join("Use.java");
    std::fs::write(&dep, "class Dep {\n  static int value() { return 1; }\n}\n").unwrap();
    std::fs::write(
        &use_file,
        "class Use {\n  boolean initErr = 1;\n  int fromDep = Dep.value();\n  int flow() { int u; return u; }\n}\n",
    )
    .unwrap();

    let mut command = crate::vlie_command();
    // A process group of its own, so the console's Ctrl+Break reaches the
    // watch alone.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP,
    );
    let mut child = command
        .args([
            "check",
            "--all",
            "--watch",
            "--format",
            "json",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn vlie check --watch");

    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let mut guard = KillOnDrop(Some(child));

    let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);
    let stderr_thread = std::thread::spawn(move || {
        let mut signalled = false;
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if !signalled && line.contains("Watching for changes") {
                let _ = ready_tx.try_send(());
                signalled = true;
            }
        }
    });

    let (diag_tx, diag_rx) = mpsc::channel::<serde_json::Value>();
    let stdout_thread = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) {
                let _ = diag_tx.send(value);
            }
        }
    });

    ready_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("vlie check --watch did not announce readiness on stderr");

    // 1. The initial pass emits the full check, not just syntax: the type
    //    mismatch on line 1 and the flow error on line 3.
    let mut initial = Vec::new();
    while initial.len() < 2 {
        let diag = diag_rx
            .recv_timeout(Duration::from_secs(15))
            .expect("expected the initial type and flow diagnostics on stdout");
        initial.push(diag);
    }
    let found: Vec<(String, String, String, u64)> = initial
        .iter()
        .map(|d| {
            (
                d["file"]
                    .as_str()
                    .unwrap_or_default()
                    .rsplit(['/', '\\'])
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                d["code"].as_str().unwrap_or_default().to_owned(),
                d["severity"].as_str().unwrap_or_default().to_owned(),
                d["range"]["start"]["line"].as_u64().unwrap_or(u64::MAX),
            )
        })
        .collect();
    let expect = |code: &str, line: u64| {
        (
            "Use.java".to_owned(),
            code.to_owned(),
            "error".to_owned(),
            line,
        )
    };
    assert!(
        found.contains(&expect("J08001", 1)),
        "expected J08001 TypeMismatch: {found:?}"
    );
    assert!(
        found.contains(&expect("J21001", 3)),
        "expected J21001 VariableMightNotBeInitialized: {found:?}"
    );

    // 2. Change Dep.value()'s return type on disk so Use.java line 2 breaks.
    std::fs::write(
        &dep,
        "class Dep {\n  static boolean value() { return true; }\n}\n",
    )
    .unwrap();

    let deadline = Instant::now() + Duration::from_secs(15);
    let mut saw_dependent_error = false;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match diag_rx.recv_timeout(remaining) {
            Ok(diag) => {
                if diag["file"]
                    .as_str()
                    .is_some_and(|f| f.ends_with("Use.java"))
                    && diag["range"]["start"]["line"] == 2
                    && diag["code"] == "J08001"
                    && diag["severity"] == "error"
                {
                    saw_dependent_error = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    assert!(
        saw_dependent_error,
        "editing Dep.java must re-analyze dependent Use.java and report a diagnostic on line 2"
    );

    // 3. Clean termination on Ctrl+C.
    let mut child = guard.0.take().expect("child still running");
    interrupt(&child);
    let exit_deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().expect("try_wait failed") {
            break status;
        }
        if Instant::now() >= exit_deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("vlie check --watch did not exit within 10s of Ctrl+C");
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    assert_eq!(
        status.code(),
        Some(0),
        "vlie check --watch must exit 0 on Ctrl+C, got {status:?}"
    );

    let _ = stdout_thread.join();
    let _ = stderr_thread.join();
}

/// Send `child` the platform's Ctrl+C: `SIGINT` on Unix.
#[cfg(unix)]
fn interrupt(child: &std::process::Child) {
    let pid = libc::pid_t::try_from(child.id()).expect("child pid fits in pid_t");
    // SAFETY: `pid` is the positive process ID of the live child, and
    // `libc::SIGINT` is a valid signal number.
    let rc = unsafe { libc::kill(pid, libc::SIGINT) };
    assert_eq!(rc, 0, "sending SIGINT to watch process failed");
}

/// Send `child` the platform's Ctrl+C: the console's Ctrl+Break to the
/// process group the child leads, as Ctrl+C is off in a new group.
#[cfg(windows)]
fn interrupt(child: &std::process::Child) {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, GenerateConsoleCtrlEvent};
    // SAFETY: the child was spawned with `CREATE_NEW_PROCESS_GROUP`, so its
    // id names a process group of the console this test shares.
    let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) };
    assert_ne!(sent, 0, "sending Ctrl+Break to the watch process failed");
}
