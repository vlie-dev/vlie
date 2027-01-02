// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Static enforcement checks for workspace Clippy lints and `clippy.toml`
//! configuration (`REQ-6213`).

mod scan;

use std::collections::BTreeSet;
use std::path::Path;

use vlie_gold::layer::workspace_root;

use crate::sources;

const REQUIRED_DENIED_LINTS: &[&str] = &[
    "allow_attributes",
    "allow_attributes_without_reason",
    "undocumented_unsafe_blocks",
    "dbg_macro",
    "todo",
    "unwrap_used",
    "disallowed_types",
    "disallowed_methods",
    "print_stdout",
    "print_stderr",
    "unimplemented",
    "large_enum_variant",
    "redundant_clone",
    "cloned_instead_of_copied",
    "inefficient_to_string",
    "manual_let_else",
    "semicolon_if_nothing_returned",
    "missing_safety_doc",
    "mem_forget",
    "exit",
    "needless_pass_by_value",
    "result_large_err",
];

/// The unchecked slice and string accessors `clippy.toml` bans, so production
/// code indexes with bounds checks (`REQ-6213`).
const REQUIRED_DISALLOWED_METHODS: &[&str] = &[
    "slice::get_unchecked",
    "slice::get_unchecked_mut",
    "str::get_unchecked",
    "str::get_unchecked_mut",
    "core::str::from_utf8_unchecked",
    "core::str::from_utf8_unchecked_mut",
    "str::from_utf8_unchecked",
    "str::from_utf8_unchecked_mut",
    "alloc::string::String::from_utf8_unchecked",
];

/// The command-line binaries' crate roots, the only files that may expect
/// `clippy::print_stdout` and `clippy::print_stderr` (`REQ-6213`,
/// `REQ-8876`).
const CLI_ROOTS: &[&str] = &["crates/tools/vlie-xtask/src/main.rs"];

/// CLI roots whose output uses explicit writes, so they expect no print lint.
const PRINTLESS_ROOTS: &[&str] = &[
    "crates/app/vlied/src/main.rs",
    "crates/tools/vlie-bench/src/main.rs",
    "crates/tools/vlie-oracle/src/main.rs",
    "crates/tools/vlie-source-conformance-corpus/src/main.rs",
    "src/main.rs",
];

const REQUIRED_DISALLOWED_TYPES: &[&str] = &[
    "std::collections::HashMap",
    "std::collections::HashSet",
    "std::sync::Mutex",
    "std::sync::RwLock",
];

fn read_toml_at(path: &Path) -> toml::Table {
    let raw = std::fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    toml::from_str(&raw).unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()))
}

fn read_toml(rel: &str) -> toml::Table {
    read_toml_at(&workspace_root().join(rel))
}

fn missing_denied_clippy_lints(manifest: &toml::Table) -> Vec<String> {
    let Some(clippy) = manifest
        .get("workspace")
        .and_then(|v| v.get("lints"))
        .and_then(|v| v.get("clippy"))
        .and_then(toml::Value::as_table)
    else {
        return vec!["[workspace.lints.clippy] table must exist in root Cargo.toml".to_owned()];
    };
    let mut violations = Vec::new();
    for &lint in REQUIRED_DENIED_LINTS {
        if clippy.get(lint).and_then(toml::Value::as_str) != Some("deny") {
            violations.push(format!("[workspace.lints.clippy].{lint} must be \"deny\""));
        }
    }
    violations
}

#[test]
fn workspace_manifest_denies_required_clippy_lints() {
    let manifest = read_toml("Cargo.toml");
    let violations = missing_denied_clippy_lints(&manifest);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

fn has_workspace_lints(doc: &toml::Table) -> bool {
    doc.get("lints")
        .and_then(|v| v.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

fn missing_workspace_lint_inheritance(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let root_doc = read_toml_at(&root.join("Cargo.toml"));
    if !has_workspace_lints(&root_doc) {
        violations.push("root Cargo.toml must declare `[lints] workspace = true`".to_owned());
    }
    let Some(members) = root_doc
        .get("workspace")
        .and_then(|v| v.get("members"))
        .and_then(toml::Value::as_array)
    else {
        violations.push("[workspace].members must be an array".to_owned());
        return violations;
    };
    for member in members {
        let rel = member
            .as_str()
            .expect("workspace member entry must be a string");
        let manifest = read_toml_at(&root.join(rel).join("Cargo.toml"));
        if !has_workspace_lints(&manifest) {
            violations.push(format!(
                "{rel}/Cargo.toml must declare `[lints] workspace = true`"
            ));
        }
    }
    violations
}

#[test]
fn every_workspace_package_inherits_workspace_lints() {
    let violations = missing_workspace_lint_inheritance(workspace_root());
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

fn clippy_toml_violations(config: &toml::Table) -> Vec<String> {
    let mut violations = Vec::new();
    if config
        .get("allow-unwrap-in-tests")
        .and_then(toml::Value::as_bool)
        != Some(true)
    {
        violations.push("clippy.toml must set allow-unwrap-in-tests = true".to_owned());
    }
    if config
        .get("allow-print-in-tests")
        .and_then(toml::Value::as_bool)
        != Some(true)
    {
        violations.push("clippy.toml must set allow-print-in-tests = true".to_owned());
    }
    if config
        .get("enum-variant-size-threshold")
        .and_then(toml::Value::as_integer)
        != Some(128)
    {
        violations.push("clippy.toml must set enum-variant-size-threshold = 128".to_owned());
    }

    match config
        .get("disallowed-methods")
        .and_then(toml::Value::as_array)
    {
        None => violations.push("clippy.toml must define disallowed-methods".to_owned()),
        Some(entries) => {
            let methods: BTreeSet<&str> = entries
                .iter()
                .filter_map(|entry| entry.get("path").and_then(toml::Value::as_str))
                .collect();
            if !methods.contains("vlie_type_model::kind::Type::new_raw") {
                violations
                    .push("clippy.toml must keep Type::new_raw in disallowed-methods".to_owned());
            }
            if !methods.contains("vlie_salsa::interned::TypeId::new_raw") {
                violations
                    .push("clippy.toml must keep TypeId::new_raw in disallowed-methods".to_owned());
            }
            for &path in REQUIRED_DISALLOWED_METHODS {
                if !methods.contains(path) {
                    violations.push(format!("clippy.toml disallowed-methods must ban {path}"));
                }
            }
        }
    }

    match config
        .get("disallowed-types")
        .and_then(toml::Value::as_array)
    {
        None => violations.push("clippy.toml must define disallowed-types".to_owned()),
        Some(entries) => {
            let types: BTreeSet<&str> = entries
                .iter()
                .filter_map(|entry| entry.get("path").and_then(toml::Value::as_str))
                .collect();
            for &path in REQUIRED_DISALLOWED_TYPES {
                if !types.contains(path) {
                    violations.push(format!("clippy.toml disallowed-types must ban {path}"));
                }
            }
        }
    }

    violations
}

#[test]
fn clippy_toml_configures_thresholds_and_disallowed_types() {
    let config = read_toml("clippy.toml");
    let violations = clippy_toml_violations(&config);
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

#[test]
fn workspace_lint_and_clippy_config_checks_reject_missing_settings() {
    let empty: toml::Table = toml::from_str("").unwrap();
    assert_eq!(missing_denied_clippy_lints(&empty).len(), 1);

    let mut full_lints = toml::Table::new();
    for &lint in REQUIRED_DENIED_LINTS {
        full_lints.insert(lint.to_owned(), toml::Value::String("deny".to_owned()));
    }
    let mut lints_section = toml::Table::new();
    lints_section.insert("clippy".to_owned(), toml::Value::Table(full_lints));
    let mut ws_section = toml::Table::new();
    ws_section.insert("lints".to_owned(), toml::Value::Table(lints_section));
    let mut full_manifest = toml::Table::new();
    full_manifest.insert("workspace".to_owned(), toml::Value::Table(ws_section));
    assert!(missing_denied_clippy_lints(&full_manifest).is_empty());

    // Lowering a required lint from "deny" to "warn" is rejected.
    full_manifest
        .get_mut("workspace")
        .and_then(toml::Value::as_table_mut)
        .and_then(|t| t.get_mut("lints"))
        .and_then(toml::Value::as_table_mut)
        .and_then(|t| t.get_mut("clippy"))
        .and_then(toml::Value::as_table_mut)
        .unwrap()
        .insert(
            "unwrap_used".to_owned(),
            toml::Value::String("warn".to_owned()),
        );
    let lowered = missing_denied_clippy_lints(&full_manifest);
    assert_eq!(lowered.len(), 1, "{lowered:?}");
    assert!(lowered[0].contains("unwrap_used"));

    // Workspace lint inheritance rejects missing `[lints] workspace = true`.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("crates/good")).unwrap();
    std::fs::create_dir_all(root.join("crates/bad")).unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/good\", \"crates/bad\"]\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/good/Cargo.toml"),
        "[package]\nname = \"good\"\nversion = \"0.1.0\"\n\n[lints]\nworkspace = true\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/bad/Cargo.toml"),
        "[package]\nname = \"bad\"\nversion = \"0.1.0\"\n\n[lints]\nworkspace = false\n",
    )
    .unwrap();
    let inherit_errs = missing_workspace_lint_inheritance(root);
    assert_eq!(inherit_errs.len(), 2, "{inherit_errs:?}");
    assert!(inherit_errs.iter().any(|v| v.contains("root Cargo.toml")));
    assert!(
        inherit_errs
            .iter()
            .any(|v| v.contains("crates/bad/Cargo.toml"))
    );

    // clippy.toml check rejects wrong threshold and missing disallowed entries.
    let bad_clippy: toml::Table = toml::from_str(
        "allow-unwrap-in-tests = false\n\
         allow-print-in-tests = true\n\
         enum-variant-size-threshold = 256\n\
         disallowed-methods = []\n\
         disallowed-types = []\n",
    )
    .unwrap();
    let clippy_errs = clippy_toml_violations(&bad_clippy);
    assert!(
        clippy_errs
            .iter()
            .any(|v| v.contains("allow-unwrap-in-tests"))
    );
    assert!(
        clippy_errs
            .iter()
            .any(|v| v.contains("enum-variant-size-threshold"))
    );
    assert!(clippy_errs.iter().any(|v| v.contains("Type::new_raw")));
    assert!(
        clippy_errs
            .iter()
            .any(|v| v.contains("slice::get_unchecked"))
    );
    assert!(
        clippy_errs
            .iter()
            .any(|v| v.contains("std::collections::HashMap"))
    );
}

/// The workspace members' directory paths, relative to the workspace root.
fn member_dirs(root_manifest: &toml::Table) -> Vec<String> {
    root_manifest
        .get("workspace")
        .and_then(|v| v.get("members"))
        .and_then(toml::Value::as_array)
        .expect("[workspace].members must be an array")
        .iter()
        .map(|member| {
            member
                .as_str()
                .expect("workspace member entry must be a string")
                .to_owned()
        })
        .collect()
}

/// The workspace members' manifest paths, relative to the workspace root,
/// with the root package's own first.
fn member_manifests() -> Vec<String> {
    let root = read_toml("Cargo.toml");
    std::iter::once("Cargo.toml".to_owned())
        .chain(
            member_dirs(&root)
                .into_iter()
                .map(|rel| format!("{rel}/Cargo.toml")),
        )
        .collect()
}

/// Only command-line programs' crate roots may expect the print
/// lints: a library, a test harness or a helper module that prints would
/// write into `vlie lsp`'s protocol stream or a client's stderr pipe.
#[test]
fn print_lint_expectations_stay_in_the_cli_roots() {
    let root = workspace_root();
    let root_manifest = read_toml("Cargo.toml");
    let files = scan::workspace_rust_files(root, &member_dirs(&root_manifest));

    let expecting: BTreeSet<String> = files
        .iter()
        .filter(|path| scan::has_print_lint_attribute(&sources::read(path)))
        .map(|path| {
            path.strip_prefix(root)
                .expect("a scanned file lies under the workspace root")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    let expected: BTreeSet<String> = CLI_ROOTS.iter().map(|&root| root.to_owned()).collect();
    assert_eq!(expecting, expected);
}

/// Only the crate-root `fn main` of a CLI binary may call `std::process::exit`
/// (`REQ-6213`, `SPC-0100`). `clippy::exit` skips `impl` and `trait` methods
/// and permits `fn main` in non-root modules, so this static scan closes both
/// gaps across every workspace Rust source file.
#[test]
fn process_exit_stays_in_cli_root_fn_main() {
    let root = workspace_root();
    let root_manifest = read_toml("Cargo.toml");
    let cli_roots: BTreeSet<&str> = CLI_ROOTS.iter().chain(PRINTLESS_ROOTS).copied().collect();
    let files = scan::workspace_rust_files(root, &member_dirs(&root_manifest));

    let mut violations = Vec::new();
    let mut scanned_roots = 0;
    for path in &files {
        let rel = path
            .strip_prefix(root)
            .expect("a scanned file lies under the workspace root")
            .to_string_lossy()
            .replace('\\', "/");
        let source = sources::read(path);
        let is_binary_root = cli_roots.contains(rel.as_str());
        scanned_roots += usize::from(is_binary_root);
        for line in scan::non_main_process_exits(&source, is_binary_root) {
            violations.push(format!(
                "{rel}:{line}: `std::process::exit` is permitted only directly inside `fn main` of a CLI binary root"
            ));
        }
    }
    assert_eq!(scanned_roots, cli_roots.len(), "a CLI root was not scanned");
    assert!(
        violations.is_empty(),
        "forbidden `std::process::exit` calls outside CLI `fn main`:\n{}",
        violations.join("\n")
    );
}

fn resolved_package_name<'a>(
    key: &'a str,
    value: &'a toml::Value,
    workspace_deps: Option<&'a toml::Table>,
) -> &'a str {
    if let Some(table) = value.as_table() {
        if let Some(pkg) = table.get("package").and_then(toml::Value::as_str) {
            return pkg;
        }
        if table.get("workspace").and_then(toml::Value::as_bool) == Some(true)
            && let Some(ws_entry) = workspace_deps.and_then(|deps| deps.get(key))
            && let Some(pkg) = ws_entry
                .as_table()
                .and_then(|t| t.get("package"))
                .and_then(toml::Value::as_str)
        {
            return pkg;
        }
    }
    key
}

fn check_dep_table_for_log(
    manifest: &str,
    section: &str,
    deps: &toml::Table,
    workspace_deps: Option<&toml::Table>,
    violations: &mut Vec<String>,
) {
    for (key, value) in deps {
        if resolved_package_name(key, value, workspace_deps) == "log" {
            violations.push(format!(
                "{manifest} [{section}] depends on `log` (key `{key}`); log through `tracing`"
            ));
        }
    }
}

/// Every dependency on the `log` crate declared in `doc` — across top-level
/// `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`,
/// `[workspace.dependencies]`, target-specific `[target.<cfg>.*-dependencies]`
/// tables, and renamed `{ package = "log", ... }` entries (`REQ-8876`).
fn manifest_log_dependencies(
    manifest: &str,
    doc: &toml::Table,
    workspace_deps: Option<&toml::Table>,
) -> Vec<String> {
    const DEP_TABLES: &[&str] = &["dependencies", "dev-dependencies", "build-dependencies"];
    let mut violations = Vec::new();

    if let Some(ws_deps) = doc
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table)
    {
        check_dep_table_for_log(
            manifest,
            "workspace.dependencies",
            ws_deps,
            Some(ws_deps),
            &mut violations,
        );
    }

    for &table in DEP_TABLES {
        if let Some(deps) = doc.get(table).and_then(toml::Value::as_table) {
            check_dep_table_for_log(manifest, table, deps, workspace_deps, &mut violations);
        }
    }

    if let Some(targets) = doc.get("target").and_then(toml::Value::as_table) {
        for (cfg, target_doc) in targets {
            let Some(target_table) = target_doc.as_table() else {
                continue;
            };
            for &table in DEP_TABLES {
                if let Some(deps) = target_table.get(table).and_then(toml::Value::as_table) {
                    let section = format!("target.{cfg}.{table}");
                    check_dep_table_for_log(
                        manifest,
                        &section,
                        deps,
                        workspace_deps,
                        &mut violations,
                    );
                }
            }
        }
    }

    violations
}

/// Libraries log through `tracing` alone, so one subscriber sees every
/// record; a `log` dependency would send records nowhere (`REQ-8876`).
#[test]
fn no_workspace_package_depends_on_log() {
    let root = read_toml("Cargo.toml");
    let workspace_deps = root
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table);

    let mut violations = Vec::new();
    for manifest in member_manifests() {
        let doc = read_toml(&manifest);
        violations.extend(manifest_log_dependencies(&manifest, &doc, workspace_deps));
    }
    assert!(
        violations.is_empty(),
        "forbidden `log` dependencies found:\n{}",
        violations.join("\n")
    );
}

#[test]
fn log_dependency_check_catches_target_tables_and_renamed_packages() {
    let parse = |raw: &str| -> toml::Table { toml::from_str(raw).unwrap() };

    let target_dep = parse(
        r#"
        [target.'cfg(unix)'.dependencies]
        log = "0.4"

        [target.x86_64-pc-windows-msvc.dev-dependencies]
        legacy_log = { package = "log", version = "0.4" }
        "#,
    );
    let found = manifest_log_dependencies("scratch/Cargo.toml", &target_dep, None);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found
            .iter()
            .any(|v| v.contains("cfg(unix)") && v.contains("key `log`"))
    );
    assert!(
        found
            .iter()
            .any(|v| v.contains("x86_64-pc-windows-msvc") && v.contains("key `legacy_log`"))
    );

    let ws_root = parse(
        r#"
        [workspace.dependencies]
        renamed_logger = { package = "log", version = "0.4" }
        "#,
    );
    let ws_deps = ws_root["workspace"]["dependencies"].as_table();
    let ws_found = manifest_log_dependencies("Cargo.toml", &ws_root, ws_deps);
    assert_eq!(ws_found.len(), 1, "{ws_found:?}");

    let member_inheriting_renamed = parse(
        r#"
        [build-dependencies]
        renamed_logger = { workspace = true }
        "#,
    );
    let member_found =
        manifest_log_dependencies("crates/foo/Cargo.toml", &member_inheriting_renamed, ws_deps);
    assert_eq!(member_found.len(), 1, "{member_found:?}");

    // A dependency key named `log` that resolves to a different package is not `log`.
    let unrelated = parse(
        r#"
        [dependencies]
        log = { package = "fast-math-log", version = "1.0" }
        "#,
    );
    assert!(
        manifest_log_dependencies("crates/math/Cargo.toml", &unrelated, None).is_empty(),
        "key `log` resolving to another package must not be flagged as crate `log`"
    );
}

#[test]
fn print_lint_scanner_matches_attributes_and_ignores_comments_and_literals() {
    // Comments and string literals must never match.
    assert!(!scan::has_print_lint_attribute(
        "// #[expect(clippy::print_stdout, reason = \"comment\")]\nfn f() {}\n"
    ));
    assert!(!scan::has_print_lint_attribute(
        "/* outer /* #![expect(clippy::print_stderr, reason = \"nested\")] */ */\n"
    ));
    assert!(!scan::has_print_lint_attribute(
        "#[doc = \"#![expect(clippy::print_stdout)]\"]\nconst S: &str = r#\"#[allow(clippy::print_stderr)]\"#;\n"
    ));

    // Real inner, outer, multi-line, cfg_attr, and post-byte-char attributes match.
    assert!(scan::has_print_lint_attribute(
        "#![expect(\n    clippy::print_stdout,\n    reason = \"cli\"\n)]\n"
    ));
    assert!(scan::has_print_lint_attribute(
        "const Q: u8 = b'\"';\n#[expect(clippy::print_stderr, reason = \"cli\")]\nfn p() {}\n"
    ));
    assert!(scan::has_print_lint_attribute(
        "#[cfg_attr(test, allow(clippy::print_stdout))]\nfn t() {}\n"
    ));

    // A character literal of several bytes ends where it ends: what follows
    // is code again, so the attribute in the string after it isn't one.
    for quoted in ["'é'", "'—'", "'😀'", "'\\''", "'\\u{e9}'", "'\"'"] {
        assert!(
            !scan::has_print_lint_attribute(&format!(
                "const C: char = {quoted};\nconst S: &str = \"#[expect(clippy::print_stdout)]\";\n"
            )),
            "{quoted}"
        );
        assert!(
            scan::has_print_lint_attribute(&format!(
                "const C: char = {quoted};\n#[expect(clippy::print_stdout)]\nfn f<'a>(_: &'a str) {{}}\n"
            )),
            "{quoted}"
        );
    }
}

#[test]
fn the_source_scan_skips_caches_build_output_and_fixtures() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let write = |path: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "fn ok() {}\n").unwrap();
        path
    };
    for skipped in [
        "tests/.cache/third_party/cached.rs",
        "tests/target/debug/gen.rs",
        "tests/projects/a/fixture.rs",
    ] {
        write(skipped);
    }
    // A directory with the name of a fixture tree elsewhere holds sources.
    let kept = [
        "src/main.rs",
        "tests/it/projects/real.rs",
        "crates/a/build.rs",
        "crates/a/src/lib.rs",
    ]
    .map(write);
    assert_eq!(
        scan::workspace_rust_files(root, &["crates/a".to_owned()]),
        kept
    );
}

#[test]
fn process_exit_scanner_catches_impl_methods_helpers_and_aliases() {
    // Crate-root `fn main` in a CLI binary root (including nested control-flow
    // blocks and `-> impl Termination`) may call `std::process::exit`.
    let allowed_main = r#"
mod bench;
#[expect(clippy::exit, reason = "test")]
fn main() -> impl std::process::Termination {
    // std::process::exit(99) in comment and "std::process::exit(99)" in string
    if false {
        std::process::exit(2);
    }
    libtest_mimic_conclusion().exit();
}
"#;
    assert_eq!(
        scan::non_main_process_exits(allowed_main, true),
        Vec::<usize>::new()
    );

    // The exact same `fn main` in a non-root module is rejected.
    assert_eq!(scan::non_main_process_exits(allowed_main, false), vec![7]);

    // `impl` methods (such as `Allowlist::load`), `trait` default methods,
    // `impl` methods named `main`, nested functions inside `fn main`, and
    // aliased imports are all flagged with exact 1-based line numbers.
    let disallowed = r#"
use std::{io, process::{self as proc_mod, exit as bail_exit}};

struct Allowlist;
impl Allowlist {
    fn load() {
        std::process::exit(1);
    }
    fn main() {
        proc_mod::exit(2);
    }
}

fn main() {
    fn inner_helper() {
        bail_exit(3);
    }
    std::process::exit(0);
}
"#;
    assert_eq!(
        scan::non_main_process_exits(disallowed, true),
        vec![7, 10, 16]
    );
}
