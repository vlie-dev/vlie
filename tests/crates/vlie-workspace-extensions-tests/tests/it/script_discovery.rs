// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use smol_str::SmolStr;
use vlie_extension_starlark::ExtensionOrigin;
use vlie_salsa::ExtensionHost as _;
use vlie_workspace_extensions::{
    CollectedScripts, ExtensionTrust, PROJECT_EXTENSIONS_DIR, collect_extensions, collect_scripts,
    list_scripts,
};

fn write(root: &Path, dir: &str, name: &str, entry: &str) {
    let dir = root.join(PROJECT_EXTENSIONS_DIR).join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let id = dir.file_name().unwrap().to_string_lossy().into_owned();
    std::fs::write(
        dir.join(vlie_extension_starlark::MANIFEST_FILE),
        format!(
            "[extension]\nid = \"{id}\"\nversion = \"1.0.0\"\napi = \">=2.0, <3.0\"\n\
             kinds = [\"script\"]\n\n[script]\nentry = \"main.star\"\nname = \"{name}\"\n\
             description = \"Counts\"\n"
        ),
    )
    .unwrap();
    std::fs::write(dir.join("main.star"), entry).unwrap();
}

fn names(found: &CollectedScripts) -> Vec<&str> {
    found.scripts.keys().map(SmolStr::as_str).collect()
}

const ENTRY: &str = "def main(args):\n    return 1\n";

/// REQ-0792: an untrusted workspace's scripts are skipped unread, and
/// trust lists them beside the bundled one.
#[test]
fn a_workspace_script_is_listed_only_in_a_trusted_workspace() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "one", "count", ENTRY);
    let untrusted = collect_scripts(root.path(), ExtensionTrust::Untrusted);
    assert_eq!(
        names(&untrusted),
        ["deprecated-callers", "replace-deprecated-call"]
    );
    assert_eq!(untrusted.skipped.len(), 1);
    let trusted = collect_scripts(root.path(), ExtensionTrust::Trusted);
    assert_eq!(
        names(&trusted),
        ["count", "deprecated-callers", "replace-deprecated-call"]
    );
    assert_eq!(trusted.skipped, Vec::<PathBuf>::new());
    // The plugin collector leaves the script alone.
    let plugins = collect_extensions(root.path(), ExtensionTrust::Trusted);
    assert_eq!(plugins.refused, Vec::new());
    let bundled = vlie_extension_starlark::StarlarkHost::bundled_sources();
    assert_eq!(plugins.host.extensions().len(), bundled.len());
}

#[test]
fn transform_discovery_preserves_preconditions() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "one", "count", ENTRY);
    let path = root
        .path()
        .join(PROJECT_EXTENSIONS_DIR)
        .join("one")
        .join(vlie_extension_starlark::MANIFEST_FILE);
    let manifest = std::fs::read_to_string(&path)
        .unwrap()
        .replace("kinds = [\"script\"]", "kinds = [\"transform\"]")
        .replace(
            "[script]",
            "[transform]\napplies_to = [\"com.acme.Clock.now\"]",
        );
    std::fs::write(path, manifest).unwrap();
    let scripts = collect_scripts(root.path(), ExtensionTrust::Trusted);
    assert!(scripts.refused.is_empty());
    assert_eq!(
        scripts.scripts["count"]
            .manifest
            .applies_to
            .as_ref()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(scripts.scripts["count"].entry.as_ref(), ENTRY);
    assert!(
        !collect_scripts(root.path(), ExtensionTrust::Untrusted)
            .scripts
            .contains_key("count")
    );
}

#[test]
fn script_and_transform_are_discovered_from_one_extension() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "one", "count", ENTRY);
    let dir = root.path().join(PROJECT_EXTENSIONS_DIR).join("one");
    let path = dir.join(vlie_extension_starlark::MANIFEST_FILE);
    let manifest = std::fs::read_to_string(&path).unwrap().replace(
        "kinds = [\"script\"]",
        "kinds = [\"script\", \"transform\"]",
    ) + r#"
[transform]
entry = "transform.star"
name = "transform-count"
description = "Transforms files."
applies_to = ["p.Clock.now"]
"#;
    let transform_entry = "def main(args):\n    return 2\n";
    std::fs::write(path, manifest).unwrap();
    std::fs::write(dir.join("transform.star"), transform_entry).unwrap();
    let scripts = collect_scripts(root.path(), ExtensionTrust::Trusted);
    assert!(scripts.refused.is_empty());
    assert_eq!(
        names(&scripts),
        [
            "count",
            "deprecated-callers",
            "replace-deprecated-call",
            "transform-count"
        ]
    );
    assert_eq!(scripts.scripts["count"].entry.as_ref(), ENTRY);
    assert!(scripts.scripts["count"].manifest.applies_to.is_none());
    assert_eq!(
        scripts.scripts["transform-count"].entry.as_ref(),
        transform_entry
    );
    assert!(
        scripts.scripts["transform-count"]
            .manifest
            .applies_to
            .is_some()
    );
}

/// Listing reads manifests alone, so a script whose entry is missing is
/// listed and an untrusted workspace's directories stay unread.
#[test]
fn a_listing_reads_no_entry_file() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "one", "count", ENTRY);
    let entry = root
        .path()
        .join(PROJECT_EXTENSIONS_DIR)
        .join("one/main.star");
    std::fs::remove_file(entry).unwrap();
    let listed = list_scripts(root.path(), ExtensionTrust::Trusted);
    assert_eq!(
        names(&listed),
        ["count", "deprecated-callers", "replace-deprecated-call"]
    );
    assert_eq!(listed.refused, Vec::new());
    let untrusted = list_scripts(root.path(), ExtensionTrust::Untrusted);
    assert_eq!(
        names(&untrusted),
        ["deprecated-callers", "replace-deprecated-call"]
    );
}

/// REQ-0796: a name calls one script, so a project script that takes a
/// bundled script's name or another project script's is refused.
#[test]
fn a_name_two_scripts_share_is_refused() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "a", "same", ENTRY);
    write(root.path(), "b", "same", ENTRY);
    write(root.path(), "c", "deprecated-callers", ENTRY);
    write(root.path(), "d", "broken", "def main(args:\n");
    let found = collect_scripts(root.path(), ExtensionTrust::Trusted);
    assert_eq!(
        names(&found),
        ["deprecated-callers", "replace-deprecated-call"]
    );
    assert_eq!(
        found.scripts["deprecated-callers"].origin,
        ExtensionOrigin::Bundled
    );
    assert_eq!(found.refused.len(), 4);
}

#[test]
fn duplicate_script_name_with_broken_entry_is_refused_in_both_list_and_collect() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "a", "dup-broken", ENTRY);
    write(root.path(), "b", "dup-broken", "def main(args:\n");

    let listed = list_scripts(root.path(), ExtensionTrust::Trusted);
    let collected = collect_scripts(root.path(), ExtensionTrust::Trusted);
    assert!(!listed.scripts.contains_key("dup-broken"));
    assert!(!collected.scripts.contains_key("dup-broken"));
    assert_eq!(listed.refused.len(), 2, "{:?}", listed.refused);
    assert_eq!(collected.refused.len(), 2, "{:?}", collected.refused);
}

#[test]
fn trusted_script_overrides_bundled_identity_even_with_a_new_name() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "deprecated-callers", "local-callers", ENTRY);
    let trusted = collect_scripts(root.path(), ExtensionTrust::Trusted);
    assert_eq!(
        names(&trusted),
        ["local-callers", "replace-deprecated-call"]
    );
    assert_eq!(trusted.scripts["local-callers"].entry.as_ref(), ENTRY);
    assert!(matches!(
        trusted.scripts["local-callers"].origin,
        ExtensionOrigin::Project(_)
    ));
    assert!(trusted.refused.is_empty());
    let untrusted = collect_scripts(root.path(), ExtensionTrust::Untrusted);
    assert_eq!(
        names(&untrusted),
        ["deprecated-callers", "replace-deprecated-call"]
    );
    assert_eq!(
        untrusted.scripts["deprecated-callers"].origin,
        ExtensionOrigin::Bundled
    );
}
