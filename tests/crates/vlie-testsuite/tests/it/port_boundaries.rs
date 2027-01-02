// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Port boundary checks (SPC-0100): core crates talk to outside systems
//! (network, user configuration, extension runtimes, processes, stores, git
//! index) only through their chosen port traits, never by linking adapters or
//! invoking OS primitives directly.

use std::path::Path;

use vlie_gold::layer::workspace_root;

use crate::sources;

/// Read non-optional workspace and external dependency package names from a
/// crate's `[dependencies]` table.
fn non_optional_deps(manifest_path: &Path) -> Vec<String> {
    let table: toml::Table = sources::read(manifest_path)
        .parse()
        .expect("Cargo.toml must be valid TOML");
    let mut deps = Vec::new();
    let mut tables = vec![&table];
    if let Some(targets) = table.get("target").and_then(toml::Value::as_table) {
        tables.extend(targets.values().filter_map(toml::Value::as_table));
    }
    for tbl in tables {
        let Some(entries) = tbl.get("dependencies").and_then(toml::Value::as_table) else {
            continue;
        };
        for (key, spec) in entries {
            if spec
                .get("optional")
                .and_then(toml::Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let package = spec
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(key);
            deps.push(package.to_owned());
        }
    }
    deps
}

/// The portion of a Rust source file above an inline `#[cfg(test)] mod tests {`
/// module, skipping test-only files altogether.
fn production_slice(path: &Path, text: &str) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    if name == "tests.rs" || name.ends_with("_tests.rs") || name == "test_db.rs" {
        return None;
    }
    let rel = path.to_string_lossy().replace('\\', "/");
    if rel.contains("/tests/") || rel.contains("/test_support") {
        return None;
    }
    let slice = text
        .split("#[cfg(test)]\nmod tests {")
        .next()
        .unwrap_or(text);
    let slice = slice
        .split("#[cfg(test)]\nmod test {")
        .next()
        .unwrap_or(slice);
    Some(slice.to_owned())
}

fn manifest_port_violations(root: &Path, rules: &[(&str, &[&str])]) -> Vec<String> {
    let mut violations = Vec::new();
    for &(scope, banned) in rules {
        let base = root.join(scope);
        let manifests: Vec<_> = if base.join("Cargo.toml").is_file() {
            vec![base.join("Cargo.toml")]
        } else {
            std::fs::read_dir(&base)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", base.display()))
                .map(|entry| entry.expect("dir entry").path().join("Cargo.toml"))
                .filter(|p| p.is_file())
                .collect()
        };
        assert!(!manifests.is_empty(), "no manifests matched under {scope}");
        for manifest in manifests {
            let deps = non_optional_deps(&manifest);
            for dep in deps {
                if banned.contains(&dep.as_str()) {
                    let rel = manifest
                        .strip_prefix(root)
                        .unwrap_or(&manifest)
                        .display()
                        .to_string();
                    violations.push(format!("{rel} depends directly on `{dep}` past a port"));
                }
            }
        }
    }
    violations
}

/// Core crates never link outside-system adapters directly in `[dependencies]`:
/// - Core engine layers (`syntax`, `frontend`, `infer`, `analysis`, `ide`)
///   never depend on HTTP (`ureq`), user settings (`vlie-config`), or concrete
///   extension runtimes (`vlie-extension-wasm`, `vlie-extension-starlark`).
/// - `vlie-analysis*` never links `vlie-store` directly (cost accounting
///   crosses `vlie_analysis_symbols::CostLedger`).
/// - `vlie-workspace` never links `gix-index`, `vlie-extension-wasm`, or
///   `vlie-extension-starlark` (git index and extension runtimes live in their own
///   adapter crates).
/// - `vlie-mcp` never links `vlie-script` or `vlie-extension-starlark` (script
///   evaluation crosses `vlie_mcp::EvalHost`).
/// - `vlie-release-check` never links `ureq` directly (HTTP crosses
///   `vlie_release_check::ReleaseTransport`).
#[test]
fn core_crates_do_not_bypass_ports_in_manifests() {
    let root = workspace_root();
    let rules: &[(&str, &[&str])] = &[
        (
            "crates/syntax",
            &[
                "ureq",
                "vlie-config",
                "vlie-extension-wasm",
                "vlie-extension-starlark",
            ],
        ),
        (
            "crates/frontend",
            &[
                "ureq",
                "vlie-config",
                "vlie-extension-wasm",
                "vlie-extension-starlark",
            ],
        ),
        (
            "crates/infer",
            &[
                "ureq",
                "vlie-config",
                "vlie-extension-wasm",
                "vlie-extension-starlark",
                "vlie-store",
            ],
        ),
        (
            "crates/analysis",
            &[
                "ureq",
                "vlie-config",
                "vlie-extension-wasm",
                "vlie-extension-starlark",
                "vlie-store",
            ],
        ),
        (
            "crates/ide",
            &[
                "ureq",
                "vlie-config",
                "vlie-extension-wasm",
                "vlie-extension-starlark",
            ],
        ),
        (
            "crates/workspace/vlie-workspace",
            &[
                "gix-index",
                "vlie-extension-wasm",
                "vlie-extension-starlark",
                "ureq",
            ],
        ),
        (
            "crates/app/vlie-mcp",
            &["vlie-script", "vlie-extension-starlark", "ureq"],
        ),
        ("crates/base/vlie-config", &["ureq"]),
        ("crates/base/vlie-core", &["ureq", "vlie-config"]),
        ("crates/base/vlie-diagnostics", &["ureq", "vlie-config"]),
        (
            "crates/base/vlie-compiler-options",
            &["ureq", "vlie-config"],
        ),
        (
            "crates/base/vlie-salsa",
            &[
                "ureq",
                "vlie-config",
                "vlie-extension-wasm",
                "vlie-extension-starlark",
            ],
        ),
    ];

    let violations = manifest_port_violations(root, rules);
    assert!(
        violations.is_empty(),
        "core crates reached outside systems past chosen ports:\n    {}",
        violations.join("\n    ")
    );
}

fn find_forbidden_calls(code: &str, check_fs: bool) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    for (line_no, line) in code.lines().enumerate() {
        let trimmed = line.split("//").next().unwrap_or("");
        for forbidden in ["Command::new(", "ureq::"] {
            if trimmed.contains(forbidden) {
                found.push((line_no + 1, forbidden));
            }
        }
        if check_fs {
            for fs_call in [
                "std::fs::",
                "fs::read(",
                "fs::read_to_string(",
                "File::open(",
            ] {
                if trimmed.contains(fs_call) {
                    found.push((line_no + 1, fs_call));
                }
            }
        }
    }
    found
}

/// Core crates never spawn child processes (`Command::new`) or open raw HTTP
/// clients (`ureq::`), and pure analysis/inference crates never touch
/// `std::fs::` directly.
#[test]
fn core_crates_do_not_call_os_process_or_http_directly() {
    let root = workspace_root();
    let no_process_groups = ["syntax", "frontend", "infer", "analysis", "ide"];
    let mut violations = Vec::new();

    for group in no_process_groups {
        let group_dir = root.join("crates").join(group);
        for entry in std::fs::read_dir(&group_dir).expect("group directory") {
            let crate_dir = entry.expect("crate entry").path();
            let src = crate_dir.join("src");
            if !src.is_dir() {
                continue;
            }
            for file in sources::rust_files(&src, |_| false) {
                let text = sources::read(&file);
                let Some(code) = production_slice(&file, &text) else {
                    continue;
                };
                for (line_no, call) in find_forbidden_calls(&code, group == "infer") {
                    let rel = file.strip_prefix(root).unwrap_or(&file);
                    violations.push(format!(
                        "{}:{line_no}: calls `{call}` directly",
                        rel.display()
                    ));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "core crates bypassed process/HTTP/FS port boundaries:\n    {}",
        violations.join("\n    ")
    );
}

fn library_sources_port_violations(sources_prod: &str) -> Vec<String> {
    let mut violations = Vec::new();
    if !sources_prod.contains("archive: Box<dyn SourceArchive>") {
        violations.push(
            "Sources must hold an injected `Box<dyn SourceArchive>`, not a concrete ZipArchive"
                .to_owned(),
        );
    }
    if sources_prod.contains("archive: ZipArchive") {
        violations.push("Sources must not hold a concrete `ZipArchive` field".to_owned());
    }
    if sources_prod.contains("read_source_entry_with_reader") {
        violations
            .push("test-only `read_source_entry_with_reader` shim must stay removed".to_owned());
    }
    violations
}

fn sync_core_port_violations(root: &Path, sync_src: &Path) -> Vec<String> {
    let mut sync_violations = Vec::new();
    for file in sources::rust_files(sync_src, |_| false) {
        let rel = file.strip_prefix(root).unwrap_or(&file);
        let text = sources::read(&file);
        let Some(code) = production_slice(&file, &text) else {
            continue;
        };
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if rel_str.ends_with("/tool.rs") {
            if !code.contains("impl vlie_core::ProcessRunner for TimedProcessRunner") {
                sync_violations.push(
                    "tool.rs must expose TimedProcessRunner implementing `vlie_core::ProcessRunner`"
                        .to_owned(),
                );
            }
            continue;
        }
        let check_slice = if rel_str.ends_with("/environment.rs") {
            if !code.contains("login_shell_variables_with") {
                sync_violations.push(
                    "SyncEnvironment must route login-shell probing through `login_shell_variables_with(&dyn ProcessRunner)`"
                        .to_owned(),
                );
            }
            if !code.contains("impl vlie_core::ProcessRunner for TimedLoginShellRunner") {
                sync_violations.push(
                    "TimedLoginShellRunner must implement `vlie_core::ProcessRunner`".to_owned(),
                );
            }
            // Ensure `Command::new` only appears inside TimedLoginShellRunner.
            match code.split_once("struct TimedLoginShellRunner") {
                Some((before, _)) => before,
                None => {
                    sync_violations.push(
                        "environment.rs must define `struct TimedLoginShellRunner`".to_owned(),
                    );
                    code.as_str()
                }
            }
        } else {
            if rel_str.ends_with("/jdk.rs") && !code.contains("reported_jdk_with") {
                sync_violations.push(
                    "jdk.rs must route JDK probing through `reported_jdk_with(&dyn ProcessRunner)`"
                        .to_owned(),
                );
            }
            code.as_str()
        };
        for (line_no, line) in check_slice.lines().enumerate() {
            let trimmed = line.split("//").next().unwrap_or("");
            if trimmed.contains("Command::new(") {
                sync_violations.push(format!(
                    "{}:{}: invokes `Command::new(` past the ProcessRunner port",
                    rel.display(),
                    line_no + 1
                ));
            }
        }
    }
    sync_violations
}

/// `vlie-ide-declaration-rendering::library::Sources` must read library source archives through
/// `LibrarySourceReader` / `SourceArchive` rather than holding a raw
/// `zip::ZipArchive`, and `vlie-sync-core::environment` must execute login-shell
/// probes through `vlie_core::ProcessRunner`.
#[test]
fn library_sources_and_sync_env_honor_their_ports() {
    let root = workspace_root();

    let sources_rs = sources::read(
        &root.join("crates/ide/vlie-ide-declaration-rendering/src/library/sources.rs"),
    );
    let sources_prod = production_slice(
        Path::new("crates/ide/vlie-ide-declaration-rendering/src/library/sources.rs"),
        &sources_rs,
    )
    .expect("production slice of sources.rs");
    let sources_violations = library_sources_port_violations(&sources_prod);
    assert!(
        sources_violations.is_empty(),
        "{}",
        sources_violations.join("\n")
    );

    assert!(sources_prod.contains("read_source(self.archive.open_index(index)?)"));
    let binary_path = root.join("crates/frontend/vlie-library-index/src/queries.rs");
    let binary = sources::read(&binary_path);
    let code = production_slice(&binary_path, &binary).expect("binary reader production source");
    assert!(code.contains("impl vlie_salsa::LibraryBinaryReader for FilesystemBinaryReader"));
    assert!(code.contains("cp.library_binaries(db)"));
    for (start, end) in [
        ("pub fn lookup_class_stub", "pub fn archive_class_name"),
        ("fn jar_class_index_view", "fn "),
        ("pub fn jar_symbol_index", "pub fn jar_callable_index"),
        (
            "pub fn jar_class_references",
            "pub fn classpath_class_references",
        ),
    ] {
        let function = code.split_once(start).expect(start).1;
        let function = function
            .split_once(end)
            .map_or(function, |(function, _)| function);
        assert!(
            function.contains("binary_archive(db, jar)"),
            "{start} must read the binary archive view"
        );
    }

    let sync_src = root.join("crates/workspace/vlie-sync-core/src");
    let sync_violations = sync_core_port_violations(root, &sync_src);
    assert!(
        sync_violations.is_empty(),
        "vlie-sync-core production files bypassed ProcessRunner:\n    {}",
        sync_violations.join("\n    ")
    );
}

#[test]
fn port_boundary_scanners_reject_direct_adapters_and_skip_test_code() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = dir.path().join("Cargo.toml");
    std::fs::write(
        &manifest,
        r#"
[package]
name = "demo"
version = "0.1.0"

[dependencies]
ureq = "2"
opt_cfg = { package = "vlie-config", optional = true, path = "../cfg" }

[target.'cfg(unix)'.dependencies]
renamed = { package = "vlie-store", path = "../store" }
"#,
    )
    .unwrap();
    assert_eq!(non_optional_deps(&manifest), vec!["ureq", "vlie-store"]);

    // Manifest rule checker rejects a core crate depending on ureq / vlie-store
    // while permitting optional dependencies.
    let ws = tempfile::tempdir().unwrap();
    let infer_crate = ws.path().join("crates/infer/vlie-infer-demo");
    let clean_crate = ws.path().join("crates/analysis/vlie-analysis-clean");
    std::fs::create_dir_all(&infer_crate).unwrap();
    std::fs::create_dir_all(&clean_crate).unwrap();
    std::fs::write(
        infer_crate.join("Cargo.toml"),
        "[package]\nname = \"vlie-infer-demo\"\nversion = \"0.1.0\"\n\n\
         [dependencies]\nureq = \"2\"\nvlie-store = { path = \"../store\" }\n",
    )
    .unwrap();
    std::fs::write(
        clean_crate.join("Cargo.toml"),
        "[package]\nname = \"vlie-analysis-clean\"\nversion = \"0.1.0\"\n\n\
         [dependencies]\nvlie-core = { path = \"../core\" }\n\
         ureq = { version = \"2\", optional = true }\n",
    )
    .unwrap();
    let manifest_errs = manifest_port_violations(
        ws.path(),
        &[
            ("crates/infer", &["ureq", "vlie-store"]),
            ("crates/analysis", &["ureq", "vlie-store"]),
        ],
    );
    assert_eq!(manifest_errs.len(), 2, "{manifest_errs:?}");
    assert!(manifest_errs.iter().any(|v| v.contains("`ureq`")));
    assert!(manifest_errs.iter().any(|v| v.contains("`vlie-store`")));

    assert!(production_slice(Path::new("src/foo_tests.rs"), "Command::new(\"x\")").is_none());
    assert!(production_slice(Path::new("src/tests/a.rs"), "Command::new(\"x\")").is_none());
    let src = "fn prod() {\n    // Command::new(\"commented\")\n    ureq::get(\"x\");\n    std::fs::read(\"p\");\n}\n#[cfg(test)]\nmod tests {\n    fn t() { Command::new(\"ok\"); }\n}\n";
    let slice = production_slice(Path::new("src/lib.rs"), src).unwrap();
    assert!(!slice.contains("Command::new(\"ok\")"));
    assert_eq!(find_forbidden_calls(&slice, false), vec![(3, "ureq::")]);
    assert_eq!(
        find_forbidden_calls(&slice, true),
        vec![(3, "ureq::"), (4, "std::fs::"), (4, "fs::read(")]
    );

    // Library sources port checker rejects concrete ZipArchive and removed shims.
    assert!(
        library_sources_port_violations("struct Sources { archive: Box<dyn SourceArchive> }")
            .is_empty()
    );
    let zip_errs = library_sources_port_violations(
        "struct Sources { archive: ZipArchive<File> }\nfn read_source_entry_with_reader() {}\n",
    );
    assert_eq!(zip_errs.len(), 3, "{zip_errs:?}");

    // Sync-core port checker accepts Command::new inside TimedLoginShellRunner
    // and rejects Command::new outside it.
    let sync_ws = tempfile::tempdir().unwrap();
    let sync_src = sync_ws.path().join("src");
    std::fs::create_dir_all(&sync_src).unwrap();
    std::fs::write(
        sync_src.join("tool.rs"),
        "impl vlie_core::ProcessRunner for TimedProcessRunner {}\nfn run() { Command::new(\"ok\"); }\n",
    )
    .unwrap();
    std::fs::write(sync_src.join("jdk.rs"), "pub fn reported_jdk_with() {}\n").unwrap();
    std::fs::write(
        sync_src.join("environment.rs"),
        "pub fn login_shell_variables_with() {}\n\
         struct TimedLoginShellRunner;\n\
         impl vlie_core::ProcessRunner for TimedLoginShellRunner {\n\
             fn run() { Command::new(\"sh\"); }\n\
         }\n",
    )
    .unwrap();
    assert!(sync_core_port_violations(sync_ws.path(), &sync_src).is_empty());

    std::fs::write(
        sync_src.join("environment.rs"),
        "pub fn login_shell_variables_with() { Command::new(\"sh\"); }\n\
         struct TimedLoginShellRunner;\n\
         impl vlie_core::ProcessRunner for TimedLoginShellRunner {}\n",
    )
    .unwrap();
    std::fs::write(
        sync_src.join("other.rs"),
        "pub fn probe() { Command::new(\"git\"); }\n",
    )
    .unwrap();
    let sync_errs = sync_core_port_violations(sync_ws.path(), &sync_src);
    assert_eq!(sync_errs.len(), 2, "{sync_errs:?}");
    assert!(sync_errs.iter().any(|v| v.contains("environment.rs")));
    assert!(sync_errs.iter().any(|v| v.contains("other.rs")));
}
