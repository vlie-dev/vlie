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

    assert!(
        violations.is_empty(),
        "core crates reached outside systems past chosen ports:\n    {}",
        violations.join("\n    ")
    );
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
                for (line_no, line) in code.lines().enumerate() {
                    let trimmed = line.split("//").next().unwrap_or("");
                    for forbidden in ["Command::new(", "ureq::"] {
                        if trimmed.contains(forbidden) {
                            let rel = file.strip_prefix(root).unwrap_or(&file);
                            violations.push(format!(
                                "{}:{}: calls `{forbidden}` directly",
                                rel.display(),
                                line_no + 1
                            ));
                        }
                    }
                    if group == "infer" {
                        for fs_call in [
                            "std::fs::",
                            "fs::read(",
                            "fs::read_to_string(",
                            "File::open(",
                        ] {
                            if trimmed.contains(fs_call) {
                                let rel = file.strip_prefix(root).unwrap_or(&file);
                                violations.push(format!(
                                    "{}:{}: calls `{fs_call}` in pure inference crate",
                                    rel.display(),
                                    line_no + 1
                                ));
                            }
                        }
                    }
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
    assert!(
        sources_prod.contains("archive: Box<dyn SourceArchive>"),
        "Sources must hold an injected `Box<dyn SourceArchive>`, not a concrete ZipArchive"
    );
    assert!(
        !sources_prod.contains("archive: ZipArchive"),
        "Sources must not hold a concrete `ZipArchive` field"
    );
    assert!(
        !sources_prod.contains("read_source_entry_with_reader"),
        "test-only `read_source_entry_with_reader` shim must stay removed"
    );

    let sync_src = root.join("crates/workspace/vlie-sync-core/src");
    let mut sync_violations = Vec::new();
    for file in sources::rust_files(&sync_src, |_| false) {
        let rel = file.strip_prefix(root).unwrap_or(&file);
        let text = sources::read(&file);
        let Some(code) = production_slice(&file, &text) else {
            continue;
        };
        let rel_str = rel.to_string_lossy();
        if rel_str.ends_with("/tool.rs") {
            assert!(
                code.contains("impl vlie_core::ProcessRunner for TimedProcessRunner"),
                "tool.rs must expose TimedProcessRunner implementing `vlie_core::ProcessRunner`"
            );
            continue;
        }
        let check_slice = if rel_str.ends_with("/environment.rs") {
            assert!(
                code.contains("login_shell_variables_with"),
                "SyncEnvironment must route login-shell probing through `login_shell_variables_with(&dyn ProcessRunner)`"
            );
            assert!(
                code.contains("impl vlie_core::ProcessRunner for TimedLoginShellRunner"),
                "TimedLoginShellRunner must implement `vlie_core::ProcessRunner`"
            );
            // Ensure `Command::new` only appears inside TimedLoginShellRunner.
            code.split("struct TimedLoginShellRunner")
                .next()
                .expect("TimedLoginShellRunner section")
        } else {
            if rel_str.ends_with("/jdk.rs") {
                assert!(
                    code.contains("reported_jdk_with"),
                    "jdk.rs must route JDK probing through `reported_jdk_with(&dyn ProcessRunner)`"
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
    assert!(
        sync_violations.is_empty(),
        "vlie-sync-core production files bypassed ProcessRunner:\n    {}",
        sync_violations.join("\n    ")
    );
}
