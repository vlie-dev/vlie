// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-tool nested build tests exercising both Maven and Gradle backends.

use vlie_core::ProcessOutput;
use vlie_sync_core::{
    InFlight, ModuleConfig, ProjectConfig, SourceRootConfig, SyncEnvironment, SyncOptions,
};
use vlie_sync_dispatch::sync::ProcessSyncBackend;
use vlie_test_mocks::MockProcessRunner;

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
    let maven = root.join("mvnw");
    let gradle = plugin.join("gradlew");
    vlie_test_support::write_executable(&maven, "").unwrap();
    vlie_test_support::write_executable(&gradle, "").unwrap();
    let output = || ProcessOutput {
        success: true,
        code: Some(0),
        stdout: Vec::new(),
        stderr: Vec::new(),
    };
    let process = MockProcessRunner::new();
    let cleanup = MockProcessRunner::new();
    process.script_ok(&maven, output());
    process.script_with(&gradle, move |request| {
        if request.args.iter().any(|arg| arg == "vlieProjectModel") {
            let path = request
                .current_dir
                .as_ref()
                .unwrap()
                .join(".vlie/sync-output.json");
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(
                path,
                r#"{"version":2,"build_system":"gradle","modules":[]}"#,
            )?;
        }
        Ok(output())
    });
    let backend = ProcessSyncBackend::new(&process, &cleanup);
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
    let maven_opts = format!("-Dmaven.repo.local={}", root.join("repository").display());
    let options = SyncOptions::new(root.clone())
        .with_trust_config_dir(cfg.path().to_path_buf())
        .with_environment(SyncEnvironment::collect(
            [("PATH", ""), ("MAVEN_OPTS", maven_opts.as_str())],
            false,
        ));

    // Only the nested build is trusted: it syncs, and the outer Maven
    // stays unrun.
    vlie_sync_dispatch::trust::trust_workspace_in(&plugin, Some(cfg.path())).unwrap();
    let mut flight = InFlight::starting();
    vlie_sync_core::nested::merge_nested_builds(
        &root,
        &mut outer(),
        &options,
        &mut flight,
        &backend,
    )
    .unwrap();
    let requests = process.recorded_requests();
    assert!(
        requests.iter().any(|request| request.program == gradle),
        "the trusted nested build syncs"
    );
    assert!(
        requests.iter().all(|request| request.program != maven),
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
        &backend,
    )
    .unwrap();
    let requests = process.recorded_requests();
    assert!(requests.iter().any(|request| request.program == maven
        && request.args.first().is_some_and(|arg| arg == "package")));
}
