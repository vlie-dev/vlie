// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guard: every manual `SalsaValue` opt-out names its blocker, and
//! `vlie-common` stays free of Salsa.
//!
//! A value Salsa retains across revisions implements `SalsaValue`, whose
//! derive checks structurally that no field borrows storage a later revision
//! could replace (REQ-1046). Three attribute forms switch that check off by
//! hand: `unsafe(non_salsa_values)` on a tracked function or struct, and
//! `#[salsa_value(unsafe(prove_safe_to_retain_manually))]` or
//! `#[salsa_value(unsafe(prove(...)))]` on a field. Each is permitted only
//! where the derive is impossible, and only with a `// SAFETY:` comment that
//! names the type blocking it (REQ-1040). This guard finds every such form
//! under `crates/`, reading past comments and string literals, and fails on
//! one whose comment is missing, empty, a bare reference to another opt-out,
//! or names no type in backticks. It pins no count, so an opt-out a reshaped
//! query no longer needs simply disappears from the scan.
//!
//! The deriving types reach Salsa through `vlie-salsa` and the crates above
//! it, never through `vlie-common`, which the second test keeps free of any
//! `salsa` dependency in every dependency table (REQ-1047). See
//! `project/specs/SPC-0110-salsa-query-database.md` for the rule.

mod fixtures;
mod manifest;
mod scan;

use std::fs;
use std::path::{Path, PathBuf};

use manifest::{parse_manifest, salsa_dependencies};
use scan::audit;

fn workspace_crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/ is the parent of this crate")
        .to_path_buf()
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries =
        fs::read_dir(dir).unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("cannot read an entry of {}: {e}", dir.display()))
            .path();
        if path.is_dir() {
            // `target/` can appear under a crate directory; never walk it.
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn every_salsa_value_opt_out_names_its_blocker() {
    let root = workspace_crates();
    let mut sources = Vec::new();
    rust_sources(&root, &mut sources);
    sources.sort();
    assert!(
        !sources.is_empty(),
        "found no Rust sources under {}; the guard would pass vacuously",
        root.display()
    );

    let mut report = Vec::new();
    for path in &sources {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let shown = path.strip_prefix(&root).unwrap_or(path).display();
        for f in audit(&text).0 {
            report.push(format!(
                "  - crates/{shown}:{}: `{}` (`unsafe({})`) {}",
                f.line,
                f.item,
                f.opt_out,
                f.problem.describe()
            ));
        }
    }

    assert!(
        report.is_empty(),
        "{} `SalsaValue` opt-out(s) lack a specific `// SAFETY:` blocker:\n{}\n\n\
         Derive `salsa::SalsaValue` for the value instead where you can. Where \
         a field type makes the derive impossible, put a `// SAFETY:` comment \
         directly above the attribute (doc comments and other attributes may sit \
         between) that names the blocking type in backticks, such as \
         `la_arena::Idx<T>` or `SmolStr`, and says why the value still holds no \
         borrow a later revision could invalidate (REQ-1040).",
        report.len(),
        report.join("\n")
    );
}

#[test]
fn vlie_common_does_not_depend_on_salsa() {
    let crates = workspace_crates();
    let manifest = parse_manifest(&crates.join("vlie-common/Cargo.toml"));
    let workspace = parse_manifest(
        &crates
            .parent()
            .expect("the workspace root is the parent of crates/")
            .join("Cargo.toml"),
    );
    assert!(
        manifest.get("package").is_some(),
        "crates/vlie-common/Cargo.toml has no [package]; the guard would pass vacuously"
    );
    let found = salsa_dependencies(&manifest, &workspace);
    assert!(
        found.is_empty(),
        "crates/vlie-common/Cargo.toml depends on Salsa through {found:?}: the lowest \
         common crate stays free of `salsa` (REQ-1047), so a type it defines is \
         retained by Salsa as `'static` owned data, not through a derive there"
    );
}
