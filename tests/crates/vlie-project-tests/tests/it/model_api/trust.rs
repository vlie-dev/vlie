// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use vlie_project_model::trust::{
    TRUST_FILE_NAME, TrustError, is_workspace_trusted_in, list_trusted_workspaces_in,
    revoke_workspace_in, trust_workspace_in,
};

#[test]
fn trust_grant_lookup_list_and_revoke_roundtrip() {
    let cfg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();

    assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(
        list_trusted_workspaces_in(Some(cfg.path()))
            .unwrap()
            .is_empty()
    );

    let granted = trust_workspace_in(ws.path(), Some(cfg.path())).unwrap();
    assert!(is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(is_workspace_trusted_in(&granted, Some(cfg.path())));
    assert!(is_workspace_trusted_in(
        &granted,
        Some(&cfg.path().join("."))
    ));
    assert!(
        list_trusted_workspaces_in(Some(&cfg.path().join("missing")))
            .unwrap()
            .is_empty()
    );

    // Re-trusting updates in place without creating duplicates.
    trust_workspace_in(ws.path(), Some(cfg.path())).unwrap();
    let listed = list_trusted_workspaces_in(Some(cfg.path())).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].root, granted);
    assert!(listed[0].trusted_at.ends_with('Z'));

    assert!(revoke_workspace_in(ws.path(), Some(cfg.path())).unwrap());
    assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(!revoke_workspace_in(ws.path(), Some(cfg.path())).unwrap());
    let mut files: Vec<_> = fs::read_dir(cfg.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files, ["trust.lock", TRUST_FILE_NAME]);
}

/// Construct the spelling without normalizing parent components, including
/// under a Windows verbatim directory.
fn spelled_path(base: &std::path::Path, suffix: &str) -> std::path::PathBuf {
    let mut path = base.as_os_str().to_os_string();
    path.push(std::path::MAIN_SEPARATOR_STR);
    path.push(suffix.replace('/', std::path::MAIN_SEPARATOR_STR));
    std::path::PathBuf::from(path)
}

#[test]
fn trust_listing_refuses_a_parent_after_a_missing_directory() {
    let cfg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    trust_workspace_in(ws.path(), Some(cfg.path())).unwrap();
    let canonical = cfg.path().canonicalize().unwrap();
    for spelling in [cfg.path(), canonical.as_path()] {
        let invalid = spelled_path(spelling, "missing/..");
        assert!(matches!(
            list_trusted_workspaces_in(Some(&invalid)),
            Err(TrustError::Io(ref error)) if error.kind() == std::io::ErrorKind::InvalidInput
        ));
    }
}

#[test]
fn missing_config_dir_trusts_nothing_and_refuses_grant() {
    let ws = tempfile::tempdir().unwrap();
    assert!(!is_workspace_trusted_in(ws.path(), None));
    assert!(list_trusted_workspaces_in(None).unwrap().is_empty());
    assert!(matches!(
        trust_workspace_in(ws.path(), None),
        Err(TrustError::NoConfigDir)
    ));
    assert!(matches!(
        revoke_workspace_in(ws.path(), None),
        Err(TrustError::NoConfigDir)
    ));
}

#[test]
fn exact_root_only_nested_clone_and_sibling_clone_stay_untrusted() {
    let cfg = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let outer = base.path().join("outer");
    let nested = outer.join("nested-clone");
    let sibling = base.path().join("outer-second-clone");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&sibling).unwrap();

    trust_workspace_in(&outer, Some(cfg.path())).unwrap();
    assert!(is_workspace_trusted_in(&outer, Some(cfg.path())));
    assert!(
        !is_workspace_trusted_in(&nested, Some(cfg.path())),
        "a clone nested under a trusted root must need its own grant"
    );
    assert!(
        !is_workspace_trusted_in(&sibling, Some(cfg.path())),
        "a second clone of the same repository must need its own grant"
    );
}

#[cfg(unix)]
#[test]
fn symlink_to_untrusted_directory_is_untrusted_even_at_previously_trusted_path() {
    let cfg = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();
    let trusted_path = base.path().join("workspace");
    let untrusted_target = base.path().join("untrusted");
    fs::create_dir_all(&trusted_path).unwrap();
    fs::create_dir_all(&untrusted_target).unwrap();

    trust_workspace_in(&trusted_path, Some(cfg.path())).unwrap();
    assert!(is_workspace_trusted_in(&trusted_path, Some(cfg.path())));

    // Replace the trusted path with a symlink to an untrusted directory.
    fs::remove_dir(&trusted_path).unwrap();
    std::os::unix::fs::symlink(&untrusted_target, &trusted_path).unwrap();
    assert!(
        !is_workspace_trusted_in(&trusted_path, Some(cfg.path())),
        "a symlink pointing to an untrusted target must never inherit trust"
    );

    // Conversely, a symlink pointing to a trusted real target resolves to that target.
    let real_trusted = base.path().join("real-trusted");
    fs::create_dir_all(&real_trusted).unwrap();
    trust_workspace_in(&real_trusted, Some(cfg.path())).unwrap();
    let link_to_trusted = base.path().join("link-to-trusted");
    std::os::unix::fs::symlink(&real_trusted, &link_to_trusted).unwrap();
    assert!(is_workspace_trusted_in(&link_to_trusted, Some(cfg.path())));
}

#[cfg(unix)]
#[test]
fn config_parent_is_resolved_after_following_a_directory_link() {
    let base = tempfile::tempdir().unwrap();
    let workspace = base.path().join("repo");
    let child = workspace.join("child");
    fs::create_dir_all(&child).unwrap();
    let link = base.path().join("link");
    std::os::unix::fs::symlink(&child, &link).unwrap();
    let config = link.join("../vlie");

    // Check a missing directory as well as a list already present on disk.
    assert!(matches!(
        trust_workspace_in(&workspace, Some(&config)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
    assert!(!workspace.join("vlie").exists());
    let outside = base.path().join("user-config");
    trust_workspace_in(&workspace, Some(&outside)).unwrap();
    fs::rename(outside, workspace.join("vlie")).unwrap();
    assert!(!is_workspace_trusted_in(&workspace, Some(&config)));
    assert!(matches!(
        revoke_workspace_in(&workspace, Some(&config)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
}

#[test]
fn dangling_config_after_link_parent_is_rejected() {
    let base = tempfile::tempdir().unwrap();
    let workspace = base.path().join("repo");
    let target = workspace.join("missing-config");
    let real_parent = base.path().join("real");
    let child = real_parent.join("child");
    fs::create_dir_all(&child).unwrap();
    fs::create_dir_all(&target).unwrap();
    let link = base.path().join("link");
    let dangling = real_parent.join("dangling");
    for (from, to) in [(&link, &child), (&dangling, &target)] {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, from).unwrap();
        #[cfg(windows)]
        {
            // Junctions need no symbolic-link privilege on Windows.
            let status = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(from)
                .arg(to)
                .status()
                .unwrap();
            assert!(status.success());
        }
    }
    fs::remove_dir(&target).unwrap();
    let canonical = base.path().canonicalize().unwrap();
    let canonical_workspace =
        vlie_project_model::trust::strip_verbatim_prefix(&workspace.canonicalize().unwrap());
    let expected = canonical_workspace
        .join("missing-config")
        .join(TRUST_FILE_NAME);
    for spelling in [base.path(), canonical.as_path()] {
        let config = spelled_path(spelling, "link/../dangling");
        let error = trust_workspace_in(&workspace, Some(&config)).unwrap_err();
        assert!(
            matches!(
                error,
                TrustError::ConfigInsideWorkspace { ref config_path, .. } if config_path == &expected
            ),
            "{error}"
        );
        assert!(!is_workspace_trusted_in(&workspace, Some(&config)));
        assert!(!target.exists());
    }
}

#[test]
fn unknown_fields_in_trust_toml_are_rejected() {
    let cfg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    fs::write(
        cfg.path().join(TRUST_FILE_NAME),
        "unknown_key = true\n[[workspaces]]\nroot = \"/tmp\"\ntrusted_at = \"2026-01-01T00:00:00Z\"\n",
    )
    .unwrap();
    assert!(!is_workspace_trusted_in(ws.path(), Some(cfg.path())));
    assert!(matches!(
        list_trusted_workspaces_in(Some(cfg.path())),
        Err(TrustError::Parse { .. })
    ));
}

#[cfg(unix)]
#[test]
fn dangling_symlink_trust_file_and_symlinked_lock_are_rejected() {
    let base = tempfile::tempdir().unwrap();
    let ws = base.path().join("repo");
    fs::create_dir_all(&ws).unwrap();
    let cfg = base.path().join("cfg");
    fs::create_dir_all(&cfg).unwrap();

    // Dangling symlink at `<cfg>/trust.toml` pointing inside workspace.
    let dangling_target = ws.join("nonexistent-trust.toml");
    std::os::unix::fs::symlink(&dangling_target, cfg.join(TRUST_FILE_NAME)).unwrap();
    assert!(matches!(
        trust_workspace_in(&ws, Some(&cfg)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
    fs::remove_file(cfg.join(TRUST_FILE_NAME)).unwrap();

    // Symlinked `trust.lock` must be refused.
    let outside = base.path().join("victim.lock");
    std::os::unix::fs::symlink(&outside, cfg.join("trust.lock")).unwrap();
    assert!(matches!(
        trust_workspace_in(&ws, Some(&cfg)),
        Err(TrustError::Io(ref e)) if e.kind() == std::io::ErrorKind::PermissionDenied
    ));
}
