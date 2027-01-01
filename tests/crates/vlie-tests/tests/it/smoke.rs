use std::path::{Path, PathBuf};
use std::process::Command;

/// REQ-9962: `vlie`, `vlie version` and `vlie --version` print the one line
/// `vlie <version>`, the workspace version with no prefix.
#[test]
fn every_version_command_prints_one_line() {
    let expected = format!("vlie {}\n", env!("CARGO_PKG_VERSION"));
    for args in [&[][..], &["version"], &["--version"]] {
        let output = crate::vlie_command()
            .args(args)
            .output()
            .expect("failed to run vlie binary");

        assert!(output.status.success(), "{args:?} exits 0");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{args:?}"
        );
    }
}

/// REQ-9954: a `VLIE_STACK_SIZE` below the floor or past the cap is ignored
/// with a warning on stderr, and the run goes on with the default stack.
#[test]
fn an_out_of_range_stack_size_is_ignored_with_a_warning() {
    for value in ["8", "4097", &usize::MAX.to_string()] {
        let config = tempfile::tempdir().unwrap();
        // A command the engine runs: `vlie` answers `version` itself, with no
        // analysis thread to size.
        let output = crate::vlie_command()
            .arg("trust")
            .env("XDG_CONFIG_HOME", config.path())
            .env("VLIE_STACK_SIZE", value)
            .output()
            .expect("failed to run vlie binary");

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{value}: {stderr}");
        assert!(
            stderr.contains(&format!("VLIE_STACK_SIZE={value}")),
            "{value}: {stderr}"
        );
    }
}

/// REQ-0757: the `vlie check` refusal names both `vlie sync --trust` and
/// `--no-sync`; `vlie sync` has no `--no-sync`, so its refusal names only the
/// trust command.
#[test]
fn untrusted_refusals_name_only_the_options_of_the_command() {
    let config = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    // A model synced from an older `pom.xml`, so `vlie check` needs a sync.
    let model = serde_json::json!({
        "version": 2,
        "build_system": "maven",
        "build_files": {"pom.xml": "stale"},
        "modules": [{"id": ":app", "path": ".", "source_roots": [], "dependencies": []}]
    });
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let refusal = |args: &[&str]| {
        let output = crate::vlie_command()
            .env("XDG_CONFIG_HOME", config.path())
            .env("VLIE_STORE", "0")
            .args(args)
            .current_dir(root)
            .output()
            .expect("failed to run vlie binary");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        String::from_utf8_lossy(&output.stderr).trim().to_string()
    };

    assert_eq!(
        refusal(&["check", "--all"]),
        "vlie: this workspace isn't trusted, so its Maven build won't run; \
         run 'vlie sync --trust' to trust it, or pass '--no-sync' to use the last synced model"
    );
    assert_eq!(
        refusal(&["sync"]),
        "vlie: this workspace isn't trusted, so its Maven build won't run; \
         run 'vlie sync --trust' to trust it"
    );
    assert_eq!(refusal(&["sync", "--if-stale"]), refusal(&["sync"]));
}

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

/// REQ-7514: unknown dependencies are reported once at the workspace level.
#[test]
fn check_reports_incomplete_classpath_once() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("A.java"), "class A { Dependency a; }").unwrap();
    std::fs::write(tmp.path().join("B.java"), "class B { Dependency b; }").unwrap();
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--format",
            "json",
            "--project",
        ])
        .arg(tmp.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let findings: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(findings.len(), 1, "{stdout}");
    assert_eq!(findings[0]["code"], "J33061");
    assert!(
        findings[0]["message"]
            .as_str()
            .unwrap()
            .contains("affected file count 2")
    );
}

#[test]
fn check_exits_0_and_prints_nothing_on_stdout_for_a_clean_project() {
    let tmp = configured_java_project();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();

    let output = crate::vlie_command()
        .args(["check", "--all", "--project", tmp.path().to_str().unwrap()])
        .output()
        .expect("failed to run vlie binary");

    assert!(output.status.success(), "expected exit 0");
    assert!(
        output.stdout.is_empty(),
        "clean project must produce no diagnostic payload on stdout"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("No issues found."));
}

#[test]
fn check_exits_1_and_reports_text_diagnostics_by_default() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args(["check", "--all", "--project", tmp.path().to_str().unwrap()])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Bad.java") && stdout.contains("error["),
        "expected a text-formatted diagnostic line, got: {stdout}"
    );
}

/// A project whose only diagnostic is a warning (K09018), with no library
/// types, so the result doesn't depend on a JDK or a Kotlin stdlib.
fn warning_only_project() -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("W.kt"),
        "class Consumer<in T>\nclass S\nfun f(): Consumer<in S>? = null\n",
    )
    .unwrap();
    tmp
}

/// REQ-3224 and REQ-3410, issue #526: the default `--fail-on` threshold is
/// `error`, so a run that reports only a warning exits 0.
#[test]
fn check_exits_0_when_only_warnings_are_reported() {
    let tmp = warning_only_project();

    let output = crate::vlie_command()
        .args(["check", "--all", "--project", tmp.path().to_str().unwrap()])
        .output()
        .expect("failed to run vlie binary");

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("warning[K09018]"), "got: {stdout}");
    assert_eq!(output.status.code(), Some(0));
}

/// REQ-3224, issue #526: `--fail-on warning` fails a run that reports a
/// warning.
#[test]
fn check_fail_on_warning_exits_1_for_a_warning() {
    let tmp = warning_only_project();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--fail-on",
            "warning",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
}

/// REQ-3224, issue #526: an error is at or above every threshold, so
/// `--fail-on error` still fails a run that reports one.
#[test]
fn check_fail_on_error_exits_1_for_an_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--fail-on",
            "error",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
}

/// REQ-7422, REQ-7423: the exit status counts a generated file's compilation
/// error, and a warning there that the configuration promotes to an error
/// only where `[lint].generated` is on.
#[test]
fn check_exit_status_follows_generated_source_reporting() {
    let status = |file: &str, source: &str, toml: &str| {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("target/generated-sources").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
        std::fs::write(tmp.path().join(".vlie.toml"), toml).unwrap();
        crate::vlie_command()
            .args(["check", "--all", "--project", tmp.path().to_str().unwrap()])
            .output()
            .expect("failed to run vlie binary")
            .status
            .code()
    };
    assert_eq!(status("Bad.java", "class Bad {", ""), Some(1));
    let warning = "class Consumer<in T>\nclass S\nfun f(): Consumer<in S>? = null\n";
    let promoted = "[lint.rules]\n\"K09018\" = \"error\"\n";
    assert_eq!(status("W.kt", warning, promoted), Some(0));
    let opted_in = format!("[lint]\ngenerated = true\n{promoted}");
    assert_eq!(status("W.kt", warning, &opted_in), Some(1));
}

/// REQ-9907: with a working set, only its modules' diagnostics are reported,
/// and names still resolve into the modules outside it.
#[test]
fn check_reports_only_the_working_set_and_resolves_past_it() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let core = root.join("core/src/main/java/core");
    let web = root.join("web/src/main/java/web");
    std::fs::create_dir_all(&core).unwrap();
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(
        core.join("A.java"),
        "package core;\nclass A {\n  web.B b;\n  void f() { int x = \"s\"; }\n}\n",
    )
    .unwrap();
    std::fs::write(
        web.join("B.java"),
        "package web;\npublic class B {\n  void g() { int y = \"t\"; }\n}\n",
    )
    .unwrap();
    let module = |id: &str, dir: &str| {
        serde_json::json!({
            "id": id,
            "path": dir,
            "source_roots": [{
                "path": root.join(dir).join("src/main/java").to_string_lossy(),
                "kind": "source",
                "language": "java",
                "generated": false
            }]
        })
    };
    let model = serde_json::json!({
        "version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [module(":core", "core"), module(":web", "web")],
        "working_set": [":core"]
    });
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie binary");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let files: Vec<String> = stdout
        .lines()
        .map(|line| {
            let value: serde_json::Value = serde_json::from_str(line).expect("valid JSON");
            value["file"].as_str().unwrap().to_owned()
        })
        .collect();
    assert!(!files.is_empty(), "core's type error must be reported");
    assert!(files.iter().all(|f| f.ends_with("A.java")), "{stdout}");
    assert!(
        !stdout.contains("cannot find"),
        "web.B must resolve: {stdout}"
    );
}

/// REQ-9907: compilation-level diagnostics (compiler options, `-Werror`)
/// report only working-set modules and count only them in the exit code,
/// including when modules share a build descriptor or `--file` targets an
/// excluded module; with no working set both modules report.
#[test]
fn check_compilation_diagnostics_respect_working_set() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let core_src = root.join("core/src/main/java/core");
    let web_src = root.join("web/src/main/java/web");
    std::fs::create_dir_all(&core_src).unwrap();
    std::fs::create_dir_all(&web_src).unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join("core/pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join("web/pom.xml"), "<project/>").unwrap();
    std::fs::write(core_src.join("Core.java"), "package core;\nclass Core {}\n").unwrap();
    // Raw-type use triggers javac's `-Xlint:rawtypes` warning (`J09010`),
    // which turns into `J33002` under `-Werror`.
    std::fs::write(
        web_src.join("Web.java"),
        "package web;\nimport java.util.List;\nclass Web { List l; }\n",
    )
    .unwrap();

    let write_model = |working_set: &[&str], core_args: &[&str], web_args: &[&str]| {
        let model = serde_json::json!({
            "version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": vlie_sync_dispatch::collect_build_file_hashes(root, None),
            "build_system": "maven",
            "working_set": working_set,
            "modules": [
                {
                    "id": ":core",
                    "path": "core",
                    "source_roots": [{
                        "path": "core/src/main/java",
                        "kind": "source",
                        "language": "java"
                    }],
                    "compiler": {"java_compiler_args": core_args}
                },
                {
                    "id": ":web",
                    "path": "web",
                    "source_roots": [{
                        "path": "web/src/main/java",
                        "kind": "source",
                        "language": "java"
                    }],
                    "compiler": {"java_compiler_args": web_args}
                }
            ]
        });
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    };

    let run = |extra_args: &[&str]| {
        let mut cmd = crate::vlie_command();
        cmd.args(["check", "--format", "json", "--project"])
            .arg(root)
            .args(extra_args)
            .env("VLIE_STORE", "0");
        let output = cmd.output().expect("failed to run vlie binary");
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
        let items: Vec<serde_json::Value> = stdout
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("valid JSON"))
            .collect();
        (output.status.code(), items, stdout)
    };

    // 1. Both modules have a compilation error; working set `:core` reports only `:core`.
    write_model(
        &[":core"],
        &["-encoding", "BAD_CORE"],
        &["-encoding", "BAD_WEB"],
    );
    let (code, items, stdout) = run(&["--all"]);
    assert_eq!(code, Some(1), "{stdout}");
    let comp: Vec<_> = items.iter().filter(|v| v["code"] == "J33001").collect();
    assert_eq!(comp.len(), 1, "{stdout}");
    assert!(
        comp[0]["file"].as_str().unwrap().ends_with("core/pom.xml"),
        "{stdout}"
    );
    assert!(
        comp[0]["message"].as_str().unwrap().contains("BAD_CORE"),
        "{stdout}"
    );

    // 2. Only the excluded module has a compilation error and `-Werror` warning;
    // exit code is 0 and neither `J33001` nor `J33002` is reported.
    write_model(
        &[":core"],
        &[],
        &["-encoding", "BAD_WEB", "-Xlint:rawtypes", "-Werror"],
    );
    let (code, items, stdout) = run(&["--all"]);
    assert_eq!(code, Some(0), "{stdout}");
    assert!(
        items
            .iter()
            .all(|v| v["code"] != "J33001" && v["code"] != "J33002"),
        "{stdout}"
    );

    // 3. `--file` on an excluded module does not widen the compilation module set:
    // `:web`'s raw-type warning (`J09010`) is reported on `Web.java`, while
    // neither `:web`'s invalid option (`J33001`) nor its `-Werror` (`J33002`)
    // is reported.
    let (code, items, stdout) = run(&["--file", web_src.join("Web.java").to_str().unwrap()]);
    assert_eq!(code, Some(0), "{stdout}");
    assert!(
        items.iter().any(|v| v["code"] == "J09010"),
        "expected raw-type warning on Web.java: {stdout}"
    );
    assert!(
        items
            .iter()
            .all(|v| v["code"] != "J33001" && v["code"] != "J33002"),
        "{stdout}"
    );

    // 3b. Positive `-Werror` control: when `:web` IS admitted into the working
    // set, the same raw-type warning triggers `J33002` and exit code 1.
    write_model(&[":web"], &[], &["-Xlint:rawtypes", "-Werror"]);
    let (code, items, stdout) = run(&["--all"]);
    assert_eq!(code, Some(1), "{stdout}");
    assert!(
        items.iter().any(|v| v["code"] == "J33002"),
        "expected J33002 when :web is admitted: {stdout}"
    );

    // 4. With no working set, both modules' compilation errors are reported.
    write_model(&[], &["-encoding", "BAD_CORE"], &["-encoding", "BAD_WEB"]);
    let (code, items, stdout) = run(&["--all"]);
    assert_eq!(code, Some(1), "{stdout}");
    let comp: Vec<_> = items.iter().filter(|v| v["code"] == "J33001").collect();
    assert_eq!(comp.len(), 2, "{stdout}");

    // 5. Shared descriptor path: removing per-module `pom.xml` puts both on
    // `.vlie/project.json`; working set `:core` keeps only `BAD_CORE`.
    std::fs::remove_file(root.join("core/pom.xml")).unwrap();
    std::fs::remove_file(root.join("web/pom.xml")).unwrap();
    write_model(
        &[":core"],
        &["-encoding", "BAD_CORE"],
        &["-encoding", "BAD_WEB"],
    );
    let (code, items, stdout) = run(&["--all"]);
    assert_eq!(code, Some(1), "{stdout}");
    let comp: Vec<_> = items.iter().filter(|v| v["code"] == "J33001").collect();
    assert_eq!(comp.len(), 1, "{stdout}");
    assert!(
        comp[0]["message"].as_str().unwrap().contains("BAD_CORE"),
        "{stdout}"
    );
}

/// A dependency archive the project model names but the disk lacks is named
/// in a warning on stderr, while stdout carries only the JSON diagnostics.
#[test]
fn check_warns_of_a_missing_archive_on_stderr_apart_from_json() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let src = root.join("src/main/java");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Bad.java"), "class Bad {").unwrap();
    let missing = root.join("libs/missing-1.0.jar");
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
            "dependencies": [{
                "id": "g:missing:1.0",
                "group": "g",
                "artifact": "missing",
                "version": "1.0",
                "path": missing.to_string_lossy(),
                "scope": "compile"
            }]
        }]
    });
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!("warning: JAR not found: {}", missing.display())),
        "{stderr}"
    );
    assert_eq!(stderr.matches("JAR not found:").count(), 1, "{stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stdout.is_empty(), "the syntax error must be reported");
    for line in stdout.lines() {
        let value: serde_json::Value = serde_json::from_str(line).expect("valid JSON");
        assert!(
            value["file"].as_str().unwrap().ends_with("Bad.java"),
            "{line}"
        );
    }
    assert!(!stdout.contains("JAR not found"), "{stdout}");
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

#[test]
fn check_format_json_emits_one_valid_ndjson_object_per_diagnostic() {
    let tmp = configured_java_project();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "expected exactly one NDJSON line");
    let value: serde_json::Value = serde_json::from_str(lines[0]).expect("valid JSON");
    assert!(value["file"].as_str().unwrap().ends_with("Bad.java"));
    assert_eq!(value["severity"], "error");
}

/// Runs `vlie check --format json` on one Java file and returns the first
/// diagnostic with `code`.
fn json_diagnostic(file: &str, source: &str, code: &str) -> serde_json::Value {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join(file), source).unwrap();
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("valid JSON"))
        .find(|v| v["code"] == code)
        .unwrap_or_else(|| panic!("no {code} in: {stdout}"))
}

/// REQ-0732, REQ-9801: `json` and `agent` each name the fixes of an
/// unresolved `List` by the same stable identifiers.
#[test]
fn check_fixes_carry_stable_identifiers_in_json_and_agent() {
    let tmp = import_fix_project("");
    let root = tmp.path();
    std::fs::write(
        root.join("p/List.java"),
        "package p;\npublic class List {}\n",
    )
    .unwrap();
    std::fs::write(root.join("A.java"), "class A { List s; }\n").unwrap();

    let [json, agent] = ["json", "agent"].map(|format| {
        let output = crate::vlie_command()
            .args([
                "check",
                "--all",
                "--format",
                format,
                "--project",
                root.to_str().unwrap(),
            ])
            .env("VLIE_STORE", "0")
            .output()
            .expect("failed to run vlie binary");
        let stdout = String::from_utf8_lossy(&output.stdout);
        stdout
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("valid JSON"))
            .find(|d| d["file"].as_str().is_some_and(|f| f.ends_with("A.java")))
            .unwrap_or_else(|| panic!("no A.java diagnostic in {format}: {stdout}"))["codeActions"]
            .clone()
    });
    let ids: Vec<_> = json
        .as_array()
        .expect("codeActions")
        .iter()
        .map(|fix| fix["id"].as_str().expect("id"))
        .collect();
    assert!(ids.contains(&"add-import:p.List"), "{json}");
    assert_eq!(agent, json);
}

/// REQ-0732: a script reads the identifier of each fix `file.code_actions` returns.
#[test]
fn script_fixes_carry_stable_identifiers() {
    let tmp = import_fix_project("");
    let output = crate::vlie_command()
        .current_dir(tmp.path())
        .args([
            "eval",
            "f = workspace.file('A.java')\n[x.id for x in f.code_actions(f.diagnostics()[0])]",
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stdout).ok(),
        Some(serde_json::json!(["add-import:p.Single"])),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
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

/// The `edit` of the fix titled `title` on the first `A.java` diagnostic of
/// `vlie check --format json` over `root`.
fn fix_edit(root: &std::path::Path, title: &str, extra: &[&str]) -> serde_json::Value {
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--project",
            root.to_str().unwrap(),
        ])
        .args(extra)
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .map(|l| serde_json::from_str::<serde_json::Value>(l).expect("valid JSON"))
        .filter(|d| d["file"].as_str().is_some_and(|f| f.ends_with("A.java")))
        .flat_map(|d| d["codeActions"].as_array().cloned().unwrap_or_default())
        .find(|fix| fix["title"] == title)
        .map(|fix| fix["edit"].clone())
        .unwrap_or_else(|| panic!("no fix {title:?} in: {stdout}"))
}

/// REQ-3313, REQ-9801: the quickfix code actions of `vlie check --format json` are
/// computed with the file's resolved format settings, so a project that sets
/// `[format]` still gets its validated import fix.
#[test]
fn check_json_fixes_follow_the_projects_format_settings() {
    let tmp = import_fix_project("[format]\nindent_width = 2\n");
    let edit = fix_edit(tmp.path(), "Import 'p.Single'", &[]);
    let text = edit.to_string();
    assert!(text.contains(r"import p.Single;\n\n"), "{text}");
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

/// REQ-3313: the import fix of `vlie check --format json` places the import
/// by the file's `static_imports` setting.
#[test]
fn check_json_import_fix_follows_the_static_import_placement() {
    let place = |vlie_toml: &str| {
        let tmp = import_fix_project(vlie_toml);
        std::fs::write(
            tmp.path().join("A.java"),
            "import static p.Single.*;\n\nclass A { Single s; }\n",
        )
        .unwrap();
        fix_edit(tmp.path(), "Import 'p.Single'", &[]).to_string()
    };
    let last = place("");
    assert!(last.contains(r"import p.Single;\n\n"), "{last}");
    let first = place("[format.java]\nstatic_imports = \"first\"\n");
    assert!(first.contains(r"\n\nimport p.Single;"), "{first}");
}

/// REQ-8853: JSON fixes, check --fix, and standalone fix use the explicit
/// format configuration. Import placement makes the selected layout observable.
#[test]
fn configuration_discovery_explicit_check_and_standalone_fixes() {
    let tmp = import_fix_project("[format]\nindent_width = 2\nstatic_imports = \"last\"\n");
    let root = tmp.path();
    std::fs::write(
        root.join("p/Single.java"),
        "package p;\npublic class Single { public static final int VALUE = 1; }\n",
    )
    .unwrap();
    let source = concat!(
        "import static p.Single.VALUE;\n\n",
        "class A { Single s; int n = VALUE; }\n",
    );
    let file = root.join("A.java");
    std::fs::write(&file, source).unwrap();
    let explicit = root.join("explicit.toml");
    std::fs::write(
        &explicit,
        "[format]\nindent_width = 5\nstatic_imports = \"first\"\n",
    )
    .unwrap();
    let config = explicit.to_str().unwrap();
    let edit = fix_edit(root, "Import 'p.Single'", &["--config", config]).to_string();
    assert!(edit.contains(r"\n\nimport p.Single;"), "{edit}");
    let output = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            root.to_str().unwrap(),
            "--config",
            config,
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(
        after.contains("import static p.Single.VALUE;\n\nimport p.Single;"),
        "{after}"
    );

    std::fs::write(&file, source).unwrap();
    let target = format!("{}:3:11", file.display());
    let output = crate::vlie_command()
        .args([
            "fix",
            &target,
            "--fix",
            "add-import:p.Single",
            "--apply",
            "--allow-dirty",
            "--project-dir",
            root.to_str().unwrap(),
            "--config",
            config,
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let after = std::fs::read_to_string(&file).unwrap();
    assert!(
        after.contains("import static p.Single.VALUE;\n\nimport p.Single;"),
        "{after}"
    );
}

/// REQ-3313, REQ-3314: `vlie check` stops on an invalid `[format]` value with
/// exit 2 and names the key, so no fix is laid out with ignored settings.
#[test]
fn check_stops_on_an_invalid_format_setting() {
    let tmp = import_fix_project("[format]\nindent_width = 99\n");
    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("indent_width"));
}

/// ADR-0384 outcome 3, REQ-3420: a redeclaration points at the first
/// declaration.
#[test]
fn check_format_json_relates_a_redeclaration_to_the_first_declaration() {
    let d = json_diagnostic(
        "A.java",
        "class A {\n  class I {}\n  class I {}\n}\n",
        "J05002",
    );
    let related = &d["relatedInformation"][0];
    assert!(related["file"].as_str().unwrap().ends_with("A.java"));
    assert_eq!(related["range"]["start"]["line"], 1);
    assert_eq!(related["range"]["start"]["character"], 8);
    assert_eq!(related["message"], "first declared here");
}

/// ADR-0384 outcome 3, REQ-3420: an override conflict points at the
/// overridden method.
#[test]
fn check_format_json_relates_an_override_to_the_overridden_method() {
    let d = json_diagnostic(
        "B.java",
        "class B {\n  public void m() {}\n}\nclass C extends B {\n  void m() {}\n}\n",
        "J13005",
    );
    let related = &d["relatedInformation"][0];
    assert!(related["file"].as_str().unwrap().ends_with("B.java"));
    assert_eq!(related["range"]["start"]["line"], 1);
    assert_eq!(related["range"]["start"]["character"], 14);
    assert_eq!(related["message"], "overridden method");
}

#[test]
fn check_format_sarif_emits_a_valid_sarif_log() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "sarif",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).lines().count() > 1);
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout must be a single valid JSON doc");
    assert_eq!(value["version"], "2.1.0");
    let results = value["runs"][0]["results"].as_array().unwrap();
    assert!(!results.is_empty());
    for result in results {
        assert!(result.get("resultId").is_none(), "{result}");
        let fingerprint = result["partialFingerprints"]["vlie/v1"]
            .as_str()
            .expect("every result carries a fingerprint");
        assert_eq!(fingerprint.len(), 16, "{fingerprint}");
    }
}

/// REQ-3230, issue #532: `--format agent` is a valid value, and the format
/// it selects carries the agent-only fields `format_agent` already produces.
#[test]
fn check_format_agent_emits_one_valid_object_per_diagnostic() {
    let tmp = configured_java_project();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "agent",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "expected exactly one NDJSON line");
    let value: serde_json::Value = serde_json::from_str(lines[0]).expect("valid JSON");
    assert_eq!(value["schema_version"], 1);
    assert!(value.get("partial_ast").is_some());
    assert!(value.get("enclosing_scope").is_some());
    assert!(value.get("expected_tokens").is_some());
    assert!(value.get("recovery").is_some());
}

/// REQ-8857: `vlie check -f github` emits GitHub Actions workflow commands.
#[test]
fn check_format_github_emits_workflow_commands() {
    let tmp = configured_java_project();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "-f",
            "github",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "expected one workflow command: {stdout}");
    assert!(
        lines[0].starts_with("::error file=Bad.java,line=1,endLine=1,col=")
            && lines[0].contains(",title="),
        "unexpected GitHub workflow command: {}",
        lines[0]
    );
}

/// REQ-8857: `vlie check -f gitlab` emits a GitLab Code Quality JSON array.
#[test]
fn check_format_gitlab_emits_code_quality_json_array() {
    let tmp = configured_java_project();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "-f",
            "gitlab",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    let items: Vec<serde_json::Value> =
        serde_json::from_slice(&output.stdout).expect("stdout must be a JSON array");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["severity"], "major");
    assert_eq!(items[0]["location"]["path"], "Bad.java");
    assert_eq!(items[0]["location"]["lines"]["begin"], 1);
    assert!(items[0]["check_name"].is_string());
    assert!(items[0]["description"].is_string());
    assert_eq!(items[0]["fingerprint"].as_str().unwrap().len(), 16);
}

#[test]
fn check_rejects_an_unknown_format_value() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "bogus",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn check_config_flag_loads_an_explicit_vlie_toml_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();
    let config_path = tmp.path().join("custom-config.toml");
    std::fs::write(&config_path, "[project]\njava_version = 21\n").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--config",
            config_path.to_str().unwrap(),
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert!(output.status.success());
}

#[test]
fn check_halts_with_exit_2_on_malformed_vlie_toml() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();
    std::fs::write(tmp.path().join(".vlie.toml"), "this is not valid toml [[[").unwrap();

    let output = crate::vlie_command()
        .args(["check", "--all", "--project", tmp.path().to_str().unwrap()])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.starts_with("Error:"));
}

#[test]
fn check_halts_with_exit_2_on_a_newer_schema_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();
    std::fs::write(tmp.path().join(".vlie.toml"), "schema_version = 2\n").unwrap();

    let output = crate::vlie_command()
        .args(["check", "--all", "--project", tmp.path().to_str().unwrap()])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("schema_version 2"), "stderr: {stderr}");
}

#[test]
fn check_config_flag_reports_exit_2_for_a_missing_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Good.java"), "class Good {}").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--config",
            tmp.path().join("nope.toml").to_str().unwrap(),
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(2));
}

/// REQ-9952: `vlie lsp --settings-schema` prints the editor settings as a
/// JSON Schema document and exits 0, without waiting for a client.
#[test]
fn lsp_prints_its_settings_schema_and_exits() {
    let output = crate::vlie_command()
        .args(["lsp", "--settings-schema"])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("failed to run vlie binary");

    assert!(output.status.success(), "expected exit 0");
    let schema: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(schema["type"], "object");
    let properties = &schema["properties"];
    assert_eq!(properties["vlie.telemetry"]["type"], "boolean");
    assert_eq!(properties["vlie.inlayHints.types"]["default"], true);
    assert_eq!(
        properties["vlie.sync"]["enum"],
        serde_json::json!(["ask", "automatic"]),
        "{schema}"
    );
    assert_eq!(properties["vlie.formatOnSave"]["type"], "boolean");
    assert_eq!(properties["vlie.formatOnSave"]["default"], false);
}

/// REQ-8861, REQ-3203, REQ-8202, REQ-8216: `vlie fmt` recursively discovers
/// and formats Java and Kotlin files, respects `.gitignore`, supports
/// `--check`, `--diff`, and `--no-cache`, and returns exit codes 0 / 1 / 2.
#[test]
fn fmt_formats_recursively_respects_gitignore_and_supports_check_and_diff() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let sub = root.join("src");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(root.join(".gitignore"), "Ignored.java\n").unwrap();
    std::fs::write(sub.join("A.java"), "class A{int x=1+2;}\n").unwrap();
    std::fs::write(sub.join("B.kt"), "class B{val x=1+2}\n").unwrap();
    std::fs::write(sub.join("demo.kts"), "val x=1+2\nprintln(x)\n").unwrap();
    std::fs::write(sub.join("Ignored.java"), "class Ignored{int y=1;}\n").unwrap();

    // --check finds unformatted files and exits 1 without modifying disk.
    let check_unformatted = crate::vlie_command()
        .args(["fmt", "--check", "--no-cache", root.to_str().unwrap()])
        .output()
        .expect("failed to run vlie fmt --check");
    assert_eq!(check_unformatted.status.code(), Some(1));
    assert_eq!(
        std::fs::read_to_string(sub.join("A.java")).unwrap(),
        "class A{int x=1+2;}\n"
    );

    // --diff prints unified diffs without modifying files.
    let diff = crate::vlie_command()
        .args(["fmt", "--diff", root.to_str().unwrap()])
        .output()
        .expect("failed to run vlie fmt --diff");
    assert_eq!(diff.status.code(), Some(0));
    let diff_out = String::from_utf8_lossy(&diff.stdout);
    assert!(diff_out.contains("int x = 1 + 2;"), "{diff_out}");
    assert!(diff_out.contains("val x = 1 + 2"), "{diff_out}");
    assert!(!diff_out.contains("Ignored.java"), "{diff_out}");

    // Default mode formats files in place and leaves ignored files untouched.
    let write = crate::vlie_command()
        .args(["fmt", root.to_str().unwrap()])
        .output()
        .expect("failed to run vlie fmt");
    assert_eq!(write.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(sub.join("A.java")).unwrap(),
        "class A {\n    int x = 1 + 2;\n}\n"
    );
    assert_eq!(
        std::fs::read_to_string(sub.join("B.kt")).unwrap(),
        "class B {\n    val x = 1 + 2\n}\n"
    );
    assert_eq!(
        std::fs::read_to_string(sub.join("Ignored.java")).unwrap(),
        "class Ignored{int y=1;}\n"
    );

    assert_eq!(
        std::fs::read_to_string(sub.join("demo.kts")).unwrap(),
        "val x = 1 + 2\nprintln(x)\n"
    );
    // Second --check run is clean and exits 0.
    let check_clean = crate::vlie_command()
        .args(["fmt", "--check", root.to_str().unwrap()])
        .output()
        .expect("failed to run vlie fmt --check");
    assert_eq!(check_clean.status.code(), Some(0));
}

/// REQ-6221, REQ-9930, REQ-9931: `vlie fmt --organize-imports` removes an
/// unused import and orders and deduplicates the rest, in Java and Kotlin
/// files. `--check` exits 1 and `--diff` shows the change,
/// and a second run changes nothing.
#[test]
fn fmt_organize_imports_organizes_then_formats_java_and_kotlin() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let write = |name: &str, text: &str| {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    };
    for name in ["Alpha", "Beta", "Dead"] {
        write(
            &format!("p/{name}.java"),
            &format!("package p;\n\npublic class {name} {{}}\n"),
        );
    }
    write("a/A.kt", "package a\n\nclass A\n");
    write("b/B.kt", "package b\n\nclass B\n");
    write("c/Dead.kt", "package c\n\nclass Gone\n");
    let java = write(
        "q/User.java",
        "package q;\n\nimport p.Beta;\nimport p.Dead;\nimport p.Alpha;\n\nclass User {\n    Alpha a;\n    Beta b;\n}\n",
    );
    let kotlin = write(
        "k/Use.kt",
        "package k\n\nimport b.B\nimport c.Gone\nimport a.A\nimport b.B\n\nclass Use(val a: A, val b: B)\n",
    );
    let run = |args: &[&str]| {
        crate::vlie_command()
            .arg("fmt")
            .args(args)
            .arg(root)
            .output()
            .expect("failed to run vlie fmt")
    };

    let plain = run(&["--check"]);
    assert_eq!(plain.status.code(), Some(0), "{plain:?}");
    let check = run(&["--check", "--organize-imports"]);
    assert_eq!(check.status.code(), Some(1), "{check:?}");
    let diff = run(&["--diff", "--organize-imports"]);
    let diff = String::from_utf8_lossy(&diff.stdout);
    assert!(diff.contains("-import p.Dead;"), "{diff}");
    assert!(
        diff.contains("User.java") && diff.contains("Use.kt"),
        "{diff}"
    );
    assert!(std::fs::read_to_string(&java).unwrap().contains("p.Dead"));

    let organized = run(&["--organize-imports"]);
    assert_eq!(organized.status.code(), Some(0), "{organized:?}");
    assert_eq!(
        std::fs::read_to_string(&java).unwrap(),
        "package q;\n\nimport p.Alpha;\nimport p.Beta;\n\nclass User {\n    Alpha a;\n    Beta b;\n}\n"
    );
    assert_eq!(
        std::fs::read_to_string(&kotlin).unwrap(),
        "package k\n\nimport a.A\nimport b.B\n\nclass Use(val a: A, val b: B)\n"
    );

    let again = run(&["--check", "--organize-imports"]);
    assert_eq!(again.status.code(), Some(0), "{again:?}");
}

/// REQ-3313, REQ-9931: `vlie fmt --organize-imports` adds a missing import
/// and applies the configured on-demand thresholds.
#[test]
fn fmt_organize_imports_applies_the_on_demand_thresholds() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_imported_classes(root);
    write_source(
        root,
        ".vlie.toml",
        "[format.java]\non_demand_threshold = 2\n",
    );
    let user = write_source(
        root,
        "q/User.java",
        "package q;\n\nimport p.Alpha;\n\nclass User {\n    Alpha a;\n    Beta b;\n}\n",
    );
    let out = run_fmt(root, &["--organize-imports"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(&user).unwrap(),
        "package q;\n\nimport p.*;\n\nclass User {\n    Alpha a;\n    Beta b;\n}\n"
    );
}

/// Writes `text` to `root/name`, creating its directories.
fn write_source(root: &std::path::Path, name: &str, text: &str) -> std::path::PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// Runs `vlie fmt <args> <root>`.
fn run_fmt(root: &std::path::Path, args: &[&str]) -> std::process::Output {
    crate::vlie_command()
        .arg("fmt")
        .args(args)
        .arg(root)
        .output()
        .expect("failed to run vlie fmt")
}

/// The project-local classes the organize fixtures import.
fn write_imported_classes(root: &std::path::Path) {
    for name in ["Alpha", "Beta", "Dead"] {
        write_source(
            root,
            &format!("p/{name}.java"),
            &format!("package p;\n\npublic class {name} {{}}\n"),
        );
    }
}

/// REQ-6221, REQ-9931: a file that doesn't parse keeps its import block,
/// whether the error is in a method body, a string literal or Kotlin.
#[test]
fn fmt_organize_imports_skips_files_that_do_not_parse() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_imported_classes(root);
    let body = "package q;\n\nimport p.Beta;\nimport p.Dead;\nimport p.Alpha;\n\nclass Body {\n    Alpha a;\n    Beta b;\n    void f() {\n        int x = (;\n    }\n}\n";
    let literal = "package q;\n\nimport p.Beta;\nimport p.Dead;\nimport p.Alpha;\n\nclass Lit {\n    Alpha a;\n    Beta b;\n    String s = \"open;\n}\n";
    let kotlin = "package k\n\nimport b.B\nimport a.A\n\nclass Use {\n    fun f() {\n        val x = (\n    }\n}\n";
    let files = [
        write_source(root, "q/Body.java", body),
        write_source(root, "q/Lit.java", literal),
        write_source(root, "k/Use.kt", kotlin),
    ];
    let out = run_fmt(root, &["--organize-imports"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    for (file, text) in files.iter().zip([body, literal, kotlin]) {
        let after = std::fs::read_to_string(file).unwrap();
        fn imports(t: &str) -> Vec<&str> {
            t.lines().filter(|l| l.starts_with("import")).collect()
        }
        assert_eq!(imports(&after), imports(text), "{}", file.display());
    }
}

/// REQ-6221, REQ-9931: a file with an unresolved name keeps its unused
/// imports, however the name is used, in a directory with no build file.
#[test]
fn fmt_organize_imports_keeps_the_imports_of_files_with_unresolved_names() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_imported_classes(root);
    let cases = [
        ("Type", "Alpha a;\n    Missing m;"),
        ("Method", "Alpha a;\n    void f() { missing(); }"),
        ("Field", "Alpha a;\n    int f() { return this.missing; }"),
        ("Name", "Alpha a;\n    int f() { return missing; }"),
    ];
    let mut files = Vec::new();
    for (name, body) in cases {
        let text = format!(
            "package q;\n\nimport p.Dead;\nimport p.Alpha;\n\nclass {name} {{\n    {body}\n}}\n"
        );
        files.push(write_source(root, &format!("q/{name}.java"), &text));
    }
    let out = run_fmt(root, &["--organize-imports"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    for file in files {
        let after = std::fs::read_to_string(&file).unwrap();
        assert!(
            after.contains("import p.Alpha;\nimport p.Dead;\n"),
            "{}: {after}",
            file.display()
        );
    }
}

/// REQ-6221, REQ-9931: a selected file the workspace scan leaves out, an
/// identical copy of another and one under a resources directory, is
/// organized too, and a second run changes nothing.
#[test]
fn fmt_organize_imports_organizes_copies_and_resources() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_imported_classes(root);
    let text = "package q;\n\nimport p.Beta;\nimport p.Dead;\nimport p.Alpha;\n\nclass Same {\n    Alpha a;\n    Beta b;\n}\n";
    let organized = "package q;\n\nimport p.Alpha;\nimport p.Beta;\n\nclass Same {\n    Alpha a;\n    Beta b;\n}\n";
    let files = [
        write_source(root, "one/Same.java", text),
        write_source(root, "two/Same.java", text),
        write_source(root, "src/main/resources/Same.java", text),
    ];
    let check = run_fmt(root, &["--check", "--organize-imports"]);
    assert_eq!(check.status.code(), Some(1), "{check:?}");
    let stderr = String::from_utf8_lossy(&check.stderr);
    for name in ["one/Same.java", "two/Same.java", "resources/Same.java"] {
        assert!(stderr.contains(name), "{name}: {stderr}");
    }
    let write = run_fmt(root, &["--organize-imports"]);
    assert_eq!(write.status.code(), Some(0), "{write:?}");
    for file in &files {
        assert_eq!(std::fs::read_to_string(file).unwrap(), organized);
    }
    let again = run_fmt(root, &["--check", "--organize-imports"]);
    assert_eq!(again.status.code(), Some(0), "{again:?}");
}

/// REQ-6221, REQ-9931: `[lint.rules]` turning J50001 off doesn't keep an
/// unused import, and `--stdin` can't organize.
#[test]
fn fmt_organize_imports_ignores_lint_rules_and_refuses_stdin() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_imported_classes(root);
    write_source(root, ".vlie.toml", "[lint.rules]\n\"J50001\" = \"off\"\n");
    let user = write_source(
        root,
        "q/User.java",
        "package q;\n\nimport p.Dead;\nimport p.Alpha;\n\nclass User {\n    Alpha a;\n}\n",
    );
    let out = run_fmt(root, &["--organize-imports"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        std::fs::read_to_string(&user).unwrap(),
        "package q;\n\nimport p.Alpha;\n\nclass User {\n    Alpha a;\n}\n"
    );
    let stdin = crate::vlie_command()
        .args(["fmt", "--stdin", "--language", "java", "--organize-imports"])
        .output()
        .expect("failed to run vlie fmt --stdin");
    assert_eq!(stdin.status.code(), Some(2), "{stdin:?}");
}

/// REQ-8851, REQ-3203: `vlie fmt --stdin --language <lang>` formats stdin to
/// stdout and exits 2 on invalid arguments or missing language.
#[test]
fn fmt_stdin_formats_java_and_kotlin_and_exits_2_on_usage_error() {
    use std::io::Write as _;
    use std::process::Stdio;

    let mut child = crate::vlie_command()
        .args(["fmt", "--stdin", "--language", "java"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn vlie fmt --stdin");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"class S{int a=1;}\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "class S {\n    int a = 1;\n}\n"
    );

    let missing_lang = crate::vlie_command()
        .args(["fmt", "--stdin"])
        .stdin(Stdio::null())
        .output()
        .expect("failed to run vlie fmt --stdin");
    assert_eq!(missing_lang.status.code(), Some(2));

    let missing_path = crate::vlie_command()
        .args(["fmt", "/nonexistent/path/DoesNotExist.java"])
        .output()
        .expect("failed to run vlie fmt on missing path");
    assert_eq!(missing_path.status.code(), Some(2));
}

/// REQ-8854: `vlie fmt --changed-since <REF>` formats only files changed since
/// `git merge-base HEAD <REF>`.
#[test]
fn fmt_changed_since_only_formats_files_changed_since_ref() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .expect("git must be installed");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    };

    git(&["init", "-b", "main"]);
    std::fs::write(root.join("Old.java"), "class Old{int a=1;}\n").unwrap();
    git(&["add", "Old.java"]);
    git(&["commit", "--no-gpg-sign", "-m", "initial"]);

    git(&["checkout", "-b", "feature"]);
    std::fs::write(root.join("Été.java"), "class Été{int x=1;}\n").unwrap();
    git(&["add", "Été.java"]);
    std::fs::write(root.join("New.kt"), "class New{val b=2}\n").unwrap();
    git(&["add", "New.kt"]);
    git(&["commit", "--no-gpg-sign", "-m", "add kotlin"]);
    std::fs::write(root.join("Old.java"), "class Old{int a=3;}\n").unwrap();

    std::fs::write(root.join(".vlie.toml"), "# uncommitted format settings\n").unwrap();
    std::fs::write(
        root.join("build.gradle.kts"),
        "// uncommitted build settings\n",
    )
    .unwrap();

    let config = tempfile::TempDir::new().unwrap();
    let untrusted = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config.path())
        .args(["fmt", "--changed-since", "main", root.to_str().unwrap()])
        .output()
        .expect("failed to run vlie fmt --changed-since");
    assert_eq!(untrusted.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&untrusted.stderr).contains("workspace is not trusted"));
    vlie_sync_dispatch::trust_workspace_in(root, Some(&config.path().join("vlie"))).unwrap();
    let out = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config.path())
        .args(["fmt", "--changed-since", "main", root.to_str().unwrap()])
        .output()
        .expect("failed to run vlie fmt --changed-since");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(root.join("Old.java")).unwrap(),
        "class Old{int a=3;}\n",
        "working-tree-only change must not be touched"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("New.kt")).unwrap(),
        "class New {\n    val b = 2\n}\n",
        "changed file must be formatted"
    );

    assert_eq!(
        std::fs::read_to_string(root.join("Été.java")).unwrap(),
        "class Été {\n    int x = 1;\n}\n"
    );
    let bad_ref = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config.path())
        .args([
            "fmt",
            "--changed-since",
            "no-such-ref",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie fmt --changed-since");
    assert_eq!(bad_ref.status.code(), Some(2));
}

/// REQ-3214: `vlie check --format compact` emits one 1-indexed line per
/// diagnostic with no ANSI sequences.
#[test]
fn check_format_compact_emits_one_indexed_plain_lines() {
    let tmp = configured_java_project();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "compact",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains('\x1b'),
        "compact must emit no ANSI: {stdout}"
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "expected one compact diagnostic line: {stdout}"
    );
    assert!(
        lines[0].starts_with("Bad.java:1:") && lines[0].contains(": error: J"),
        "expected 1-indexed 8-field compact line, got: {}",
        lines[0]
    );
}

/// Global flags (`--format`, `--config`, `--quiet`, `--verbose`) work both
/// before and after the subcommand, and `--quiet` suppresses non-error stderr
/// while preserving stdout.
#[test]
fn global_flags_work_before_and_after_subcommand() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
    let config_path = tmp.path().join("custom.toml");
    std::fs::write(&config_path, "[project]\njava_version = 21\n").unwrap();

    let before = crate::vlie_command()
        .args([
            "--format",
            "json",
            "--config",
            config_path.to_str().unwrap(),
            "-q",
            "check",
            "--all",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");
    let after = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "json",
            "--config",
            config_path.to_str().unwrap(),
            "--quiet",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(before.status.code(), Some(1));
    assert_eq!(after.status.code(), Some(1));
    assert_eq!(before.stdout, after.stdout);
    let stdout = String::from_utf8_lossy(&before.stdout);
    let values: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).expect("valid NDJSON line on stdout"))
        .collect();
    assert!(
        values.iter().any(|v| v["file"] == "Bad.java"),
        "expected Bad.java diagnostic in NDJSON output: {stdout}"
    );
    assert!(
        before.stderr.is_empty(),
        "expected empty stderr under -q, got: {}",
        String::from_utf8_lossy(&before.stderr)
    );
    assert!(
        after.stderr.is_empty(),
        "expected empty stderr under --quiet, got: {}",
        String::from_utf8_lossy(&after.stderr)
    );

    // Global `--config` before the subcommand rejects a missing file with exit 2.
    let missing_cfg = crate::vlie_command()
        .args([
            "--config",
            tmp.path().join("nope.toml").to_str().unwrap(),
            "check",
            "--all",
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");
    assert_eq!(missing_cfg.status.code(), Some(2));

    // `--quiet` conflicts with `--verbose` and exits 2, both at the same
    // command level and when split across a subcommand in either order
    // (SPC-0750, REQ-0731).
    let dir = tmp.path().to_str().unwrap();
    for args in [
        vec!["-q", "-v", "check", dir],
        vec!["check", "-q", "-v", dir],
        vec!["-q", "version", "-v"],
        vec!["-v", "version", "-q"],
        vec!["-q", "check", "-v", dir],
        vec!["-v", "check", "-q", dir],
        vec!["-q", "sync", "-v"],
        vec!["-v", "sync", "-q"],
    ] {
        let conflict = crate::vlie_command()
            .args(&args)
            .output()
            .expect("failed to run vlie binary");
        let stdout = String::from_utf8_lossy(&conflict.stdout);
        let stderr = String::from_utf8_lossy(&conflict.stderr);
        assert_eq!(
            conflict.status.code(),
            Some(2),
            "args {args:?} must exit 2 on -q/-v conflict; stdout={stdout:?}, stderr={stderr:?}"
        );
        assert!(
            stdout.is_empty(),
            "args {args:?} must write nothing to stdout; got {stdout:?}"
        );
        assert!(
            stderr.contains("--quiet") && stderr.contains("--verbose"),
            "args {args:?} must explain the --quiet/--verbose conflict on stderr; got {stderr:?}"
        );
    }
}

/// `vlie check --output <FILE>` writes formatted diagnostics to `<FILE>` with
/// empty stdout, and exits 2 with `Error:` on stderr if the path cannot be
/// written.
#[test]
fn check_output_flag_writes_file_and_exits_2_on_unwritable_path() {
    let tmp = configured_java_project();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
    let report_path = tmp.path().join("report.compact");
    std::fs::write(&report_path, "previous report").unwrap();
    let previous = tmp.path().join("previous.compact");
    std::fs::hard_link(&report_path, &previous).unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--format",
            "compact",
            "--output",
            report_path.to_str().unwrap(),
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(1));
    assert!(
        output.stdout.is_empty(),
        "stdout must be empty when --output is used"
    );
    let written = std::fs::read_to_string(&report_path).expect("report file must exist");
    assert_eq!(
        std::fs::read_to_string(&previous).unwrap(),
        "previous report",
        "replacement leaves the previous report intact"
    );
    assert!(
        written.starts_with("Bad.java:1:") && !written.contains('\x1b'),
        "unexpected report contents: {written}"
    );

    let bad_path = tmp.path().join("missing-dir/report.compact");
    let failed = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--output",
            bad_path.to_str().unwrap(),
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(failed.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(
        stderr.contains("Error:"),
        "expected Error: on stderr: {stderr}"
    );
}

/// `vlie check --watch --output <unwritable>` fails on the initial pass before
/// entering the watch loop and exits 2 with `Error:` on stderr.
#[test]
fn check_watch_exits_2_when_output_path_is_unwritable() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
    let bad_path = tmp.path().join("missing-dir/watch.compact");

    let output = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--watch",
            "--format",
            "compact",
            "--output",
            bad_path.to_str().unwrap(),
            "--project",
            tmp.path().to_str().unwrap(),
        ])
        .output()
        .expect("failed to run vlie binary");

    assert_eq!(output.status.code(), Some(2));
    assert!(
        output.stdout.is_empty(),
        "stdout must be empty when --watch --output fails"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Error:"),
        "expected Error: on stderr: {stderr}"
    );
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

/// `--fail-on` has no meaning in a watch, so clap rejects the combination.
#[test]
fn check_watch_rejects_fail_on() {
    let tmp = tempfile::TempDir::new().unwrap();
    let output = crate::vlie_command()
        .args(["check", "--watch", "--fail-on", "warning", "--project"])
        .arg(tmp.path())
        .output()
        .expect("failed to run vlie binary");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--fail-on"), "{stderr}");
}

/// `vlie version --json` and `vlie --format json version` emit valid JSON with
/// `name` and `version`, while bare `vlie version` stays one line (`REQ-9962`).
#[test]
fn version_json_emits_machine_readable_version() {
    for args in [
        &["version", "--json"][..],
        &["--format", "json", "version"],
        &["version", "--format", "json"],
    ] {
        let output = crate::vlie_command()
            .args(args)
            .output()
            .expect("failed to run vlie binary");

        assert!(output.status.success(), "{args:?} exits 0");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("valid JSON version payload");
        assert_eq!(value["name"], "vlie", "{args:?}");
        assert_eq!(value["version"], env!("CARGO_PKG_VERSION"), "{args:?}");
    }
}

/// REQ-0721: `vlie --help` must print at most 1,200 characters.
#[test]
fn top_level_help_fits_within_1200_characters() {
    let output = crate::vlie_command()
        .arg("--help")
        .output()
        .expect("failed to run vlie binary");

    assert!(output.status.success(), "--help exits 0");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.chars().count() <= 1200,
        "vlie --help is {} chars (max 1200):\n{stdout}",
        stdout.chars().count()
    );
    let global_options = stdout
        .split_once("Global options:")
        .expect("global options")
        .1;
    let columns: Vec<_> = [
        "--log-format",
        "--color",
        "-v,",
        "--daemon-addr",
        "--token-file",
        "-V,",
    ]
    .into_iter()
    .map(|option| {
        global_options
            .lines()
            .find_map(|line| line.find(option))
            .expect("option")
    })
    .collect();
    assert!(
        columns.iter().all(|&column| column == columns[0]),
        "{stdout}"
    );
}

/// Runs `vlie` with a closed stdin and piped output, so a prompt would fail
/// the run rather than wait.
fn run_piped(args: &[&str], envs: &[(&str, &str)]) -> std::process::Output {
    let mut cmd = crate::vlie_command();
    cmd.args(args)
        .env("VLIE_STORE", "0")
        .stdin(std::process::Stdio::null());
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.output().expect("failed to run vlie binary")
}

/// REQ-0736: piped `check`, `fmt`, `trust`, help, and usage errors carry no
/// escape sequence on either stream, even when the environment asks clap for
/// color. A relayed `sync` failure is covered in `trust_cli`.
#[test]
fn piped_commands_write_no_escape_sequences() {
    let tmp = tempfile::tempdir().unwrap();
    let xdg = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
    let dir = tmp.path().to_str().unwrap();
    let xdg = xdg.path().to_str().unwrap();
    let envs = [("XDG_CONFIG_HOME", xdg), ("CLICOLOR_FORCE", "1")];
    for args in [
        vec!["check", "--all", "--project", dir],
        vec!["fmt", "--check", dir],
        vec!["trust"],
        vec!["--help"],
        vec!["check", "--help"],
        vec!["check", "--bogus"],
    ] {
        let output = run_piped(&args, &envs);
        for stream in [&output.stdout, &output.stderr] {
            assert!(
                !stream.contains(&0x1b),
                "{args:?} wrote an escape sequence: {}",
                String::from_utf8_lossy(stream)
            );
        }
    }
}

/// REQ-0736: `--color always` forces color on piped output, including help,
/// while usage errors stay plain text, and an unset or `never` choice keeps it off.
#[test]
fn color_flag_and_no_color_control_piped_check_output() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
    let dir = tmp.path().to_str().unwrap();
    let escapes =
        |args: &[&str], envs: &[(&str, &str)]| run_piped(args, envs).stdout.contains(&0x1b);
    assert!(escapes(
        &["check", "--all", "--color", "always", "--project", dir],
        &[]
    ));
    assert!(escapes(
        &["check", "--all", "--project", dir, "--color=always"],
        &[("NO_COLOR", "1")]
    ));
    assert!(!escapes(
        &["check", "--all", "--color", "never", "--project", dir],
        &[]
    ));
    assert!(!escapes(&["check", "--all", "--project", dir], &[]));

    let help = |args: &[&str], envs: &[(&str, &str)]| {
        let out = run_piped(args, envs);
        out.stdout.contains(&0x1b) || out.stderr.contains(&0x1b)
    };
    assert!(help(&["--color", "always", "--help"], &[]));
    assert!(!help(&["check", "--color=always", "--bogus"], &[]));
    assert!(!help(
        &["--color", "never", "--help"],
        &[("CLICOLOR_FORCE", "1")]
    ));
    assert!(!help(
        &["check", "--color=never", "--bogus"],
        &[("CLICOLOR_FORCE", "1")]
    ));
}

/// REQ-0736: `--output` stays plain under `auto` and carries color only when
/// `--color always` asks for it.
#[test]
fn check_output_file_is_colored_only_on_request() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
    let dir = tmp.path().to_str().unwrap();
    let out = tmp.path().join("report.txt");
    let report = |extra: &[&str]| {
        let mut args = vec![
            "check",
            "--all",
            "--project",
            dir,
            "--output",
            out.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        run_piped(&args, &[]);
        std::fs::read(&out).expect("report written")
    };
    assert!(!report(&[]).contains(&0x1b));
    assert!(report(&["--color", "always"]).contains(&0x1b));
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

/// REQ-3216: two runs over one project produce byte-identical output in every
/// format.
#[test]
fn check_two_runs_are_byte_identical_across_all_formats() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("B.java"), "class B {").unwrap();
    std::fs::write(
        tmp.path().join("A.java"),
        "class A {\n  int x = \"nope\";\n}\n",
    )
    .unwrap();

    for fmt in ["text", "compact", "json", "sarif", "agent"] {
        let run1 = crate::vlie_command()
            .args([
                "check",
                "--all",
                "--format",
                fmt,
                "--project",
                tmp.path().to_str().unwrap(),
            ])
            .env("VLIE_STORE", "0")
            .output()
            .expect("failed to run vlie binary");
        let run2 = crate::vlie_command()
            .args([
                "check",
                "--all",
                "--format",
                fmt,
                "--project",
                tmp.path().to_str().unwrap(),
            ])
            .env("VLIE_STORE", "0")
            .output()
            .expect("failed to run vlie binary");

        assert_eq!(run1.status.code(), Some(1), "format {fmt}");
        assert_eq!(run2.status.code(), Some(1), "format {fmt}");
        assert!(
            !run1.stdout.is_empty(),
            "format {fmt} must emit diagnostics"
        );
        assert_eq!(
            run1.stdout, run2.stdout,
            "format {fmt} must be byte-identical across runs"
        );
    }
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

#[test]
fn stored_and_uncached_checks_agree_across_an_edit() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let a = root.path().join("A.java");
    let kotlin = root.path().join("C.kt");
    std::fs::write(&a, "class A {").unwrap();
    std::fs::write(root.path().join("B.java"), "class B {}").unwrap();
    std::fs::write(&kotlin, "class C {").unwrap();
    let check = |enabled: bool| {
        let out = crate::vlie_command()
            .args(["check", "--all", "--project"])
            .arg(root.path())
            .args(["--format", "json"])
            .env("VLIE_STORE", if enabled { "1" } else { "0" })
            .env("XDG_CACHE_HOME", cache.path())
            .output()
            .unwrap();
        assert!(
            matches!(out.status.code(), Some(0 | 1)),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.code(), out.stdout)
    };
    let cold = check(false);
    assert_eq!(cold.0, Some(1));
    assert!(!cold.1.is_empty());
    assert_eq!(check(true), cold);
    let store = only_workspace_store(cache.path());
    let format = format!("format-{}", vlie_store::STORE_FORMAT_VERSION);
    assert!(store.join(format).join("data.mdb").is_file());
    assert!(!root.path().join(".vlie/cache/index").exists());
    assert_eq!(check(true), cold);
    std::fs::write(&a, "class A extends B {}").unwrap();
    std::fs::write(&kotlin, "class C").unwrap();
    let edited = check(false);
    assert_eq!(edited.0, Some(0));
    assert_eq!(check(true), edited);
    assert_eq!(check(true), edited);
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

/// Lays out a mixed Java/Kotlin project whose `.vlie.toml` sets a different
/// indentation per language and whose `.editorconfig` sets properties for
/// both, as `fmt_applies_language_tables_and_editorconfig_per_file` and the
/// format error test read it.
fn write_mixed_format_project(root: &std::path::Path) {
    let src = root.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[format.java]\nindent_width = 2\n\n[format.kotlin]\nindent_width = 3\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".editorconfig"),
        "root = true\n\n[*]\nindent_size = 8\nmax_line_length = 60\n\n[*.kts]\nindent_size = 5\n",
    )
    .unwrap();
    std::fs::write(
        src.join("A.java"),
        "class A{ // keep\nvoid f(){int x=1; /* inline */}}\n",
    )
    .unwrap();
    std::fs::write(
        src.join("B.kt"),
        "class B{ // keep\nfun f(){val x=1 /* inline */}}\n",
    )
    .unwrap();
    std::fs::write(src.join("build.kts"), "fun f(){println(1) // keep\n}\n").unwrap();
    // Wraps at the 60 columns `.editorconfig` sets and `.vlie.toml` leaves open.
    std::fs::write(
        src.join("W.java"),
        "class W{void f(){call(alphaaaaaaaa,betaaaaaaaaa,gammaaaaaaaa,deltaaaaaaaaa);}}\n",
    )
    .unwrap();
}

/// REQ-8872, REQ-3308: `vlie fmt` resolves settings per file. Each
/// language table overrides indentation independently, `.kts` scripts follow
/// the Kotlin table, `.vlie.toml` beats `.editorconfig`, `.editorconfig`
/// supplies what `.vlie.toml` leaves unset, comments survive, and a second
/// run changes nothing.
#[test]
fn fmt_applies_language_tables_and_editorconfig_per_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_mixed_format_project(root);

    let run = |flag: &str| {
        crate::vlie_command()
            .args(["fmt", flag, root.to_str().unwrap()])
            .output()
            .expect("failed to run vlie fmt")
    };
    let formatted = crate::vlie_command()
        .args(["fmt", root.to_str().unwrap()])
        .output()
        .expect("failed to run vlie fmt");
    assert_eq!(formatted.status.code(), Some(0));
    let read = |name: &str| std::fs::read_to_string(root.join("src").join(name)).unwrap();

    let java = read("A.java");
    assert!(java.contains("\n  void f() {\n    int x = 1;"), "{java}");
    assert!(java.contains("class A { // keep"), "{java}");
    assert!(java.contains("/* inline */"), "{java}");
    let kotlin = read("B.kt");
    assert!(
        kotlin.contains("\n   fun f() {\n      val x = 1"),
        "{kotlin}"
    );
    assert!(
        kotlin.contains("// keep") && kotlin.contains("/* inline */"),
        "{kotlin}"
    );
    let script = read("build.kts");
    assert!(script.contains("{\n   println(1)"), "{script}");
    assert!(script.contains("// keep"), "{script}");
    assert_eq!(
        read("W.java"),
        "class W {\n  void f() {\n    call(\n      alphaaaaaaaa,\n      betaaaaaaaaa,\n      gammaaaaaaaa,\n      deltaaaaaaaaa\n    );\n  }\n}\n"
    );

    assert_eq!(run("--check").status.code(), Some(0), "second run is clean");
}

/// REQ-8872: a language table holding `use_editorconfig`, or an invalid
/// value, makes `vlie fmt` exit `2` and name the key; without `.vlie.toml`
/// the defaults apply (four spaces).
#[test]
fn fmt_reports_invalid_format_settings_and_falls_back_to_defaults() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("A.java"), "class A{int x;}\n").unwrap();

    std::fs::write(
        root.join(".vlie.toml"),
        "[format.kotlin]\nuse_editorconfig = false\n",
    )
    .unwrap();
    let rejected = crate::vlie_command()
        .args(["fmt", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(rejected.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("[format.kotlin].use_editorconfig"),
        "{stderr}"
    );

    std::fs::write(root.join(".vlie.toml"), "[format]\nindent_width = 99\n").unwrap();
    let invalid = crate::vlie_command()
        .args(["fmt", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("[format].indent_width"));
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        "class A{int x;}\n"
    );

    std::fs::write(root.join(".vlie.toml"), "[format\n").unwrap();
    let malformed = crate::vlie_command()
        .args(["fmt", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(malformed.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&malformed.stderr);
    assert_eq!(stderr.matches("TOML parse error").count(), 1, "{stderr}");

    std::fs::remove_file(root.join(".vlie.toml")).unwrap();
    let defaults = crate::vlie_command()
        .args(["fmt", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(defaults.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        "class A {\n    int x;\n}\n"
    );
}

fn vlie_fmt(dir: &std::path::Path, args: &[&str], stdin: Option<&str>) -> std::process::Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = crate::vlie_command()
        .arg("fmt")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to spawn vlie fmt");
    let mut input = child.stdin.take().unwrap();
    if let Some(text) = stdin {
        input.write_all(text.as_bytes()).unwrap();
    }
    drop(input);
    child.wait_with_output().unwrap()
}

/// REQ-3316: a workspace daemon table warns once for both language files,
/// without changing their formatting settings.
#[test]
fn fmt_warns_on_workspace_daemon_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(
        root.join(".vlie.toml"),
        "[daemon]\nenabled = false\n[format]\nindent_width = 2\n",
    )
    .unwrap();
    std::fs::write(root.join("A.java"), "class A{int x;}\n").unwrap();
    std::fs::write(root.join("B.kt"), "class B{val x=1}\n").unwrap();
    let out = vlie_fmt(root, &["."], None);
    assert!(out.status.success(), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr
            .matches("[daemon] in workspace configuration")
            .count(),
        1,
        "{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        "class A {\n  int x;\n}\n"
    );
    let stdin = vlie_fmt(
        root,
        &["--stdin", "--language", "kotlin"],
        Some("class B{val x=1}\n"),
    );
    assert!(stdin.status.success(), "{stdin:?}");
    assert!(String::from_utf8_lossy(&stdin.stderr).contains("[daemon] in workspace configuration"));
    assert_eq!(
        String::from_utf8(stdin.stdout).unwrap(),
        "class B {\n  val x = 1\n}\n"
    );
}

/// REQ-8872: each file takes the settings of its nearest `.vlie.toml`, so a
/// nested project differs from its parent. The language-server test
/// `formatting_resolves_the_nearest_config_per_file` formats the same layout.
#[test]
fn fmt_resolves_the_nearest_config_per_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("pkg")).unwrap();
    std::fs::write(root.join(".vlie.toml"), "[format]\nindent_width = 3\n").unwrap();
    std::fs::write(root.join("pkg/.vlie.toml"), "[format]\nindent_width = 2\n").unwrap();
    let source = "class A{void f(){int x=1;}}\n";
    std::fs::write(root.join("A.java"), source).unwrap();
    std::fs::write(root.join("pkg/B.java"), source).unwrap();
    assert_eq!(vlie_fmt(root, &["."], None).status.code(), Some(0));
    let formatted =
        |pad: &str| format!("class A {{\n{pad}void f() {{\n{pad}{pad}int x = 1;\n{pad}}}\n}}\n");
    assert_eq!(
        std::fs::read_to_string(root.join("A.java")).unwrap(),
        formatted("   ")
    );
    assert_eq!(
        std::fs::read_to_string(root.join("pkg/B.java")).unwrap(),
        formatted("  ")
    );
}

/// REQ-8853: configuration discovery and explicit selection apply to check.
#[test]
fn configuration_discovery_check_precedence() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home");
    let user = home.join(".config/vlie");
    let root = tmp.path().join("project/src");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(user.join("config.toml"), "schema_version = 999\n").unwrap();
    let check = |extra: &[&str]| {
        crate::vlie_command()
            .env("HOME", &home)
            .env_remove("XDG_CONFIG_HOME")
            .current_dir(&root)
            .args(["check", "--all", "--project", "."])
            .args(extra)
            .output()
            .unwrap()
    };
    let failure = check(&[]);
    assert_eq!(failure.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&failure.stderr).contains("schema_version 999"));
    let ancestor = tmp.path().join("project/.vlie.toml");
    for (text, key) in [
        (
            "[compiler.java]\nargs = ['--release=21']",
            "compiler.java.args",
        ),
        (
            "[compiler.kotlin]\nprogressive = 'yes'",
            "compiler.kotlin.progressive",
        ),
        (
            "[compiler.java]\nargs = [\n  '-Werror',\n  1,\n]",
            "compiler.java.args",
        ),
        (
            "[compiler.kotlin]\nargs = [\n  '-Wextra',\n  1,\n]",
            "compiler.kotlin.args",
        ),
    ] {
        std::fs::write(&ancestor, text).unwrap();
        let failure = check(&[]);
        let stderr = String::from_utf8_lossy(&failure.stderr);
        assert_eq!(failure.status.code(), Some(2), "{text}: {stderr}");
        assert!(
            stderr.contains(&format!("invalid {key}:")),
            "{text}: {stderr}"
        );
    }
    std::fs::write(&ancestor, "[project]\njava_version = 21\n").unwrap();
    assert!(check(&[]).status.success());
    std::fs::write(&ancestor, "schema_version = 999\n").unwrap();
    let explicit = root.join("explicit.toml");
    std::fs::write(&explicit, "[project]\njava_version = 21\n").unwrap();
    assert!(check(&["--config", "explicit.toml"]).status.success());
    assert_eq!(check(&["--config", "missing.toml"]).status.code(), Some(2));
    std::fs::remove_file(ancestor).unwrap();
    std::fs::remove_file(user.join("config.toml")).unwrap();
    assert!(check(&[]).status.success());
}

/// REQ-8853: user defaults and an explicit file apply across languages,
/// project boundaries, and logical stdin paths.
#[test]
fn configuration_discovery_fmt_precedence() {
    use std::io::Write;
    use std::process::Stdio;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("project");
    let home = tmp.path().join("home");
    let xdg = tmp.path().join("xdg");
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::create_dir_all(home.join(".config/vlie")).unwrap();
    std::fs::create_dir_all(xdg.join("vlie")).unwrap();
    std::fs::write(
        home.join(".config/vlie/config.toml"),
        "[format]\nindent_width = 7\n",
    )
    .unwrap();
    std::fs::write(
        xdg.join("vlie/config.toml"),
        concat!(
            "[daemon]\nenabled = false\n",
            "[format]\nindent_width = 2\n",
            "[format.kotlin]\nindent_width = 6\n",
        ),
    )
    .unwrap();
    let java = root.join("A.java");
    let kotlin = root.join("nested/K.kt");
    let command = || {
        let mut cmd = crate::vlie_command();
        cmd.env("HOME", &home)
            .env("XDG_CONFIG_HOME", &xdg)
            .current_dir(&root)
            .arg("fmt");
        cmd
    };
    let format = |extra: &[&str], java_width: usize, kotlin_width: usize| {
        std::fs::write(&java, "class A{int x;}\n").unwrap();
        std::fs::write(&kotlin, "class K{val x=1}\n").unwrap();
        let output = command()
            .args(extra)
            .args(["A.java", "nested/K.kt"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert!(!stderr.contains("ignoring the user configuration"));
        assert!(!stderr.contains("[daemon] in workspace"));
        assert_eq!(
            std::fs::read_to_string(&java).unwrap(),
            format!("class A {{\n{}int x;\n}}\n", " ".repeat(java_width))
        );
        assert_eq!(
            std::fs::read_to_string(&kotlin).unwrap(),
            format!("class K {{\n{}val x = 1\n}}\n", " ".repeat(kotlin_width))
        );
    };
    format(&[], 2, 6);
    std::fs::write(
        root.join("nested/.vlie.toml"),
        "[format]\nindent_width = 3\n",
    )
    .unwrap();
    format(&[], 2, 3);
    std::fs::write(root.join("explicit.toml"), "[format]\nindent_width = 5\n").unwrap();
    format(&["--config", "explicit.toml"], 5, 5);
    let missing = command()
        .args(["--config", "missing.toml", "A.java"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    let mut child = command()
        .args([
            "--config",
            "explicit.toml",
            "--stdin",
            "--stdin-filepath",
            "nested/K.kt",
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
        .write_all(b"class K{val x=1}\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "class K {\n     val x = 1\n}\n"
    );
}

/// REQ-8872: a `..` operand names a file of the sibling project, so that
/// project's `.vlie.toml` (or, without one, its `.editorconfig`) applies and
/// the current directory's does not.
#[test]
fn fmt_resolves_settings_for_parent_directory_operands() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    for dir in ["proj", "other", "other2"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("proj/.vlie.toml"), "[format]\nindent_width = 2\n").unwrap();
    std::fs::write(root.join("proj/.editorconfig"), "[*]\nindent_size = 2\n").unwrap();
    std::fs::write(
        root.join("other2/.editorconfig"),
        "root = true\n[*]\nindent_size = 3\n",
    )
    .unwrap();
    let source = "class A{int x;}\n";
    std::fs::write(root.join("other/A.java"), source).unwrap();
    std::fs::write(root.join("other2/A.java"), source).unwrap();
    let out = vlie_fmt(
        &root.join("proj"),
        &["../other/A.java", "../other2/A.java"],
        None,
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(root.join("other/A.java")).unwrap(),
        "class A {\n    int x;\n}\n",
        "no config of its own: the defaults, not proj's two spaces"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("other2/A.java")).unwrap(),
        "class A {\n   int x;\n}\n",
        "the sibling's .editorconfig, not proj's"
    );
}

/// REQ-8872: standard input resolves `.vlie.toml` and `.editorconfig` from
/// the working directory, with the Kotlin table for `kotlin` and `kts`.
#[test]
fn fmt_stdin_uses_the_working_directory_settings() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(
        root.join(".vlie.toml"),
        "[format.java]\nindent_width = 2\n[format.kotlin]\nindent_width = 3\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".editorconfig"),
        "root = true\n[*]\nindent_size = 8\n",
    )
    .unwrap();
    let run = |language: &str, text: &str| {
        let out = vlie_fmt(root, &["--stdin", "--language", language], Some(text));
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(run("java", "class A{int x;}\n"), "class A {\n  int x;\n}\n");
    assert_eq!(
        run("kotlin", "class K{val x=1}\n"),
        "class K {\n   val x = 1\n}\n"
    );
    assert_eq!(
        run("kts", "fun f(){println(1)}\n"),
        "fun f() {\n   println(1)\n}\n"
    );
}

/// REQ-8872: `--stdin-filepath` resolves the settings of a path that does
/// not exist: a glob-matched `.editorconfig` section, and the nested
/// `.vlie.toml` of its directory, for Java and Kotlin.
#[test]
fn fmt_stdin_filepath_resolves_settings_for_the_logical_path() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("nested")).unwrap();
    std::fs::write(
        root.join(".editorconfig"),
        "root = true\n[*]\nindent_size = 4\n[gen/*.{java,kt}]\nindent_size = 8\n",
    )
    .unwrap();
    std::fs::write(
        root.join("nested/.vlie.toml"),
        "[format.java]\nindent_width = 2\n[format.kotlin]\nindent_width = 3\n",
    )
    .unwrap();
    let run = |args: &[&str], text: &str| {
        let out = vlie_fmt(root, args, Some(text));
        assert_eq!(
            out.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let java = "class A{int x;}\n";
    let kotlin = "class K{val x=1}\n";
    assert_eq!(
        run(&["--stdin", "--stdin-filepath", "gen/Missing.java"], java),
        "class A {\n        int x;\n}\n"
    );
    assert_eq!(
        run(&["--stdin", "--stdin-filepath", "gen/Missing.kt"], kotlin),
        "class K {\n        val x = 1\n}\n"
    );
    assert_eq!(
        run(
            &["--stdin", "--stdin-filepath", "nested/Missing.java"],
            java
        ),
        "class A {\n  int x;\n}\n"
    );
    assert_eq!(
        run(
            &["--stdin", "--stdin-filepath", "nested/Missing.kt"],
            kotlin
        ),
        "class K {\n   val x = 1\n}\n"
    );
    assert_eq!(
        run(&["--stdin", "--stdin-filepath", "Missing.java"], java),
        "class A {\n    int x;\n}\n"
    );

    let unknown = vlie_fmt(
        root,
        &["--stdin", "--stdin-filepath", "notes.txt"],
        Some(java),
    );
    assert_eq!(unknown.status.code(), Some(2));
    let without_stdin = vlie_fmt(root, &["--stdin-filepath", "A.java"], None);
    assert_eq!(without_stdin.status.code(), Some(2));
}

/// REQ-1128: `vlie sync` of a directory with no Maven or Gradle build exits
/// 2 with a message saying so, and writes no model.
#[test]
fn sync_without_a_build() {
    let tmp = tempfile::TempDir::new().unwrap();
    let config = tempfile::TempDir::new().unwrap();
    let output = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config.path())
        .args(["sync", "--trust", "--project-dir"])
        .arg(tmp.path())
        .output()
        .expect("failed to run vlie binary");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("no Maven, Gradle, or Bazel build found"),
        "{stderr}"
    );
    assert!(!tmp.path().join(".vlie/project.json").exists(), "{stderr}");
}

/// REQ-1113 and REQ-0678: conventional sources are checked with incomplete
/// classpaths until the first model is published for either supported tool.
#[cfg(unix)]
#[test]
fn check_unsynced_builds_hint_or_sync_according_to_trust() {
    use std::fs;

    for (tool, descriptor, wrapper) in [
        ("Maven", "pom.xml", "mvnw"),
        ("Gradle", "build.gradle", "gradlew"),
    ] {
        let config = tempfile::tempdir().unwrap();
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path();
        write_unsynced_build_sources(root);
        let dependency = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
        fs::copy(dependency, root.join("dependency.jar")).unwrap();
        let script = first_sync_test_wrapper(root, tool, descriptor);
        let wrapper = root.join(wrapper);
        vlie_test_support::write_executable(&wrapper, script).unwrap();

        let check = |args: &[&str]| {
            crate::vlie_command()
                .args(["check", "--all"])
                .args(args)
                .arg("--project")
                .arg(root)
                .env("XDG_CONFIG_HOME", config.path())
                .env("VLIE_STORE", "0")
                .output()
                .unwrap()
        };
        let assert_clean = |output: &std::process::Output| {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for code in ["J03001", "J03002", "J03006", "J11001", "J13008", "K03001"] {
                assert!(!stdout.contains(code), "{tool}: {stdout}");
            }
            assert!(
                output.status.success(),
                "{tool}: {stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };

        let hint = format!(
            "vlie: {tool} project has no synced model; run 'vlie sync --trust' \
             to resolve its dependencies"
        );
        let output = check(&[]);
        assert_clean(&output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("Analyzed 7 file(s)"), "{tool}: {stderr}");
        assert_eq!(
            stderr.lines().filter(|line| *line == hint).count(),
            1,
            "{stderr}"
        );

        let output = check(&["--format", "agent"]);
        assert_clean(&output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let record = stderr
            .lines()
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
            .find(|record| record["kind"] == "unsynced_build")
            .unwrap_or_else(|| panic!("{stderr}"));
        assert_eq!(record["schema_version"], 1);
        assert_eq!(record["build_tool"], tool);
        assert_eq!(record["message"], hint);
        assert!(!root.join(".vlie/sync.lock").exists());
        assert!(!root.join("runs.log").exists());

        vlie_sync_dispatch::trust_workspace_in(root, Some(&config.path().join("vlie"))).unwrap();
        let output = check(&["--no-sync"]);
        assert_clean(&output);
        assert!(!String::from_utf8_lossy(&output.stderr).contains(&hint));
        assert!(!root.join("runs.log").exists());

        let output = check(&[]);
        assert_clean(&output);
        let model = vlie_sync_dispatch::load_project_config(root)
            .unwrap()
            .unwrap();
        assert_eq!(
            model.build_system.as_deref(),
            Some(tool.to_lowercase().as_str())
        );
        assert!(model.build_files.is_some());
        assert!(root.join("runs.log").exists());
    }
}

/// REQ-1114: classpath gating preserves declarations needed to detect a
/// duplicate class within one unsynced module.
#[test]
fn check_reports_duplicate_classes_in_an_unsynced_module() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let sources = root.join("src/main/java/p");
    std::fs::create_dir_all(&sources).unwrap();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(sources.join("One.java"), "package p; class X {}").unwrap();
    std::fs::write(
        sources.join("Two.java"),
        "package p; class X { int field; }",
    )
    .unwrap();

    let output = crate::vlie_command()
        .args(["check", "--all", "--no-sync", "--project"])
        .arg(root)
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("J05001"), "{stdout}");
}

#[cfg(unix)]
fn write_unsynced_build_sources(root: &std::path::Path) {
    for (path, source) in [
        (
            "a/src/main/java/p/X.java",
            "package p; public class X { X() {} }",
        ),
        (
            "a/src/main/java/p/Y.java",
            "package p; public interface Y { void required(); }",
        ),
        (
            "a/src/main/java/p/ExampleA.java",
            "package p; class ExampleA { X local = new X(); }",
        ),
        (
            "b/src/main/java/p/X.java",
            "package p; public class X { X(String name) {} }",
        ),
        (
            "b/src/main/java/p/Y.java",
            "package p; public interface Y {}",
        ),
        (
            "b/src/main/java/p/Example.java",
            "package p;\n\
             import com.example.Dog;\n\
             import com.example.*;\n\
             import static com.example.Consts.I;\n\
             class Example implements Y {\n\
               Dog dog; Animal animal; X local = new X(\"b\"); int i = I;\n\
             }",
        ),
        (
            "b/src/main/kotlin/p/KotlinUse.kt",
            "package p\nimport com.example.Dog\nclass KotlinUse(val dog: Dog)\n",
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }
}

#[cfg(unix)]
fn first_sync_test_wrapper(root: &std::path::Path, tool: &str, descriptor: &str) -> String {
    use std::fs;

    if tool == "Maven" {
        fs::write(
            root.join(descriptor),
            "<project><modelVersion>4.0.0</modelVersion><groupId>fixture</groupId>\
             <artifactId>example</artifactId><version>1</version><packaging>pom</packaging>\
             <modules><module>a</module><module>b</module></modules></project>",
        )
        .unwrap();
        for module in ["a", "b"] {
            fs::write(
                root.join(module).join(descriptor),
                format!(
                    "<project><modelVersion>4.0.0</modelVersion><groupId>fixture</groupId>\
                     <artifactId>{module}</artifactId><version>1</version><dependencies>\
                     <dependency><groupId>fixture</groupId><artifactId>dependency</artifactId>\
                     <version>1</version></dependency></dependencies></project>"
                ),
            )
            .unwrap();
        }
        r#"#!/bin/sh
echo run >> runs.log
case "$*" in *dependency:list*)
  for dir in . a b; do
    mkdir -p "$dir/.vlie"
    printf '   fixture:dependency:jar:1:compile:%s/dependency.jar\n' \
      "$PWD" > "$dir/.vlie/dependencies.txt"
  done
;; esac
case "$1" in
  help:effective-pom)
    for arg in "$@"; do case "$arg" in -Doutput=*) out="${arg#-Doutput=}";; esac; done
    cat > "$out" <<EOF
<projects>
<project><groupId>fixture</groupId><artifactId>example</artifactId><version>1</version>
<packaging>pom</packaging><modules><module>a</module><module>b</module></modules>
<build><directory>$PWD/target</directory></build></project>
EOF
    for dir in a b; do
      cat >> "$out" <<EOF
<project><groupId>fixture</groupId><artifactId>$dir</artifactId><version>1</version>
<build><directory>$PWD/$dir/target</directory>
<sourceDirectory>$PWD/$dir/src/main/java</sourceDirectory></build>
<dependencies><dependency><groupId>fixture</groupId><artifactId>dependency</artifactId>
<version>1</version></dependency></dependencies></project>
EOF
    done
    echo '</projects>' >> "$out"
    ;;
esac
"#
        .to_owned()
    } else {
        fs::write(root.join(descriptor), "").unwrap();
        fs::write(root.join("settings.gradle"), "include 'a', 'b'").unwrap();
        for module in ["a", "b"] {
            fs::write(
                root.join(module).join(descriptor),
                "plugins { id 'java' }; dependencies { implementation files('../dependency.jar') }",
            )
            .unwrap();
        }
        let modules = ["a", "b"].map(|module| {
            let mut source_roots = vec![serde_json::json!({
                "path": format!("{module}/src/main/java"),
                "kind": "source",
                "language": "java",
            })];
            if module == "b" {
                source_roots.push(serde_json::json!({
                    "path": "b/src/main/kotlin", "kind": "source", "language": "kotlin",
                }));
            }
            serde_json::json!({
                "id": format!(":{module}"), "path": module,
                "source_roots": source_roots,
                "dependencies": [{
                    "id": "fixture:dependency:1", "group": "fixture", "artifact": "dependency",
                    "version": "1", "path": root.join("dependency.jar"), "scope": "compile",
                }]
            })
        });
        let model = serde_json::json!({
            "version": 2, "build_system": "gradle", "modules": modules,
        });
        format!(
            "#!/bin/sh\necho run >> runs.log\ncase \"$*\" in *vlieProjectModel*)\n\
             cat > .vlie/sync-output.json <<'EOF'\n{model}\nEOF\n;; esac\n"
        )
    }
}

fn run_git_smoke(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Vlie Test")
        .env("GIT_AUTHOR_EMAIL", "test@vlie.dev")
        .env("GIT_COMMITTER_NAME", "Vlie Test")
        .env("GIT_COMMITTER_EMAIL", "test@vlie.dev")
        .status()
        .expect("git should run");
    assert!(status.success(), "git {args:?} failed");
}

fn init_trusted_git_project(config_home: &Path, files: &[(&str, &str)]) -> tempfile::TempDir {
    let tmp = configured_java_project();
    let root = tmp.path();
    run_git_smoke(root, &["init", "-b", "main"]);
    std::fs::write(root.join(".gitignore"), ".vlie/\n").unwrap();
    for (rel, content) in files {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, content).unwrap();
    }
    run_git_smoke(root, &["add", "."]);
    run_git_smoke(root, &["commit", "-m", "initial"]);

    let trust = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home)
        .args(["trust", "--grant"])
        .arg(root)
        .output()
        .expect("grant trust");
    assert!(
        trust.status.success(),
        "trust failed: {}",
        String::from_utf8_lossy(&trust.stderr)
    );
    tmp
}

/// REQ-0734: a bare `vlie check` in a trusted git repository checks changed
/// files and their dependents, repeats deterministically, and checks only the
/// changed file when a block body alone changes.
#[test]
fn check_default_scope_checks_changed_files_and_dependents() {
    let config_home = tempfile::tempdir().unwrap();
    let repo = init_trusted_git_project(
        config_home.path(),
        &[
            (
                "Callee.java",
                "class Callee { int greet() { return 1; } }\n",
            ),
            (
                "Caller.java",
                "class Caller { int run(Callee c) { return c.greet(); } }\n",
            ),
            ("Unrelated.java", "class Unrelated { int bad = true; }\n"),
        ],
    );
    let root = repo.path();

    // Change a method signature so untouched Caller.java breaks.
    std::fs::write(
        root.join("Callee.java"),
        "class Callee { int greet(int x) { return x; } }\n",
    )
    .unwrap();

    let first = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--no-sync", "--format", "json"])
        .output()
        .expect("first bare check");
    assert_eq!(first.status.code(), Some(1));
    let first_stdout = String::from_utf8_lossy(&first.stdout);
    let first_stderr = String::from_utf8_lossy(&first.stderr);
    assert!(
        first_stdout.contains("Caller.java"),
        "caller error should be reported: {first_stdout}"
    );
    assert!(
        !first_stdout.contains("Unrelated.java"),
        "unrelated file must not be reported: {first_stdout}"
    );
    assert!(
        first_stderr.contains(
            "vlie: checked 1 changed file and 1 dependent; pass --all for the whole workspace"
        ),
        "stderr should include scope summary: {first_stderr}"
    );

    // A second run reports the exact same diagnostics.
    let second = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--no-sync", "--format", "json"])
        .output()
        .expect("second bare check");
    assert_eq!(second.status.code(), first.status.code());
    assert_eq!(second.stdout, first.stdout);

    // A block-body-only change reports only the changed file (0 dependents).
    std::fs::write(
        root.join("Callee.java"),
        "class Callee { int greet() { int bad = true; return 1; } }\n",
    )
    .unwrap();
    let body_only = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--no-sync", "--format", "json"])
        .output()
        .expect("body-only bare check");
    assert_eq!(body_only.status.code(), Some(1));
    let body_stdout = String::from_utf8_lossy(&body_only.stdout);
    let body_stderr = String::from_utf8_lossy(&body_only.stderr);
    assert!(body_stdout.contains("Callee.java"), "{body_stdout}");
    assert!(!body_stdout.contains("Caller.java"), "{body_stdout}");
    assert!(!body_stdout.contains("Unrelated.java"), "{body_stdout}");
    assert!(
        body_stderr.contains(
            "vlie: checked 1 changed file and 0 dependents; pass --all for the whole workspace"
        ),
        "stderr should report 0 dependents: {body_stderr}"
    );
}

/// REQ-0675: `vlie check --all` and `vlie check .` check the whole workspace
/// and report identical diagnostics.
#[test]
fn check_all_and_dot_report_same_whole_workspace_diagnostics() {
    let config_home = tempfile::tempdir().unwrap();
    let repo = init_trusted_git_project(
        config_home.path(),
        &[
            ("Good.java", "class Good {}\n"),
            ("Broken.java", "class Broken { int x = true; }\n"),
        ],
    );
    let root = repo.path();

    let all_out = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--all", "--no-sync", "--format", "json", "--quiet"])
        .output()
        .expect("check --all");
    let dot_out = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", ".", "--no-sync", "--format", "json", "--quiet"])
        .output()
        .expect("check .");

    assert_eq!(all_out.status.code(), Some(1));
    assert_eq!(dot_out.status.code(), Some(1));
    assert_eq!(all_out.stdout, dot_out.stdout);
    let stdout = String::from_utf8_lossy(&all_out.stdout);
    assert!(stdout.contains("Broken.java"), "{stdout}");
}

/// REQ-0734: a Kotlin `operator` function change, a non-git directory, and an
/// untrusted workspace each fall back to checking the whole workspace and print
/// the reason on stderr.
#[test]
fn check_whole_workspace_fallbacks_print_reason_on_stderr() {
    // 1. Directory with no git.
    let no_git = configured_java_project();
    std::fs::write(
        no_git.path().join("Bad.java"),
        "class Bad { int x = true; }\n",
    )
    .unwrap();
    let out = crate::vlie_command()
        .current_dir(no_git.path())
        .args(["check", "--no-sync", "--format", "json"])
        .output()
        .expect("check without git");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Bad.java"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("not in a git work tree"),
        "expected non-git fallback reason on stderr: {stderr}"
    );

    // 2. Untrusted git workspace.
    let empty_config = tempfile::tempdir().unwrap();
    let trusted_config = tempfile::tempdir().unwrap();
    let untrusted = init_trusted_git_project(
        trusted_config.path(),
        &[("Bad.java", "class Bad { int x = true; }\n")],
    );
    let out = crate::vlie_command()
        .current_dir(untrusted.path())
        .env("XDG_CONFIG_HOME", empty_config.path())
        .args(["check", "--no-sync", "--format", "json"])
        .output()
        .expect("check untrusted");
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("Bad.java"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("not trusted"),
        "expected untrusted fallback reason on stderr: {stderr}"
    );

    // 3. Change to a Kotlin `operator` function.
    let kt_tmp = tempfile::tempdir().unwrap();
    let kt_root = kt_tmp.path();
    let model = serde_json::json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".", "source_roots": [{"path": ".", "kind": "source", "language": "kotlin"}], "dependencies": []
    }]});
    std::fs::create_dir_all(kt_root.join(".vlie")).unwrap();
    std::fs::write(kt_root.join(".vlie/project.json"), model.to_string()).unwrap();
    run_git_smoke(kt_root, &["init", "-b", "main"]);
    std::fs::write(kt_root.join(".gitignore"), ".vlie/\n").unwrap();
    std::fs::write(
        kt_root.join("Op.kt"),
        "class Box { operator fun plus(x: Int): Int = x }\n",
    )
    .unwrap();
    std::fs::write(kt_root.join("Unrelated.kt"), "class Unrelated {\n").unwrap();
    run_git_smoke(kt_root, &["add", "."]);
    run_git_smoke(kt_root, &["commit", "-m", "initial"]);
    let trust = crate::vlie_command()
        .env("XDG_CONFIG_HOME", trusted_config.path())
        .args(["trust", "--grant"])
        .arg(kt_root)
        .output()
        .expect("trust kt repo");
    assert!(trust.status.success());

    std::fs::write(
        kt_root.join("Op.kt"),
        "class Box { operator fun plus(x: String): Int = 0 }\n",
    )
    .unwrap();
    let out = crate::vlie_command()
        .current_dir(kt_root)
        .env("XDG_CONFIG_HOME", trusted_config.path())
        .args(["check", "--no-sync", "--format", "json"])
        .output()
        .expect("check kotlin operator change");
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("Unrelated.kt"),
        "operator change must check whole workspace: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("operator"),
        "expected operator fallback reason on stderr: {stderr}"
    );
}

/// Every pair of `vlie check` scope options conflicts with exit code 2.
#[test]
fn check_scope_option_pairs_exit_2() {
    let pairs: &[&[&str]] = &[
        &["check", "--all", "."],
        &["check", "--changed-since", "main", "."],
        &["check", "--staged", "."],
        &["check", "--file", "A.java", "."],
        &["check", "--all", "--changed-since", "main"],
        &["check", "--all", "--staged"],
        &["check", "--all", "--file", "A.java"],
        &["check", "--changed-since", "main", "--staged"],
        &["check", "--changed-since", "main", "--file", "A.java"],
        &["check", "--staged", "--file", "A.java"],
        &["check", "--stdin", "--language", "java", "--all"],
        &[
            "check",
            "--stdin",
            "--language",
            "java",
            "--changed-since",
            "main",
        ],
        &["check", "--stdin", "--language", "java", "--staged"],
        &["check", "--stdin", "--language", "java", "."],
    ];
    for args in pairs {
        let output = crate::vlie_command()
            .args(*args)
            .output()
            .expect("failed to run vlie");
        assert_eq!(
            output.status.code(),
            Some(2),
            "expected exit 2 for {args:?}, got {:?}, stderr: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

/// REQ-3222, REQ-8854: `vlie check --changed-since main` checks only the files
/// changed between `git merge-base HEAD main` and `HEAD`, with no dependents.
#[test]
fn check_changed_since_checks_only_merge_base_changes() {
    let config_home = tempfile::tempdir().unwrap();
    let repo = init_trusted_git_project(
        config_home.path(),
        &[
            (
                "Callee.java",
                "class Callee { int greet() { return 1; } }\n",
            ),
            (
                "Caller.java",
                "class Caller { int run(Callee c) { return c.greet(); } }\n",
            ),
            ("Unrelated.java", "class Unrelated { int bad = true; }\n"),
        ],
    );
    let root = repo.path();

    run_git_smoke(root, &["checkout", "-b", "feature"]);
    std::fs::write(
        root.join("Callee.java"),
        "class Callee { int greet(int x) { int bad = true; return x; } }\n",
    )
    .unwrap();
    run_git_smoke(root, &["add", "Callee.java"]);
    run_git_smoke(root, &["commit", "-m", "change callee"]);

    let out = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args([
            "check",
            "--changed-since",
            "main",
            "--no-sync",
            "--format",
            "json",
        ])
        .output()
        .expect("check --changed-since main");
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Callee.java"), "{stdout}");
    assert!(
        !stdout.contains("Caller.java"),
        "--changed-since must not include dependents: {stdout}"
    );
    assert!(
        !stdout.contains("Unrelated.java"),
        "--changed-since must not include unrelated files: {stdout}"
    );
}

/// `--staged` checks only the staged change set and its dependents.
#[test]
fn check_staged_checks_staged_files_and_dependents() {
    let config_home = tempfile::tempdir().unwrap();
    let repo = init_trusted_git_project(
        config_home.path(),
        &[
            (
                "Callee.java",
                "class Callee { int greet() { return 1; } }\n",
            ),
            (
                "Caller.java",
                "class Caller { int run(Callee c) { return c.greet(); } }\n",
            ),
            ("Unstaged.java", "class Unstaged {}\n"),
        ],
    );
    let root = repo.path();

    std::fs::write(
        root.join("Callee.java"),
        "class Callee { int greet(int x) { return x; } }\n",
    )
    .unwrap();
    run_git_smoke(root, &["add", "Callee.java"]);
    std::fs::write(
        root.join("Unstaged.java"),
        "class Unstaged { int bad = \"nope\"; }\n",
    )
    .unwrap();

    let out = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--staged", "--no-sync", "--format", "json"])
        .output()
        .expect("check --staged");
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Caller.java"), "{stdout}");
    assert!(
        !stdout.contains("Unstaged.java"),
        "--staged must not include unstaged files: {stdout}"
    );
}

/// `[PATHS...]` filters to files under the given paths and rejects missing or
/// outside-project paths with exit code 2.
#[test]
fn check_paths_filters_subtree_and_rejects_missing_or_outside_paths() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("a")).unwrap();
    std::fs::create_dir_all(root.join("b")).unwrap();
    std::fs::write(
        root.join("a/BrokenA.java"),
        "class BrokenA { int x = true; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("b/BrokenB.java"),
        "class BrokenB { int x = true; }\n",
    )
    .unwrap();

    // Subdirectory path checks only files under that directory.
    let sub = crate::vlie_command()
        .current_dir(root)
        .args(["check", "a", "--no-sync", "--format", "json", "--quiet"])
        .output()
        .expect("check subdir");
    assert_eq!(sub.status.code(), Some(1));
    let sub_stdout = String::from_utf8_lossy(&sub.stdout);
    assert!(sub_stdout.contains("BrokenA.java"), "{sub_stdout}");
    assert!(!sub_stdout.contains("BrokenB.java"), "{sub_stdout}");

    // Single file path checks only that file.
    let file = crate::vlie_command()
        .current_dir(root)
        .args([
            "check",
            "a/BrokenA.java",
            "--no-sync",
            "--format",
            "json",
            "--quiet",
        ])
        .output()
        .expect("check file path");
    assert_eq!(file.status.code(), Some(1));
    let file_stdout = String::from_utf8_lossy(&file.stdout);
    assert!(file_stdout.contains("BrokenA.java"), "{file_stdout}");
    assert!(!file_stdout.contains("BrokenB.java"), "{file_stdout}");

    // Missing path exits 2 and names the missing path.
    let missing = crate::vlie_command()
        .current_dir(root)
        .args(["check", "nope.java", "--no-sync"])
        .output()
        .expect("check missing path");
    assert_eq!(missing.status.code(), Some(2));
    let missing_stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(
        missing_stderr.contains("nope.java") && missing_stderr.contains("does not exist"),
        "{missing_stderr}"
    );

    // Path outside `--project` exits 2 (prevents old `vlie check /other/dir` from passing silently).
    let outside = tempfile::tempdir().unwrap();
    let outside_out = crate::vlie_command()
        .current_dir(root)
        .args(["check", outside.path().to_str().unwrap(), "--no-sync"])
        .output()
        .expect("check outside path");
    assert_eq!(outside_out.status.code(), Some(2));
    let outside_stderr = String::from_utf8_lossy(&outside_out.stderr);
    assert!(
        outside_stderr.contains("outside project directory"),
        "{outside_stderr}"
    );
}

/// `--staged` still checks a file removed from the index (`git rm --cached`)
/// when it still exists on disk.
#[test]
fn check_staged_checks_cached_deleted_file_still_on_disk() {
    let config_home = tempfile::tempdir().unwrap();
    let repo = init_trusted_git_project(
        config_home.path(),
        &[("Bad.java", "class Bad { int x = true; }\n")],
    );
    let root = repo.path();

    run_git_smoke(root, &["rm", "--cached", "Bad.java"]);

    let out = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--staged", "--no-sync", "--format", "json"])
        .output()
        .expect("check --staged after git rm --cached");
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stdout.contains("Bad.java"), "{stdout}");
    assert!(
        stderr.contains("vlie: checked 1 changed file"),
        "stderr should count the existing file: {stderr}"
    );
}

/// Bare `vlie check` intersects changed files and dependents with the model's
/// `working_set` so it never reports files `--all` excludes.
#[test]
fn check_bare_intersects_dependents_with_working_set() {
    let config_home = tempfile::tempdir().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let model = serde_json::json!({
        "version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "working_set": [":a"],
        "modules": [
            {
                "id": ":a",
                "path": "a",
                "source_roots": [{"path": "a", "kind": "source", "language": "java"}],
                "dependencies": []
            },
            {
                "id": ":b",
                "path": "b",
                "source_roots": [{"path": "b", "kind": "source", "language": "java"}],
                "dependencies": [],
                "module_dependencies": [":a"]
            }
        ]
    });
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::create_dir_all(root.join("a")).unwrap();
    std::fs::create_dir_all(root.join("b")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    std::fs::write(root.join(".gitignore"), ".vlie/\n").unwrap();
    std::fs::write(
        root.join("a/Callee.java"),
        "class Callee { int greet() { return 1; } }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("b/Caller.java"),
        "class Caller { int run(Callee c) { return c.greet(); } }\n",
    )
    .unwrap();

    run_git_smoke(root, &["init", "-b", "main"]);
    run_git_smoke(root, &["add", "."]);
    run_git_smoke(root, &["commit", "-m", "initial"]);

    let trust = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["trust", "--grant"])
        .arg(root)
        .output()
        .expect("grant trust");
    assert!(trust.status.success());

    std::fs::write(
        root.join("a/Callee.java"),
        "class Callee { int greet(int x) { return x; } }\n",
    )
    .unwrap();

    let bare = crate::vlie_command()
        .current_dir(root)
        .env("XDG_CONFIG_HOME", config_home.path())
        .args(["check", "--no-sync", "--format", "json"])
        .output()
        .expect("bare check");
    assert_eq!(
        bare.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&bare.stdout)
    );
    assert!(
        !String::from_utf8_lossy(&bare.stdout).contains("Caller.java"),
        "module :b is outside working_set: {}",
        String::from_utf8_lossy(&bare.stdout)
    );
}

/// REQ-8881, REQ-8882: `vlie check --fix` applies safe quickfix code actions across Java
/// and Kotlin files and a second run reports no change.
#[test]
fn check_fix_applies_safe_fixes_and_second_run_changes_nothing() {
    // Java: add missing import + remove unused import in one fixpoint run.
    let java_tmp = configured_java_project();
    let java_root = java_tmp.path();
    std::fs::create_dir_all(java_root.join("p")).unwrap();
    std::fs::write(
        java_root.join("p/Helper.java"),
        "package p;\npublic class Helper {}\n",
    )
    .unwrap();
    std::fs::write(
        java_root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    let java_use = java_root.join("Use.java");
    std::fs::write(
        &java_use,
        "import p.Unused;\nclass Use {\n    Helper h;\n}\n",
    )
    .unwrap();

    let first = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            java_root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix on Java");
    let first_stderr = String::from_utf8_lossy(&first.stderr);
    let first_stdout = String::from_utf8_lossy(&first.stdout);
    assert_eq!(
        first.status.code(),
        Some(0),
        "expected exit 0 when all fixable diagnostics are fixed.\nstdout:\n{first_stdout}\nstderr:\n{first_stderr}"
    );
    assert!(
        first_stderr.contains("Fixed 2 diagnostic(s), 0 remaining."),
        "expected fixed/remaining summary, got:\nstdout:\n{first_stdout}\nstderr:\n{first_stderr}"
    );
    assert!(
        first_stdout.is_empty(),
        "expected empty stdout when no diagnostics remain, got:\n{first_stdout}"
    );

    let java_after = std::fs::read_to_string(&java_use).unwrap();
    assert!(
        java_after.contains("import p.Helper;") && !java_after.contains("import p.Unused;"),
        "Java file should have added p.Helper and removed p.Unused:\n{java_after}"
    );

    // Second run must change nothing (REQ-8882).
    let second = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            java_root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run second vlie check --fix on Java");
    let second_stderr = String::from_utf8_lossy(&second.stderr);
    assert_eq!(second.status.code(), Some(0), "stderr:\n{second_stderr}");
    assert!(
        second_stderr.contains("Fixed 0 diagnostic(s), 0 remaining."),
        "second run should fix nothing, got:\n{second_stderr}"
    );
    assert_eq!(std::fs::read_to_string(&java_use).unwrap(), java_after);

    // Kotlin: remove unused import and verify idempotency on second run.
    let kt_tmp = tempfile::TempDir::new().unwrap();
    let kt_root = kt_tmp.path();
    std::fs::create_dir_all(kt_root.join("src/main/kotlin/k")).unwrap();
    std::fs::write(
        kt_root.join("src/main/kotlin/k/KtHelper.kt"),
        "package k\nclass KtHelper\n",
    )
    .unwrap();
    let kt_use = kt_root.join("src/main/kotlin/KtUse.kt");
    std::fs::write(&kt_use, "import k.KtHelper\nclass KtUse\n").unwrap();

    let kt_first = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            kt_root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix on Kotlin");
    let kt_stderr = String::from_utf8_lossy(&kt_first.stderr);
    let kt_stdout = String::from_utf8_lossy(&kt_first.stdout);
    assert_eq!(
        kt_first.status.code(),
        Some(0),
        "stdout:\n{kt_stdout}\nstderr:\n{kt_stderr}"
    );
    assert!(
        kt_stderr.contains("Fixed 1 diagnostic(s),"),
        "stdout:\n{kt_stdout}\nstderr:\n{kt_stderr}"
    );
    let kt_after = std::fs::read_to_string(&kt_use).unwrap();
    assert!(
        !kt_after.contains("import k.KtHelper"),
        "Kotlin file should have removed unused import:\n{kt_after}"
    );

    let kt_second = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            kt_root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run second vlie check --fix on Kotlin");
    assert_eq!(kt_second.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&kt_second.stderr).contains("Fixed 0 diagnostic(s),"));
    assert_eq!(std::fs::read_to_string(&kt_use).unwrap(), kt_after);
}

/// REQ-8883: summary counts and exit code distinguish "all fixed" (exit 0)
/// from "diagnostics remain without a fix" (exit 1).
#[test]
fn check_fix_summary_and_exit_code_distinguish_all_fixed_from_remaining() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Helper.java"),
        "package p;\npublic class Helper {}\n",
    )
    .unwrap();
    let target = root.join("Mixed.java");
    std::fs::write(
        &target,
        "class Mixed {\n    Helper h;\n    int bad = \"not an int\";\n}\n",
    )
    .unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(1),
        "expected exit 1 when an unfixable error remains.\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("Fixed 1 diagnostic(s), 1 remaining."),
        "expected 1 fixed and 1 remaining in summary, got:\n{stderr}"
    );
    assert!(
        stdout.contains("Mixed.java"),
        "expected remaining diagnostic on stdout, got:\n{stdout}"
    );
    let after = std::fs::read_to_string(&target).unwrap();
    assert!(
        after.contains("import p.Helper;"),
        "fixable import should still have been applied:\n{after}"
    );
}

/// `--dry-run` prints edits as a unified diff, leaves files untouched, and
/// exits 1 when a fix would apply (0 when clean).
#[test]
fn check_fix_dry_run_prints_diff_and_exits_nonzero_without_writing() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    let target = root.join("A.java");
    let original = "import p.Unused;\nclass A {}\n";
    std::fs::write(&target, original).unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--dry-run",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix --dry-run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(1),
        "dry-run must exit 1 when a fix would apply.\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("--- A.java") && stdout.contains("-import p.Unused;"),
        "expected unified diff on stdout, got:\n{stdout}"
    );
    assert!(
        stderr.contains("Would fix 1 diagnostic(s), 0 remaining."),
        "expected dry-run summary on stderr, got:\n{stderr}"
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        original,
        "dry-run must not modify files on disk"
    );

    // Clean file: dry-run exits 0 with empty diff.
    std::fs::write(&target, "class A {}\n").unwrap();
    let clean = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--dry-run",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run clean dry-run");
    assert_eq!(clean.status.code(), Some(0));
    assert!(clean.stdout.is_empty());
}

/// `--include` and `--exclude` globs select which files `--fix` modifies.
#[test]
fn check_fix_honors_include_and_exclude_globs() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::create_dir_all(root.join("a")).unwrap();
    std::fs::create_dir_all(root.join("b")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    let a_path = root.join("a/A.java");
    let b_path = root.join("b/B.java");
    let a_orig = "package a;\nimport p.Unused;\nclass A {}\n";
    let b_orig = "package b;\nimport p.Unused;\nclass B {}\n";
    std::fs::write(&a_path, a_orig).unwrap();
    std::fs::write(&b_path, b_orig).unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--include",
            "a/*.java",
            "--exclude",
            "b/*.java",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix with include/exclude");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !std::fs::read_to_string(&a_path)
            .unwrap()
            .contains("import p.Unused;"),
        "included file should be fixed"
    );
    assert_eq!(
        std::fs::read_to_string(&b_path).unwrap(),
        b_orig,
        "excluded file must remain untouched"
    );

    // Invalid glob exits 2.
    let bad_glob = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--include",
            "[unclosed",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run invalid glob");
    assert_eq!(bad_glob.status.code(), Some(2));
}

/// `--fix` skips generated-source roots and files with error-level syntax
/// diagnostics, and refuses non-git workspaces without `--allow-dirty`.
#[test]
fn check_fix_skips_generated_and_syntax_error_files_and_guards_dirty_tree() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let gen_dir = root.join("target/generated-sources");
    std::fs::create_dir_all(&gen_dir).unwrap();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    // Enable lint on generated sources so J50001 is reported there, proving
    // `--fix` still skips generated-source roots.
    std::fs::write(root.join(".vlie.toml"), "[lint]\ngenerated = true\n").unwrap();

    let gen_file = gen_dir.join("Gen.java");
    let gen_orig = "import p.Unused;\nclass Gen {}\n";
    std::fs::write(&gen_file, gen_orig).unwrap();

    let broken_file = root.join("Broken.java");
    let broken_orig = "import p.Unused;\nclass Broken {\n";
    std::fs::write(&broken_file, broken_orig).unwrap();

    let output = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Fixed 0 diagnostic(s)"),
        "expected 0 fixes on generated/broken files, got:\n{stderr}"
    );
    assert_eq!(std::fs::read_to_string(&gen_file).unwrap(), gen_orig);
    assert_eq!(std::fs::read_to_string(&broken_file).unwrap(), broken_orig);

    // Without `--allow-dirty` in a non-git workspace, writing is refused (exit 2).
    let good_file = root.join("Good.java");
    let good_orig = "import p.Unused;\nclass Good {}\n";
    std::fs::write(&good_file, good_orig).unwrap();
    let refused = crate::vlie_command()
        .args(["check", "--fix", "--project", root.to_str().unwrap()])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix without --allow-dirty");
    assert_eq!(
        refused.status.code(),
        Some(2),
        "expected exit 2 when writing without --allow-dirty in non-git dir.\nstderr:\n{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    assert_eq!(std::fs::read_to_string(&good_file).unwrap(), good_orig);
}

/// REQ-8881, REQ-8882: real CLI overlapping safe fixes (`J54001` wrapping
/// `J54002`) apply non-overlapping edits across passes to a fixpoint, and a
/// second run changes nothing.
#[test]
fn check_fix_defers_overlapping_site_fixes_and_second_run_changes_nothing() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::write(
        root.join(".vlie.toml"),
        "[lint.rules]\n\"J54001\" = \"warning\"\n\"J54002\" = \"warning\"\n",
    )
    .unwrap();
    let target = root.join("Nested.java");
    std::fs::write(
        &target,
        "class Nested {\n    int f(int i) {\n        return Integer.valueOf(Integer.valueOf(i).toString()).intValue();\n    }\n}\n",
    )
    .unwrap();

    let first = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check --fix on nested overlapping fixes");
    let first_stderr = String::from_utf8_lossy(&first.stderr);
    let first_stdout = String::from_utf8_lossy(&first.stdout);
    assert_eq!(
        first.status.code(),
        Some(0),
        "stdout:\n{first_stdout}\nstderr:\n{first_stderr}"
    );
    assert!(
        first_stderr.contains("Fixed 2 diagnostic(s), 0 remaining."),
        "expected both overlapping fixes resolved.\nstdout:\n{first_stdout}\nstderr:\n{first_stderr}"
    );
    let after = std::fs::read_to_string(&target).unwrap();
    assert!(
        after.contains("Integer.parseInt(Integer.toString(i))"),
        "expected nested rewrites applied across fixpoint passes:\n{after}"
    );

    let second = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run second vlie check --fix");
    let second_stderr = String::from_utf8_lossy(&second.stderr);
    assert_eq!(second.status.code(), Some(0));
    assert!(
        second_stderr.contains("Fixed 0 diagnostic(s), 0 remaining."),
        "second run must change nothing:\n{second_stderr}"
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), after);
}

/// CLI flag conflicts (`--watch`, `--stdin`, `--dump-cst`) and `--fix`
/// dependencies (`--dry-run`, `--include`, `--exclude`, `--allow-dirty`).
#[test]
fn check_fix_flag_conflicts_and_dependencies_exit_2() {
    let tmp = configured_java_project();
    let dir = tmp.path().to_str().unwrap();
    for args in [
        vec!["check", "--fix", "--watch", "--project", dir],
        vec![
            "check",
            "--fix",
            "--stdin",
            "--language",
            "java",
            "--project",
            dir,
        ],
        vec![
            "check",
            "--fix",
            "--dump-cst",
            "--file",
            "A.java",
            "--project",
            dir,
        ],
        vec!["check", "--dry-run", "--project", dir],
        vec!["check", "--include", "*.java", "--project", dir],
        vec!["check", "--exclude", "*.java", "--project", dir],
        vec!["check", "--allow-dirty", "--project", dir],
    ] {
        let out = crate::vlie_command()
            .args(&args)
            .output()
            .expect("failed to run vlie");
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected usage exit 2 for {args:?}, stderr:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// `--include` / `--exclude` exclusion precedence, repeatable `--include`, and
/// literal path separators.
#[test]
fn check_fix_include_exclude_precedence_repeatability_and_literal_separator() {
    let tmp = configured_java_project();
    let root = tmp.path();
    for dir in ["p", "src/a", "src/b", "src/c"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(
        root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    let a = root.join("src/a/A.java");
    let b = root.join("src/b/B.java");
    let c = root.join("src/c/C.java");
    let a_orig = "package a;\nimport p.Unused;\nclass A {}\n";
    let b_orig = "package b;\nimport p.Unused;\nclass B {}\n";
    let c_orig = "package c;\nimport p.Unused;\nclass C {}\n";
    std::fs::write(&a, a_orig).unwrap();
    std::fs::write(&b, b_orig).unwrap();
    std::fs::write(&c, c_orig).unwrap();

    // Literal separator: `*.java` must not match nested `src/a/A.java`.
    let literal = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--include",
            "*.java",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(literal.status.code(), Some(0));
    assert_eq!(std::fs::read_to_string(&a).unwrap(), a_orig);

    // Exclusion precedence + repeatable `--include`: `src/**/*.java` matches
    // all three, `--exclude src/b/*.java` wins over `--include` for B, and
    // repeating `--include` selects A and C.
    let out = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--include",
            "src/**/*.java",
            "--exclude",
            "src/b/*.java",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        !std::fs::read_to_string(&a)
            .unwrap()
            .contains("import p.Unused;")
    );
    assert_eq!(
        std::fs::read_to_string(&b).unwrap(),
        b_orig,
        "exclude must take precedence over matching include"
    );
    assert!(
        !std::fs::read_to_string(&c)
            .unwrap()
            .contains("import p.Unused;")
    );
}

/// `--quiet`, `--output`, clean `--format sarif` / `gitlab` empty output,
/// `--dry-run --output`, remaining-only `--dry-run`, and invalid `.vlie.toml`.
#[test]
fn check_fix_quiet_output_formats_dry_run_threshold_and_config_error() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    let target = root.join("A.java");
    std::fs::write(&target, "import p.Unused;\nclass A {}\n").unwrap();

    // 1. `--dry-run --output <FILE>` writes diff to file and leaves stdout empty.
    let diff_file = root.join("diff.patch");
    let dry_out = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--dry-run",
            "--output",
            diff_file.to_str().unwrap(),
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(dry_out.status.code(), Some(1));
    assert!(dry_out.stdout.is_empty());
    assert!(
        std::fs::read_to_string(&diff_file)
            .unwrap()
            .contains("-import p.Unused;")
    );

    // 2. Clean `--fix --quiet --format sarif` and `gitlab`: empty stdout, no summary on stderr.
    let quiet_sarif = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--quiet",
            "--format",
            "sarif",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(quiet_sarif.status.code(), Some(0));
    assert!(
        quiet_sarif.stdout.is_empty(),
        "clean SARIF --fix must emit empty stdout, got: {}",
        String::from_utf8_lossy(&quiet_sarif.stdout)
    );
    assert!(
        !String::from_utf8_lossy(&quiet_sarif.stderr).contains("Fixed "),
        "--quiet must suppress summary line"
    );

    let clean_gitlab = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--format",
            "gitlab",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(clean_gitlab.status.code(), Some(0));
    assert!(
        clean_gitlab.stdout.is_empty(),
        "clean GitLab --fix must emit empty stdout, got: {}",
        String::from_utf8_lossy(&clean_gitlab.stdout)
    );

    // 3. Remaining-only `--dry-run` with unfixable error exits 1 with empty stdout,
    //    and normal `--fix --output <FILE>` writes remaining diagnostics to `<FILE>`.
    std::fs::write(&target, "class A { int x = \"bad\"; }\n").unwrap();
    let dry_err = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--dry-run",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(dry_err.status.code(), Some(1));
    assert!(dry_err.stdout.is_empty());

    let report_file = root.join("remaining.json");
    let fix_out = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--format",
            "json",
            "--output",
            report_file.to_str().unwrap(),
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(fix_out.status.code(), Some(1));
    assert!(fix_out.stdout.is_empty());
    assert!(
        std::fs::read_to_string(&report_file)
            .unwrap()
            .contains("A.java")
    );

    // 4. Invalid `.vlie.toml` exits 2.
    std::fs::write(root.join(".vlie.toml"), "not = [valid toml").unwrap();
    let bad_cfg = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(bad_cfg.status.code(), Some(2));
}

/// Real Git repository with a dirty tracked file: `vlie check --fix` refuses
/// without `--allow-dirty` and succeeds with `--allow-dirty`.
#[test]
fn check_fix_dirty_tracked_git_file_requires_allow_dirty() {
    let tmp = configured_java_project();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    let target = root.join("Dirty.java");
    std::fs::write(&target, "class Dirty {}\n").unwrap();

    // Initialize git repo and commit clean state.
    let run_git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(root)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .status()
            .expect("git must be available");
        assert!(status.success(), "git {args:?} failed");
    };
    run_git(&["init", "-q"]);
    run_git(&["add", "."]);
    run_git(&["commit", "-q", "--no-gpg-sign", "-m", "init"]);

    // Grant workspace trust so `git status` runs in preflight.
    let xdg = tempfile::TempDir::new().unwrap();
    let trust = crate::vlie_command()
        .args(["trust", "--grant", root.to_str().unwrap()])
        .env("XDG_CONFIG_HOME", xdg.path())
        .output()
        .unwrap();
    assert!(trust.status.success());

    // Make tracked file dirty with an unused import.
    let dirty_text = "import p.Unused;\nclass Dirty {}\n";
    std::fs::write(&target, dirty_text).unwrap();

    // Without `--allow-dirty`: refused with exit 2.
    let refused = crate::vlie_command()
        .args(["check", "--fix", "--project", root.to_str().unwrap()])
        .env("XDG_CONFIG_HOME", xdg.path())
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(
        refused.status.code(),
        Some(2),
        "dirty tracked file must be refused without --allow-dirty.\nstderr:\n{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    assert_eq!(std::fs::read_to_string(&target).unwrap(), dirty_text);

    // With `--allow-dirty`: succeeds and rewrites the file.
    let allowed = crate::vlie_command()
        .args([
            "check",
            "--fix",
            "--allow-dirty",
            "--project",
            root.to_str().unwrap(),
        ])
        .env("XDG_CONFIG_HOME", xdg.path())
        .env("VLIE_STORE", "0")
        .output()
        .unwrap();
    assert_eq!(
        allowed.status.code(),
        Some(0),
        "stderr:\n{}",
        String::from_utf8_lossy(&allowed.stderr)
    );
    assert!(
        !std::fs::read_to_string(&target)
            .unwrap()
            .contains("import p.Unused;")
    );
}
