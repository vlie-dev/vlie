// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use vlie_project_model::trust::{
    paths::{normalize_existing_root, resolve_trust_file},
    *,
};

#[test]
fn trust_file_inside_workspace_is_ignored_on_lookup_and_rejected_on_grant() {
    let ws = tempfile::tempdir().unwrap();
    let inside_cfg = ws.path().join(".config/vlie");
    fs::create_dir_all(&inside_cfg).unwrap();
    let canonical_ws = strip_verbatim_prefix(&fs::canonicalize(ws.path()).unwrap());
    // Even if the repository commits a trust.toml naming itself, lookup ignores it.
    let forged = toml::to_string_pretty(&TrustList {
        workspaces: vec![TrustedWorkspace {
            root: canonical_ws,
            trusted_at: "2026-12-19T00:00:00Z".into(),
        }],
    })
    .unwrap();
    fs::write(inside_cfg.join(TRUST_FILE_NAME), forged).unwrap();

    assert!(!is_workspace_trusted_in(ws.path(), Some(&inside_cfg)));
    assert!(matches!(
        trust_workspace_in(ws.path(), Some(&inside_cfg)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
}

#[cfg(unix)]
#[test]
fn symlinked_config_dir_pointing_inside_workspace_is_ignored() {
    let base = tempfile::tempdir().unwrap();
    let ws = base.path().join("repo");
    let inside = ws.join("forged-config");
    fs::create_dir_all(&inside).unwrap();
    let canonical_ws = strip_verbatim_prefix(&fs::canonicalize(&ws).unwrap());
    let forged = toml::to_string_pretty(&TrustList {
        workspaces: vec![TrustedWorkspace {
            root: canonical_ws,
            trusted_at: "2026-12-19T00:00:00Z".into(),
        }],
    })
    .unwrap();
    fs::write(inside.join(TRUST_FILE_NAME), forged).unwrap();

    let outside_link = base.path().join("external-config");
    std::os::unix::fs::symlink(&inside, &outside_link).unwrap();

    assert!(!is_workspace_trusted_in(&ws, Some(&outside_link)));
    assert!(matches!(
        trust_workspace_in(&ws, Some(&outside_link)),
        Err(TrustError::ConfigInsideWorkspace { .. })
    ));
}

#[cfg(unix)]
#[test]
fn trust_read_refuses_a_directory_link_substituted_after_resolution() {
    let base = tempfile::tempdir().unwrap();
    let workspace = base.path().join("workspace");
    let config = base.path().join("config");
    let forged = workspace.join("config");
    fs::create_dir_all(&forged).unwrap();
    fs::create_dir(&config).unwrap();
    let root = normalize_existing_root(&workspace).unwrap();
    let list = TrustList {
        workspaces: vec![TrustedWorkspace {
            root: root.path.clone(),
            trusted_at: "2026-12-19T00:00:00Z".into(),
        }],
    };
    let encoded = toml::to_string_pretty(&list).unwrap();
    fs::write(config.join(TRUST_FILE_NAME), &encoded).unwrap();
    fs::write(forged.join(TRUST_FILE_NAME), &encoded).unwrap();
    let path = resolve_trust_file(&config, &root).unwrap();
    assert_eq!(read_trust_list(&path).unwrap(), list);
    fs::rename(&config, base.path().join("saved-config")).unwrap();
    std::os::unix::fs::symlink(&forged, &config).unwrap();
    assert!(read_trust_list(&path).is_err());
    assert!(!is_workspace_trusted_in(&workspace, Some(&config)));
}
