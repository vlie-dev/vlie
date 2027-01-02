// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use vlie_core::ContentHash;
use vlie_extension_starlark::manifest::MAX_SOURCE_BYTES;
use vlie_project_model::Config;
use vlie_workspace_extensions::{
    ExtensionTrust, RuleOrigin, collect_rule_files, collect_rule_files_from_config, load_rule_file,
};

fn write_file(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, content).unwrap();
}

/// REQ-8894, REQ-1433: `.star` files in `.vlie/rules/` and a configured
/// second directory are discovered in directory and path order, and load
/// directly from source with no manifest or build step.
#[test]
fn discovers_default_and_configured_rule_dirs_in_order_and_loads_without_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    write_file(root, ".vlie/rules/b.star", "RULE = 'b'\n");
    write_file(root, ".vlie/rules/a.star", "RULE = 'a'\n");
    write_file(root, ".vlie/rules/nested/c.star", "RULE = 'c'\n");
    write_file(root, ".vlie/rules/README.md", "ignored\n");
    write_file(root, "team-rules/z.star", "RULE = 'z'\n");
    write_file(root, "team-rules/m.star", "RULE = 'm'\n");

    let config = vlie_project_model::parse(
        "[starlark]\nrule_dirs = [\".vlie/rules\", \"team-rules\"]\n",
        Path::new(".vlie.toml"),
    )
    .unwrap();

    let collected = collect_rule_files_from_config(root, &config, ExtensionTrust::Trusted);
    assert!(collected.refused.is_empty(), "{:?}", collected.refused);
    assert!(collected.skipped.is_empty());

    let paths: Vec<PathBuf> = collected.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(
        paths,
        vec![
            PathBuf::from(".vlie/rules/a.star"),
            PathBuf::from(".vlie/rules/b.star"),
            PathBuf::from(".vlie/rules/nested/c.star"),
            PathBuf::from("team-rules/m.star"),
            PathBuf::from("team-rules/z.star"),
        ]
    );

    for file in &collected.files {
        assert_eq!(file.origin, RuleOrigin::User);
        assert_eq!(file.content_hash, ContentHash::of(&file.text));
        let loaded = load_rule_file(file).expect("rule file loads without manifest");
        assert_eq!(loaded.exported_names(), vec!["RULE"]);
    }
}

/// REQ-8894: an unset `[starlark].rule_dirs` defaults to `.vlie/rules`.
#[test]
fn default_rule_dir_is_discovered_without_config_override() {
    let tmp = tempfile::tempdir().unwrap();
    write_file(tmp.path(), ".vlie/rules/check.star", "NAME = 'check'\n");

    let collected =
        collect_rule_files_from_config(tmp.path(), &Config::default(), ExtensionTrust::Trusted);
    assert!(collected.refused.is_empty());
    assert_eq!(collected.files.len(), 1);
    assert_eq!(
        collected.files[0].path,
        PathBuf::from(".vlie/rules/check.star")
    );
    assert_eq!(collected.files[0].origin, RuleOrigin::User);
    assert_eq!(collected.files[0].text.as_ref(), "NAME = 'check'\n");
}

#[test]
fn untrusted_workspace_skips_user_rule_files_unread() {
    let tmp = tempfile::tempdir().unwrap();
    write_file(tmp.path(), ".vlie/rules/untrusted.star", "X = 1\n");

    let collected =
        collect_rule_files_from_config(tmp.path(), &Config::default(), ExtensionTrust::Untrusted);
    assert!(collected.files.is_empty());
    assert!(collected.refused.is_empty());
    assert_eq!(
        collected.skipped,
        vec![PathBuf::from(".vlie/rules/untrusted.star")]
    );
}

#[test]
fn overlapping_rule_dirs_are_deduplicated_in_first_seen_order() {
    let tmp = tempfile::tempdir().unwrap();
    write_file(tmp.path(), ".vlie/rules/a.star", "X = 1\n");
    write_file(tmp.path(), ".vlie/rules/sub/b.star", "X = 2\n");

    let collected = collect_rule_files(
        tmp.path(),
        &[
            PathBuf::from(".vlie/rules/sub"),
            PathBuf::from(".vlie/rules"),
        ],
        ExtensionTrust::Trusted,
    );
    let paths: Vec<PathBuf> = collected.files.iter().map(|f| f.path.clone()).collect();
    assert_eq!(
        paths,
        vec![
            PathBuf::from(".vlie/rules/sub/b.star"),
            PathBuf::from(".vlie/rules/a.star"),
        ]
    );
}

#[test]
fn missing_rule_dir_is_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let collected =
        collect_rule_files_from_config(tmp.path(), &Config::default(), ExtensionTrust::Trusted);
    assert!(collected.files.is_empty());
    assert!(collected.refused.is_empty());
    assert!(collected.skipped.is_empty());
}

#[test]
fn unsafe_and_non_directory_rule_dirs_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    write_file(tmp.path(), "not-a-dir", "plain file\n");

    let collected = collect_rule_files(
        tmp.path(),
        &[
            PathBuf::from("../outside"),
            PathBuf::from("/etc/rules"),
            PathBuf::from("not-a-dir"),
        ],
        ExtensionTrust::Trusted,
    );
    assert!(collected.files.is_empty());
    let refused_paths: Vec<PathBuf> = collected.refused.iter().map(|r| r.path.clone()).collect();
    assert_eq!(
        refused_paths,
        vec![
            PathBuf::from("../outside"),
            PathBuf::from("/etc/rules"),
            PathBuf::from("not-a-dir"),
        ]
    );
}

#[test]
fn oversized_and_non_utf8_rule_files_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let rules_dir = tmp.path().join(".vlie/rules");
    std::fs::create_dir_all(&rules_dir).unwrap();
    std::fs::write(
        rules_dir.join("big.star"),
        format!("#{}\n", "x".repeat(MAX_SOURCE_BYTES)),
    )
    .unwrap();
    std::fs::write(rules_dir.join("binary.star"), [0xff_u8, 0xfe, 0x00]).unwrap();
    write_file(tmp.path(), ".vlie/rules/good.star", "OK = 1\n");

    let collected =
        collect_rule_files_from_config(tmp.path(), &Config::default(), ExtensionTrust::Trusted);
    assert_eq!(collected.files.len(), 1);
    assert_eq!(
        collected.files[0].path,
        PathBuf::from(".vlie/rules/good.star")
    );
    let refused_paths: Vec<PathBuf> = collected.refused.iter().map(|r| r.path.clone()).collect();
    assert_eq!(
        refused_paths,
        vec![
            PathBuf::from(".vlie/rules/big.star"),
            PathBuf::from(".vlie/rules/binary.star"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn symlinks_for_files_subdirectories_and_rule_dirs_are_refused() {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write_file(outside.path(), "secret.star", "X = 1\n");
    write_file(outside.path(), "shared/team.star", "Y = 2\n");

    // Symlinked `.star` file and symlinked subdirectory inside `.vlie/rules`.
    std::fs::create_dir_all(tmp.path().join(".vlie/rules")).unwrap();
    symlink(
        outside.path().join("secret.star"),
        tmp.path().join(".vlie/rules/link.star"),
    )
    .unwrap();
    symlink(
        outside.path().join("shared"),
        tmp.path().join(".vlie/rules/shared"),
    )
    .unwrap();

    // A rule directory that is itself a symlink, and one that passes
    // through a symlinked parent directory.
    symlink(outside.path().join("shared"), tmp.path().join("linked-dir")).unwrap();
    symlink(outside.path(), tmp.path().join("linked-parent")).unwrap();

    let collected = collect_rule_files(
        tmp.path(),
        &[
            PathBuf::from(".vlie/rules"),
            PathBuf::from("linked-dir"),
            PathBuf::from("linked-parent/shared"),
        ],
        ExtensionTrust::Trusted,
    );
    assert!(collected.files.is_empty());
    let refused_paths: Vec<PathBuf> = collected.refused.iter().map(|r| r.path.clone()).collect();
    assert_eq!(
        refused_paths,
        vec![
            PathBuf::from(".vlie/rules/link.star"),
            PathBuf::from(".vlie/rules/shared"),
            PathBuf::from("linked-dir"),
            PathBuf::from("linked-parent/shared"),
        ]
    );
}

#[test]
fn curdir_and_plain_rule_dir_entries_deduplicate() {
    let tmp = tempfile::tempdir().unwrap();
    write_file(tmp.path(), ".vlie/rules/a.star", "X = 1\n");
    let collected = collect_rule_files(
        tmp.path(),
        &[PathBuf::from("./.vlie/rules"), PathBuf::from(".vlie/rules")],
        ExtensionTrust::Trusted,
    );
    assert!(collected.refused.is_empty(), "{:?}", collected.refused);
    assert_eq!(collected.files.len(), 1);
    assert_eq!(
        collected.files[0].path.as_os_str(),
        Path::new(".vlie/rules/a.star").as_os_str(),
        "leading CurDir must be normalized out of returned relative path"
    );
}

#[test]
fn rule_loading_checks_syntax_and_sandbox_on_owned_source() {
    use std::sync::Arc;
    use vlie_workspace_extensions::DiscoveredRuleFile;

    for (source, valid) in [
        ("RULE = 'ok'\n", true),
        ("RULE = (\n", false),
        ("load('outside.star', 'RULE')\n", false),
    ] {
        let file = DiscoveredRuleFile {
            path: PathBuf::from("rule.star"),
            text: Arc::from(source),
            content_hash: ContentHash::of(source),
            origin: RuleOrigin::User,
        };
        let loaded = load_rule_file(&file);
        assert_eq!(loaded.is_ok(), valid, "{source}");
        if let Ok(loaded) = loaded {
            assert_eq!(loaded.exported_names(), ["RULE"]);
        }
    }
}
