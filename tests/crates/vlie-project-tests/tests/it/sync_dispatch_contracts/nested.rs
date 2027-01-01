// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-tool nested build tests exercising both Maven and Gradle backends.

use std::path::Path;

use vlie_sync_core::{InFlight, ModuleConfig, ProjectConfig, SourceRootConfig, SyncOptions};

use vlie_sync_dispatch::sync::FullSyncBackend;

fn config(build_system: &str) -> ProjectConfig {
    ProjectConfig {
        version: vlie_sync_core::PROJECT_CONFIG_VERSION,
        model_features: 0,
        synced_at: None,
        build_system: Some(build_system.into()),
        modules: Vec::new(),
        jar_pool: Vec::new(),
        build_files: None,
        failed_builds: Vec::new(),
        included_builds: Vec::new(),
        working_set: Vec::new(),
        module_edges_complete: None,
    }
}

fn module(id: &str, path: &str, source_root: &str) -> ModuleConfig {
    ModuleConfig {
        id: id.into(),
        path: Some(path.into()),
        coordinates: None,
        source_roots: vec![SourceRootConfig {
            path: source_root.into(),
            kind: "main".into(),
            language: Some("java".into()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        }],
        dependencies: Vec::new(),
        dependency_refs: Vec::new(),
        display_name: None,
        module_deps: Vec::new(),
        java_module: None,
        declared_java_module: None,
        exported_classpath: Vec::new(),
        compilations: Vec::new(),
        compiler: None,
        unresolved_dependencies: Vec::new(),
        exported_classpath_incomplete: false,
    }
}

/// REQ-0756: packaging outer Maven modules for a nested Gradle build runs
/// the outer build's Maven, so it starts only where the outer root is
/// trusted; a grant the nested build holds by itself doesn't start it.
#[test]
fn packaging_outer_modules_for_a_nested_build_needs_the_outer_roots_trust() {
    let write_script = |path: &Path, body: &str| {
        vlie_test_support::write_executable(path, format!("#!/bin/sh\n{body}")).unwrap();
    };
    let cfg = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let plugin = root.join("gradle-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::create_dir_all(root.join("core")).unwrap();
    std::fs::write(
        plugin.join("settings.gradle.kts"),
        "rootProject.name = \"gradle-plugin\"\n",
    )
    .unwrap();
    std::fs::write(
        plugin.join("build.gradle.kts"),
        "dependencies { implementation(files(\"../core/target/core.jar\")) }\n",
    )
    .unwrap();
    let maven_ran = root.join("mvnw-ran.marker");
    let gradle_ran = root.join("gradlew-ran.marker");
    write_script(
        &root.join("mvnw"),
        &format!("touch '{}'\nexit 0\n", maven_ran.display()),
    );
    let nested_model = r#"{"version":2,"build_system":"gradle","modules":[]}"#;
    write_script(
        &plugin.join("gradlew"),
        &format!(
            "case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             touch '{}'\n\
             mkdir -p .vlie && printf '%s' '{nested_model}' > .vlie/sync-output.json\n",
            gradle_ran.display()
        ),
    );
    let outer = || {
        let mut outer = config("maven");
        outer
            .modules
            .push(module(":core", "core", "core/src/main/java"));
        outer.modules.push(module(
            ":gradle-plugin",
            "gradle-plugin",
            "gradle-plugin/src/main/java",
        ));
        outer
    };
    let options = SyncOptions::new(root.clone()).with_trust_config_dir(cfg.path().to_path_buf());

    // Only the nested build is trusted: it syncs, and the outer Maven
    // stays unrun.
    vlie_sync_dispatch::trust::trust_workspace_in(&plugin, Some(cfg.path())).unwrap();
    let mut flight = InFlight::starting();
    vlie_sync_core::nested::merge_nested_builds(
        &root,
        &mut outer(),
        &options,
        &mut flight,
        &FullSyncBackend,
    )
    .unwrap();
    assert!(gradle_ran.exists(), "the trusted nested build syncs");
    assert!(
        !maven_ran.exists(),
        "the outer build's Maven must not run without the outer root's trust"
    );
    assert!(
        plugin.join(".vlie/sync-output.json").is_file(),
        "the nested raw model stays for the sync that publishes to remove"
    );
    drop(flight);

    // With the outer root trusted, its modules are packaged for the
    // nested build.
    vlie_sync_dispatch::trust::trust_workspace_in(&root, Some(cfg.path())).unwrap();
    let mut flight = InFlight::starting();
    vlie_sync_core::nested::merge_nested_builds(
        &root,
        &mut outer(),
        &options,
        &mut flight,
        &FullSyncBackend,
    )
    .unwrap();
    assert!(maven_ran.exists());
}
