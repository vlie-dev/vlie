// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_project_model::cache_identity::workspace_model_fingerprint_from;
use vlie_project_model::{ConventionModel, ProjectConfig};
use vlie_test_mocks::{MemoryFingerprintSource, MemoryWorkspaceSource};

/// The fingerprint of a workspace at `root` synced with one module, whose
/// source root is `sources` below it, and with one archive at `jar`.
fn synced(source: &MemoryFingerprintSource, root: &Path, sources: &str, jar: &str) -> u64 {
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
    workspace_model_fingerprint_from(source, root, Some(&model), None)
}

/// REQ-6223: a build tool writes absolute paths into the model, which
/// differ between two checkouts of one project and leave its fingerprint
/// alone, while a path below or outside the checkout that differs counts.
#[test]
fn the_fingerprint_does_not_depend_on_where_the_checkout_is() {
    let base = std::path::absolute("virtual-sibling-fingerprint").unwrap();
    let mut source = MemoryFingerprintSource::new(MemoryWorkspaceSource::new(&base));
    let [main, sibling] = ["main", "main-sibling"].map(|name| base.join(name));
    for root in [&main, &sibling] {
        source.workspace.directory(root);
    }
    let first = synced(&source, &main, "app/src", "/m2/a.jar");
    assert_eq!(first, synced(&source, &sibling, "app/src", "/m2/a.jar"));
    assert_ne!(first, synced(&source, &main, "app/java", "/m2/a.jar"));
    assert_ne!(first, synced(&source, &main, "app/src", "/m2/b.jar"));
}

/// A project whose build includes a module beside it, found by
/// convention, has one fingerprint in both checkouts.
#[test]
fn a_convention_module_outside_the_root_counts_from_the_worktree() {
    let base = std::path::absolute("virtual-convention-fingerprint").unwrap();
    let of = |name: &str, included: &str| {
        let worktree = base.join(name);
        let root = worktree.join("build");
        let mut source = MemoryFingerprintSource::new(MemoryWorkspaceSource::new(&base));
        source.workspace.directory(&root);
        for part in [".git/objects", ".git/refs"] {
            source.workspace.directory(worktree.join(part));
        }
        source
            .workspace
            .file(worktree.join(".git/HEAD"), "ref: refs/heads/main");
        let mut module =
            vlie_project_model::ConventionModule::from_source(&source.workspace, &root);
        module.path = worktree.join(included);
        let conventions = ConventionModel {
            root: root.clone(),
            build_system: vlie_project_model::detector::DetectedBuildSystem::Gradle,
            modules: vec![module],
        };
        workspace_model_fingerprint_from(&source, &root, None, Some(&conventions))
    };
    let main = of("main", "library");
    assert_eq!(main, of("sibling", "library"));
    assert_ne!(main, of("main", "other"));
}

/// A workspace opened through a symbolic link is the same checkout.
#[test]
fn a_link_to_the_checkout_gives_its_fingerprint() {
    let base = std::path::absolute("virtual-linked-fingerprint").unwrap();
    let main = base.join("main");
    let link = base.join("link");
    let mut source = MemoryFingerprintSource::new(MemoryWorkspaceSource::new(&base));
    source.workspace.directory(&main);
    source.workspace.link(&link, &main);
    let direct = synced(&source, &main, "src", "/m2/a.jar");
    assert_eq!(direct, synced(&source, &link, "src", "/m2/a.jar"));
}

/// Failed nested build paths and per-compilation `classpath_incomplete`
/// change bootstrap's `ClasspathCompleteness` set, so they change the
/// workspace fingerprint, while volatile tool error text, order of failed
/// nested builds, and root/unresolved-only entries do not.
#[test]
fn failed_nested_builds_and_classpath_incomplete_affect_fingerprint() {
    let root = std::path::absolute("virtual-incomplete-fingerprint").unwrap();
    let source = MemoryFingerprintSource::new(MemoryWorkspaceSource::new(&root));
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
        workspace_model_fingerprint_from(&source, &root, Some(&model), None)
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

#[test]
fn fingerprint_includes_jdk_content_and_project_versions_but_not_volatile_metadata() {
    let root = std::path::absolute("virtual-fingerprint").unwrap();
    let jdk = root.join("jdk");
    let mut source = MemoryFingerprintSource::new(MemoryWorkspaceSource::new(&root));
    let mut model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version":3,
        "modules":[{"id":"app","source_roots":[],"compilations":[{"name":"main","java_home":jdk,"source_roots":["src"],"scopes":["compile"]}]}]
    })).unwrap();
    let fingerprint = |source: &MemoryFingerprintSource, model: &ProjectConfig| {
        workspace_model_fingerprint_from(source, &root, Some(model), None)
    };
    let original = fingerprint(&source, &model);
    model.synced_at = Some("different".into());
    model.build_files = Some(Default::default());
    assert_eq!(fingerprint(&source, &model), original);
    source.jdks.insert(jdk.clone(), (Some(17), Some(123)));
    let release = fingerprint(&source, &model);
    assert_ne!(release, original);
    source.jdks.insert(jdk, (Some(17), Some(124)));
    assert_ne!(fingerprint(&source, &model), release);
    let unchanged_jdk = fingerprint(&source, &model);
    source.config = vlie_project_model::config::parse(
        "[project]\njava_version = 21\n",
        &root.join(".vlie.toml"),
    )
    .unwrap()
    .project;
    assert_ne!(fingerprint(&source, &model), unchanged_jdk);
}

#[test]
fn fingerprint_source_contract_holds_for_memory_and_disk() {
    use vlie_project_model::cache_identity::{DiskFingerprintSource, FingerprintSource};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let home = root.join("jdk");
    std::fs::create_dir(&home).unwrap();
    let mut memory = MemoryFingerprintSource::new(MemoryWorkspaceSource::new(&root));
    memory.workspace.directory(&home);
    let config_file = root.join(".vlie.toml");
    let config = "[project]\njava_version = 21\n";
    std::fs::write(&config_file, config).unwrap();
    memory.config = vlie_project_model::config::parse(config, &config_file)
        .unwrap()
        .project;
    let model: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 4,
        "modules": [{"id": "app", "source_roots": [], "compilations": [{
            "name": "main", "java_home": home, "source_roots": [], "scopes": []
        }]}]
    }))
    .unwrap();
    let compute = |source: &dyn FingerprintSource| {
        workspace_model_fingerprint_from(source, &root, Some(&model), None)
    };
    let mut before = compute(&memory);
    assert_eq!(before, compute(&DiskFingerprintSource));
    for release in ["JAVA_VERSION=\"17.0.1\"\n", "JAVA_VERSION=\"17.0.2\"\n"] {
        std::fs::write(home.join("release"), release).unwrap();
        let observed = DiskFingerprintSource.jdk_identity(&home);
        assert_eq!(observed.0, Some(17));
        assert!(observed.1.is_some());
        memory.jdks.insert(home.clone(), observed);
        assert_eq!(compute(&memory), compute(&DiskFingerprintSource));
        assert_ne!(before, compute(&memory));
        before = compute(&memory);
    }
}
