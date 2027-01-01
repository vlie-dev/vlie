// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_project_model::{ConventionModel, ProjectConfig, workspace_model_fingerprint};

/// The fingerprint of a workspace at `root` synced with one module, whose
/// source root is `sources` below it, and with one archive at `jar`.
fn synced(root: &Path, sources: &str, jar: &str) -> u64 {
    let model = serde_json::json!({
        "version": 2,
        "synced_at": root.to_string_lossy(),
        "jar_pool": [{"id": "a", "group": "g", "artifact": "a", "version": "1", "path": jar}],
        "modules": [{
            "id": ":app",
            "source_roots": [{"path": root.join(sources), "kind": "source"}],
            "compilations": [{
                "name": "main",
                "source_roots": [root.join(sources)],
                "scopes": ["compile"],
            }],
        }],
    });
    let model: ProjectConfig = serde_json::from_value(model).unwrap();
    workspace_model_fingerprint(root, Some(&model), None)
}

/// REQ-6223: a build tool writes absolute paths into the model, which
/// differ between two checkouts of one project and leave its fingerprint
/// alone, while a path below or outside the checkout that differs counts.
#[test]
fn the_fingerprint_does_not_depend_on_where_the_checkout_is() {
    let dir = tempfile::tempdir().unwrap();
    let [main, sibling] = ["main", "main-sibling"].map(|name| dir.path().join(name));
    for root in [&main, &sibling] {
        std::fs::create_dir(root).unwrap();
    }
    let first = synced(&main, "app/src", "/m2/a.jar");
    assert_eq!(first, synced(&sibling, "app/src", "/m2/a.jar"));
    assert_ne!(first, synced(&main, "app/java", "/m2/a.jar"));
    assert_ne!(first, synced(&main, "app/src", "/m2/b.jar"));
}

/// A project whose build includes a module beside it, found by
/// convention, has one fingerprint in both checkouts.
#[test]
fn a_convention_module_outside_the_root_counts_from_the_worktree() {
    let dir = tempfile::tempdir().unwrap();
    let of = |name: &str, included: &str| {
        let worktree = dir.path().canonicalize().unwrap().join(name);
        let root = worktree.join("build");
        std::fs::create_dir_all(&root).unwrap();
        for part in [".git/objects", ".git/refs"] {
            std::fs::create_dir_all(worktree.join(part)).unwrap();
        }
        std::fs::write(worktree.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
        let mut module = vlie_project_model::ConventionModule::single(&root);
        module.path = worktree.join(included);
        let conventions = ConventionModel {
            root: root.clone(),
            build_system: vlie_project_model::detector::DetectedBuildSystem::Gradle,
            modules: vec![module],
        };
        workspace_model_fingerprint(&root, None, Some(&conventions))
    };
    let main = of("main", "library");
    assert_eq!(main, of("sibling", "library"));
    assert_ne!(main, of("main", "other"));
}

/// A workspace opened through a symbolic link is the same checkout.
#[cfg(unix)]
#[test]
fn a_link_to_the_checkout_gives_its_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main");
    std::fs::create_dir(&main).unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&main, &link).unwrap();
    let direct = synced(&main, "src", "/m2/a.jar");
    assert_eq!(direct, synced(&link, "src", "/m2/a.jar"));
}

/// Failed nested build paths and per-compilation `classpath_incomplete`
/// change bootstrap's `ClasspathCompleteness` set, so they change the
/// workspace fingerprint, while volatile tool error text, order of failed
/// nested builds, and root/unresolved-only entries do not.
#[test]
fn failed_nested_builds_and_classpath_incomplete_affect_fingerprint() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let model_with = |incomplete: bool, failed_builds: serde_json::Value| -> u64 {
        let model: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": 2,
            "failed_builds": failed_builds,
            "modules": [{
                "id": ":app",
                "path": "app",
                "source_roots": [{"path": "app/src", "kind": "source"}],
                "compilations": [{
                    "name": "main",
                    "source_roots": ["app/src"],
                    "scopes": ["compile"],
                    "classpath_incomplete": incomplete,
                }],
            }],
        }))
        .unwrap();
        workspace_model_fingerprint(root, Some(&model), None)
    };

    let clean = model_with(false, serde_json::json!([]));
    let legacy_unresolved = model_with(
        false,
        serde_json::json!([
            {"path": ".", "error": "module :app: 1 unresolved dependency: org.x:y:1 (main)", "unresolved_only": true}
        ]),
    );
    assert_ne!(
        clean, legacy_unresolved,
        "legacy unresolved_only models infer classpath_incomplete and must change the fingerprint"
    );

    let incomplete = model_with(true, serde_json::json!([]));
    assert_ne!(clean, incomplete);
    let incomplete_with_unresolved_msg = model_with(
        true,
        serde_json::json!([
            {"path": ".", "error": "module :app: 1 unresolved dependency: org.x:y:1 (main: transient text)", "unresolved_only": true}
        ]),
    );
    assert_eq!(
        incomplete, incomplete_with_unresolved_msg,
        "volatile unresolved_only error text must not churn the fingerprint when flags are explicit"
    );

    let nested_a = model_with(
        false,
        serde_json::json!([
            {"path": "nested/b", "error": "boom 1", "unresolved_only": false},
            {"path": "nested/a", "error": "boom 2", "unresolved_only": false}
        ]),
    );
    let nested_reordered = model_with(
        false,
        serde_json::json!([
            {"path": "nested/a", "error": "different transient message", "unresolved_only": false},
            {"path": "nested/b", "error": "another transient message", "unresolved_only": false}
        ]),
    );
    assert_ne!(clean, nested_a);
    assert_eq!(nested_a, nested_reordered);
}
