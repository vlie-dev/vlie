// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression fixtures for incremental impact and publication contracts.

use super::*;
use std::io;
use vlie_core::{ProcessOutput, ProcessRequest};
use vlie_test_mocks::MockProcessRunner;

struct Fixture {
    root: tempfile::TempDir,
    _cache: tempfile::TempDir,
    options: SyncOptions,
    runner: MockProcessRunner,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let options = trusted_options(root.path()).with_cache_root(cache.path().to_path_buf());
        let fixture = Self {
            root,
            _cache: cache,
            options,
            runner: MockProcessRunner::new(),
        };
        for (path, text) in [
            ("MODULE.bazel", "module(name = 'fixture')"),
            (".bazelrc", "# config"),
            (".vlie.toml", "# config"),
            ("app/BUILD", "# app"),
            ("lib/BUILD", "# lib"),
            ("tools/defs.bzl", "# macro"),
            ("app/App.java", "class App {}"),
            ("lib/Lib.java", "class Lib {}"),
            ("bazel-out/bin/lib/Generated.java", "class Generated {}"),
            ("packages", "//app:BUILD\n"),
            ("affected", "//app:app\n"),
            ("direct", "//app:app\n//lib:lib\n"),
            ("toolchains", ""),
            ("indirect", ""),
            ("manual", ""),
            ("manual-deps", ""),
        ] {
            fixture.write(path, text);
        }
        fixture.write(
            "app.vlie-target.json",
            &json!({"label":"//app:app","package":"app","srcs":[{"path":"app/App.java"}]})
                .to_string(),
        );
        fixture.write("lib.vlie-target.json", &json!({"label":"//lib:lib","package":"lib","srcs":[{"path":"lib/Lib.java"}],"generated_srcs":[{"path":"bazel-out/bin/lib/Generated.java","short_path":"lib/Generated.java"}]}).to_string());
        fixture.bep("full.bep", &["app", "lib"]);
        fixture.bep("delta.bep", &["app"]);
        let root = fixture.root.path().to_path_buf();
        fixture
            .runner
            .script_with(fixture.path("bazel"), move |request| {
                mock_bazel(&root, request)
            });
        fixture
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        write_file(&self.path(path), text);
    }

    fn bep(&self, path: &str, packages: &[&str]) {
        let files: Vec<_> = packages
            .iter()
            .map(|package| {
                let name = format!("{package}.vlie-target.json");
                json!({"name":name})
            })
            .collect();
        self.write(
            path,
            &json!({"namedSetOfFiles":{"files":files}}).to_string(),
        );
    }

    fn extract(&self, options: &SyncOptions) -> Result<ProjectConfig, SyncError> {
        let hashes = collect_build_file_hashes(self.root.path(), None);
        vlie_sync_bazel::extract_with_runner(
            &self.path("bazel"),
            self.root.path(),
            options,
            &hashes,
            &self.runner,
        )
        .map(|result| result.config)
    }

    fn publish(&self, options: &SyncOptions) -> ProjectConfig {
        let model = publish_incremental_model(self.root.path(), self.extract(options).unwrap());
        self.write("log", "");
        model
    }

    fn log(&self) -> String {
        fs::read_to_string(self.path("log")).unwrap()
    }

    fn assert_full(&self, options: &SyncOptions, scope: &str) -> ProjectConfig {
        let model = self.extract(options).unwrap();
        assert!(model.is_complete());
        let log = self.log();
        let builds: Vec<_> = log
            .lines()
            .filter(|line| line.starts_with("build "))
            .collect();
        assert_eq!(builds.len(), 1, "{log}");
        assert!(builds[0].ends_with(scope), "{log}");
        model
    }
}

/// Emulate the build-tool contract without spawning a process. Tests choose
/// query results and simulated build failures through named fixture inputs.
fn mock_bazel(root: &Path, request: &ProcessRequest) -> io::Result<ProcessOutput> {
    let args: Vec<_> = request
        .args
        .iter()
        .map(|arg| arg.to_string_lossy())
        .collect();
    let output = |success, stdout: Vec<u8>, stderr: &str| ProcessOutput {
        success,
        code: Some(if success { 0 } else { 1 }),
        stdout,
        stderr: stderr.as_bytes().to_vec(),
    };
    let path = |name| root.join(name);
    let exists = |name| path(name).is_file();
    let log = |line: &str| -> io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path("log"))?;
        writeln!(file, "{line}")
    };
    match args.first().map(|arg| arg.as_ref()) {
        Some("info") => {
            let exec = request
                .current_dir
                .as_deref()
                .ok_or_else(|| io::Error::other("no workspace directory"))?;
            return Ok(output(
                true,
                format!(
                    "release: release 8.9.0\nexecution_root: {}\n",
                    exec.display()
                )
                .into_bytes(),
                "",
            ));
        }
        Some("query") => {
            let expression = args
                .get(1)
                .ok_or_else(|| io::Error::other("no query expression"))?;
            log(&format!("query {expression}"))?;
            if exists("query-fail") {
                return Ok(output(false, Vec::new(), ""));
            }
            let reply = if expression.starts_with("rbuildfiles") {
                "packages"
            } else if expression.contains("toolchain") && expression.contains("java_runtime") {
                "toolchains"
            } else if expression.contains("alias") && expression.contains("test_suite") {
                "indirect"
            } else if expression.contains("rdeps") {
                "affected"
            } else if expression.contains("deps(set(") {
                "manual-deps"
            } else if expression.starts_with("attr") {
                "manual"
            } else if expression.starts_with("kind(\"rule\", (") {
                "direct"
            } else {
                return Ok(output(false, Vec::new(), ""));
            };
            return Ok(output(true, fs::read(path(reply))?, ""));
        }
        Some("aquery") => {
            let expression = args
                .get(1)
                .ok_or_else(|| io::Error::other("no action query expression"))?;
            log(&format!("aquery {expression}"))?;
            if exists("action-fail") && exists("last-delta") {
                return Ok(output(false, Vec::new(), ""));
            }
            return Ok(output(true, br#"{"targets":[],"actions":[]}"#.to_vec(), ""));
        }
        Some("build") => {}
        _ => return Err(io::Error::other("unexpected Bazel request")),
    }
    let command = args.join(" ");
    log(&format!("build {command}"))?;
    let bep = args
        .iter()
        .find_map(|arg| arg.strip_prefix("--build_event_json_file="))
        .ok_or_else(|| io::Error::other("no BEP output path"))?;
    if command.ends_with("-- //app:app") || command.contains("-- //app:remaining") {
        fs::write(path("last-delta"), "")?;
        if exists("network-fail") {
            return Ok(output(
                false,
                Vec::new(),
                "ERROR: UnknownHostException: bcr.bazel.build",
            ));
        }
        if exists("delta-fail") {
            return Ok(output(false, Vec::new(), ""));
        }
        fs::copy(path("delta.bep"), bep)?;
        return Ok(output(!exists("delta-partial"), Vec::new(), ""));
    }
    if exists("last-delta") {
        fs::remove_file(path("last-delta"))?;
    }
    if exists("full-fail") {
        return Ok(output(false, Vec::new(), "ERROR: full extraction failed"));
    }
    if exists("restore-generated") {
        fs::write(
            path("bazel-out/bin/lib/Generated.java"),
            "class Generated { int value; }\n",
        )?;
    }
    fs::copy(path("full.bep"), bep)?;
    Ok(output(true, Vec::new(), ""))
}

#[test]
fn incremental_bazel_cache_eligibility_fallbacks() {
    for case in [
        "unchanged",
        "resync",
        "MODULE.bazel",
        ".bazelrc",
        ".vlie.toml",
        "add-build",
        "remove-macro",
        "unused-macro",
        "corrupt-cache",
        "incompatible-cache",
        "hash-mismatch",
        "incomplete-model",
        "old-model",
        "changed-environment",
        "query-fail",
        "manual",
        "manual-deps",
    ] {
        let fixture = Fixture::new();
        let mut model = fixture.publish(&fixture.options);
        let options = if case == "resync" {
            fixture.options.clone().resync()
        } else if case == "changed-environment" {
            let environment = std::env::vars_os()
                .filter(|(name, _)| name != "HTTPS_PROXY")
                .chain([("HTTPS_PROXY".into(), "http://proxy.invalid:8080".into())])
                .collect();
            fixture.options.clone().with_environment(environment)
        } else {
            fixture.options.clone()
        };
        if case != "unchanged" {
            fixture.write("app/BUILD", "# edit");
        }
        match case {
            "unchanged" | "resync" | "changed-environment" => {}
            "MODULE.bazel" | ".bazelrc" => fixture.write(case, "# global edit"),
            ".vlie.toml" => fixture.write(case, "[sync.bazel]\ntargets = [\"//app/...\"]\n"),
            "add-build" => fixture.write("new/BUILD", "# new package"),
            "remove-macro" => fs::remove_file(fixture.path("tools/defs.bzl")).unwrap(),
            "unused-macro" => {
                fixture.write("tools/defs.bzl", "# edit");
                fixture.write("packages", "");
            }
            "corrupt-cache" => fixture.write(".vlie/bazel-targets.json", "invalid"),
            "incompatible-cache" => {
                let mut cache: serde_json::Value = serde_json::from_slice(
                    &fs::read(fixture.path(".vlie/bazel-targets.json")).unwrap(),
                )
                .unwrap();
                cache["snapshot"]["major_version"] = json!(7);
                fixture.write(".vlie/bazel-targets.json", &cache.to_string());
            }
            "hash-mismatch" => {
                model
                    .build_files
                    .as_mut()
                    .unwrap()
                    .insert("app/BUILD".to_owned(), "0000000000000000".to_owned());
                vlie_sync_core::write_project_config(fixture.root.path(), &model).unwrap();
            }
            "incomplete-model" => {
                model.modules[0].compilations[0].classpath_incomplete = true;
                vlie_sync_core::write_project_config(fixture.root.path(), &model).unwrap();
            }
            "old-model" => {
                model.model_features = 0;
                vlie_sync_core::write_project_config(fixture.root.path(), &model).unwrap();
            }
            "query-fail" => fixture.write("query-fail", ""),
            "manual" => fixture.write("manual", "//app:app\n"),
            "manual-deps" => {
                fixture.write("manual", "//manual:tool\n");
                fixture.write("manual-deps", "//manual:tool\n");
            }
            _ => unreachable!(),
        }
        fixture.assert_full(&options, "-- //...");
    }
}

#[test]
fn incremental_bazel_indirect_scope_and_toolchain_fallbacks() {
    for kind in ["alias", "test_suite"] {
        let fixture = Fixture::new();
        let options = fixture
            .options
            .clone()
            .with_bazel_targets(vec!["//app/...".to_owned()]);
        fixture.publish(&options);
        fixture.write("app/BUILD", "# removed indirection");
        fixture.write("direct", "//app:app\n");
        fixture.bep("full.bep", &["app"]);
        let result = fixture.assert_full(&options, "-- //app/...");
        assert_eq!(result.modules.len(), 1);
        assert_eq!(result.modules[0].id, "//app:app");
        // A newly added indirection also invalidates a directly matched cache.
        fixture.publish(&options);
        fixture.write("app/BUILD", "# added indirection");
        fixture.write("indirect", &format!("//app:{kind}\n"));
        fixture.bep("full.bep", &["app", "lib"]);
        let result = fixture.extract(&options).unwrap();
        assert_eq!(result.modules.len(), 2);
        assert!(
            fixture
                .log()
                .lines()
                .any(|line| line.starts_with("build ") && line.ends_with("-- //app/..."))
        );
    }
    for kind in [
        "toolchain",
        "java_toolchain",
        "kt_jvm_toolchain",
        "java_runtime",
    ] {
        let fixture = Fixture::new();
        let options = fixture
            .options
            .clone()
            .with_bazel_targets(vec!["//app/...".to_owned()]);
        fixture.publish(&options);
        fixture.write("lib/BUILD", "# registered toolchain changed");
        fixture.write("packages", "//lib:BUILD\n");
        fixture.write("toolchains", &format!("//lib:{kind}\n"));
        fixture.write("app.vlie-target.json", &json!({"label":"//app:app","package":"app","srcs":[{"path":"app/App.java"}],"javac_options":["-g"]}).to_string());
        let result = fixture.assert_full(&options, "-- //app/...");
        assert!(
            result.modules[0].compilations[0]
                .java_compiler_args
                .as_ref()
                .unwrap()
                .contains(&"-g".to_owned())
        );
        assert!(
            fixture
                .log()
                .contains("kind(\"toolchain|java_runtime\", rdeps")
        );
        assert!(!fixture.log().contains(" intersect "));
    }
}

#[test]
fn incremental_bazel_deleted_target_and_failed_extraction() {
    for empty in [true, false] {
        let fixture = Fixture::new();
        fixture.publish(&fixture.options);
        fixture.write("app/BUILD", "# deleted app target");
        let expected = if empty {
            fixture.write("affected", "");
            fixture.bep("delta.bep", &[]);
            fixture.bep("full.bep", &["lib"]);
            vec!["//lib:lib"]
        } else {
            fixture.write("app/Remaining.java", "class Remaining {}");
            fixture.write("remaining.vlie-target.json", &json!({"label":"//app:remaining","package":"app","srcs":[{"path":"app/Remaining.java"}]}).to_string());
            fixture.write("affected", "//app:remaining\n");
            fixture.bep("delta.bep", &["remaining"]);
            fixture.bep("full.bep", &["remaining", "lib"]);
            vec!["//app:remaining", "//lib:lib"]
        };
        let result = fixture.extract(&fixture.options).unwrap();
        assert_eq!(
            result
                .modules
                .iter()
                .map(|module| module.id.as_str())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            fixture
                .log()
                .lines()
                .filter(|line| line.starts_with("build "))
                .count(),
            usize::from(!empty)
        );
        let hashes = collect_build_file_hashes(fixture.root.path(), None);
        let full = extract_full(
            &fixture.path("bazel"),
            fixture.root.path(),
            &fixture.options,
            &hashes,
            &fixture.runner,
        )
        .unwrap()
        .config;
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::to_value(full).unwrap()
        );
    }
    for failure in ["delta-fail", "delta-partial", "action-fail", "network-fail"] {
        let fixture = Fixture::new();
        fixture.publish(&fixture.options);
        fixture.write("app/BUILD", "# edit");
        fixture.write(failure, "");
        let result = fixture.extract(&fixture.options);
        let log = fixture.log();
        if failure == "network-fail" {
            assert!(matches!(result, Err(SyncError::Download(..))));
            assert_eq!(
                log.lines()
                    .filter(|line| line.starts_with("build "))
                    .count(),
                1,
                "{log}"
            );
        } else {
            assert!(result.unwrap().is_complete());
            assert_eq!(
                log.lines()
                    .filter(|line| line.starts_with("build "))
                    .count(),
                2,
                "{log}"
            );
            assert!(
                log.lines()
                    .any(|line| line.starts_with("build ") && line.ends_with("-- //...")),
                "{log}"
            );
        }
    }
}

#[test]
fn incremental_bazel_failed_fallback_preserves_generated_sources() {
    for empty in [true, false] {
        let fixture = Fixture::new();
        let model = fixture.publish(&fixture.options);
        let lib = model
            .modules
            .iter()
            .find(|module| module.id == "//lib:lib")
            .unwrap();
        let generated = lib.source_roots.iter().find(|root| root.generated).unwrap();
        let generated_file = fixture.path(&generated.path).join("lib/Generated.java");
        let before = fs::read_to_string(&generated_file).unwrap();
        fs::remove_file(fixture.path("bazel-out/bin/lib/Generated.java")).unwrap();
        fixture.write("app/BUILD", "# edit");
        if empty {
            fixture.write("affected", "");
        }
        fixture.write("full-fail", "");
        assert!(fixture.extract(&fixture.options).is_err());
        assert_eq!(fs::read_to_string(&generated_file).unwrap(), before);
        assert!(fixture.log().contains("-- //..."));
        // A successful full retry can now publish fresh generated sources.
        fs::remove_file(fixture.path("full-fail")).unwrap();
        fixture.write("restore-generated", "");
        fixture.write("log", "");
        assert!(fixture.extract(&fixture.options).unwrap().is_complete());
        assert!(fixture.log().contains("-- //..."));
        assert_eq!(
            fs::read_to_string(&generated_file).unwrap(),
            "class Generated { int value; }\n"
        );
    }
}
