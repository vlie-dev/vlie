// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_sync_core::config::{
    ClasspathItem, CompilationConfig, ModuleConfig, ModuleCoordinates, SourceRootConfig,
};

use std::path::Path;
use vlie_sync_core::{
    ProjectConfig,
    nested::{merge_build, referenced_unpackaged_modules},
};

/// Wire the nested Maven build whose modules in `outer` have the ids under
/// `rel`, which in these models no outer module has.
fn wire_nested_maven_to_outer_gradle(
    outer: &mut ProjectConfig,
    nested_dir: &Path,
    rel: &str,
) -> Vec<String> {
    let prefix = format!(":{rel}");
    let below = format!("{prefix}:");
    let nested = outer
        .modules
        .iter()
        .map(|m| m.id.clone())
        .filter(|id| *id == prefix || id.starts_with(&below))
        .collect();
    vlie_sync_core::nested::wire::wire_nested_maven_to_outer_gradle(outer, nested_dir, rel, &nested)
}

fn config(build_system: &str) -> ProjectConfig {
    ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        version: 2,
        synced_at: None,
        build_files: None,
        build_system: Some(build_system.to_string()),
        modules: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
    }
}

fn module(id: &str, path: &str, root: &str) -> ModuleConfig {
    ModuleConfig {
        id: id.to_string(),
        display_name: None,
        path: Some(path.to_string()),
        source_roots: vec![SourceRootConfig {
            path: root.to_string(),
            kind: "source".to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        }],
        dependencies: Vec::new(),
        dependency_refs: Vec::new(),
        module_deps: Vec::new(),
        compiler: None,
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    }
}

fn compilation(name: &str, roots: &[&str]) -> CompilationConfig {
    CompilationConfig {
        target_platform: Default::default(),
        friend_module_compilations: Vec::new(),
        friend_compilations: Default::default(),
        kmp_depends_on: Default::default(),
        kmp_variants: None,
        kmp_metadata_visibility: None,
        kmp_default_source_set: false,
        kotlin_compiler_args: Default::default(),
        name: name.to_string(),
        source_roots: roots.iter().map(|r| (*r).to_string()).collect(),
        scopes: Vec::new(),
        depends_on: Vec::new(),
        java_release: None,
        java_source: None,
        java_compiler_args: None,
        java_compiler_command_line: false,
        java_home: None,
        java_output: None,
        other_outputs: Vec::new(),
        classpath: Vec::new(),
        source_filter: None,
        classpath_incomplete: false,
        generated_sources_incomplete: false,
    }
}

/// The outer module ids the nested Maven build `pom`, merged under
/// `maven`, is wired to, with `outer_modules` as the outer Gradle
/// modules' ids and coordinates.
fn wired_siblings(pom: &str, outer_modules: &[(&str, Option<(&str, &str)>)]) -> Vec<String> {
    let tmp = tempfile::TempDir::new().unwrap();
    let nested_dir = tmp.path().join("maven");
    std::fs::create_dir_all(&nested_dir).unwrap();
    std::fs::write(nested_dir.join("pom.xml"), pom).unwrap();
    let mut outer = config("gradle");
    for (id, coordinates) in outer_modules {
        let mut m = module(id, id.trim_start_matches(':'), "src");
        m.coordinates = coordinates.map(|(group, artifact)| ModuleCoordinates {
            group: group.to_string(),
            artifact: artifact.to_string(),
        });
        outer.modules.push(m);
    }
    let mut nested = module(":maven", "maven", "maven/src/main/java");
    nested.compilations = vec![compilation("main", &["maven/src/main/java"])];
    outer.modules.push(nested);

    wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "maven");

    let wired = outer.modules.last().unwrap();
    wired.module_deps.iter().map(|d| d.id.clone()).collect()
}

/// A nested dependency names the outer module publishing under its
/// group and artifact over one with the same artifact in another group,
/// and a module whose artifact no other shares whatever its group.
#[test]
fn a_nested_maven_dependency_wires_by_group_and_artifact() {
    let pom = r#"<project>
          <dependencies>
            <dependency><groupId>org.one</groupId><artifactId>core</artifactId></dependency>
            <dependency><groupId>org.one</groupId><artifactId>util</artifactId></dependency>
          </dependencies>
        </project>"#;
    let wired = wired_siblings(
        pom,
        &[
            (":one:core", Some(("org.one", "core"))),
            (":two:core", Some(("org.two", "core"))),
            (":util", Some(("org.two", "util"))),
        ],
    );
    assert_eq!(wired, [":one:core", ":util"]);
}

/// A module with no known group is named by its artifact alone, and only
/// where no module publishes under the dependency's group and artifact
/// and no other module without a group shares the artifact; a property
/// `groupId` resolves to the POM's own group, inherited from its parent.
#[test]
fn a_nested_maven_dependency_falls_back_to_a_unique_artifact_without_a_group() {
    let pom = r#"<project>
          <parent><groupId>org.one</groupId><artifactId>parent</artifactId></parent>
          <dependencies>
            <dependency><groupId>${project.groupId}</groupId><artifactId>api</artifactId>
              </dependency>
            <dependency><groupId>org.one</groupId><artifactId>legacy</artifactId></dependency>
            <dependency><groupId>org.one</groupId><artifactId>shared</artifactId></dependency>
            <dependency><groupId>org.one</groupId><artifactId>core</artifactId></dependency>
          </dependencies>
        </project>"#;
    let wired = wired_siblings(
        pom,
        &[
            (":api", Some(("org.one", "api"))),
            (":legacy", None),
            (":a:shared", Some(("", "shared"))),
            (":b:shared", Some(("", "shared"))),
            (":core", Some(("", "core"))),
            (":other:core", Some(("org.two", "core"))),
        ],
    );
    assert_eq!(wired, [":api", ":legacy", ":core"]);
}

/// A nested reactor's submodule is wired by its own POM's dependencies
/// and by those its parent POM passes down, and an extra main execution
/// such as `compile-java9` gets no test-scoped one.
#[test]
fn a_nested_reactor_submodule_is_wired_by_its_own_pom() {
    let tmp = tempfile::TempDir::new().unwrap();
    let nested_dir = tmp.path().join("maven");
    std::fs::create_dir_all(nested_dir.join("sub")).unwrap();
    std::fs::write(
        nested_dir.join("pom.xml"),
        r#"<project><groupId>g</groupId><artifactId>parent</artifactId>
          <modules><module>sub</module></modules>
          <dependencies>
            <dependency><groupId>g</groupId><artifactId>inherited</artifactId></dependency>
          </dependencies>
        </project>"#,
    )
    .unwrap();
    std::fs::write(
        nested_dir.join("sub/pom.xml"),
        r#"<project>
          <parent><groupId>g</groupId><artifactId>parent</artifactId></parent>
          <artifactId>sub</artifactId>
          <dependencies>
            <dependency><groupId>g</groupId><artifactId>own</artifactId></dependency>
            <dependency><groupId>g</groupId><artifactId>testkit</artifactId>
              <scope>test</scope></dependency>
          </dependencies>
        </project>"#,
    )
    .unwrap();
    let mut outer = config("gradle");
    for id in [":inherited", ":own", ":testkit"] {
        outer
            .modules
            .push(module(id, id.trim_start_matches(':'), "src"));
    }
    let mut root = module(":maven", "maven", "maven/src/main/java");
    root.compilations = vec![compilation("main", &["maven/src/main/java"])];
    outer.modules.push(root);
    let mut sub = module(":maven:sub", "maven/sub", "maven/sub/src/main/java");
    sub.compilations = vec![
        compilation("main", &["maven/sub/src/main/java"]),
        compilation("compile-java9", &["maven/sub/src/main/java9"]),
        compilation("test", &["maven/sub/src/test/java"]),
    ];
    outer.modules.push(sub);

    wire_nested_maven_to_outer_gradle(&mut outer, &nested_dir, "maven");

    let deps_of = |id: &str| -> Vec<String> {
        let m = outer.modules.iter().find(|m| m.id == id).unwrap();
        m.module_deps.iter().map(|d| d.id.clone()).collect()
    };
    assert_eq!(deps_of(":maven"), [":inherited"]);
    assert_eq!(deps_of(":maven:sub"), [":own", ":testkit", ":inherited"]);
    let sub = outer.modules.iter().find(|m| m.id == ":maven:sub").unwrap();
    let on = |name: &str| -> Vec<String> {
        sub.compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap()
            .classpath
            .iter()
            .filter_map(|item| match item {
                ClasspathItem::Compilation { module, .. } => Some(module.clone()),
                ClasspathItem::Archive { .. } => None,
            })
            .collect()
    };
    assert_eq!(on("compile-java9"), [":own", ":inherited"]);
    assert_eq!(on("test"), [":own", ":testkit", ":inherited"]);
}

/// A nested Gradle build's script that names an outer module's build
/// directory, relative to the nested build or absolute, in the build
/// file or a subproject's, asks for that module's jar until one exists.
#[test]
fn a_script_naming_an_outer_build_directory_asks_for_its_jar() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = vlie_sync_inputs::build_inputs::resolved(tmp.path());
    let nested_dir = root.join("tools/plugin");
    std::fs::create_dir_all(nested_dir.join("sub")).unwrap();
    std::fs::write(
        nested_dir.join("sub/build.gradle"),
        "dependencies { implementation files('../../../dep/out/dep.jar') }",
    )
    .unwrap();
    std::fs::write(
        nested_dir.join("build.gradle.kts"),
        format!("files(\"{}/built/target/b.jar\")", root.display()),
    )
    .unwrap();
    let mut outer = config("maven");
    let mut dep = module(":dep", "dep", "dep/src/main/java");
    let mut main = compilation("main", &["dep/src/main/java"]);
    main.java_output = Some(root.join("dep/out/classes").to_string_lossy().into_owned());
    dep.compilations = vec![main];
    outer.modules.push(dep);
    outer
        .modules
        .push(module(":built", "built", "built/src/main/java"));
    outer
        .modules
        .push(module(":other", "other", "other/src/main/java"));

    // Neither named module has a jar yet; `other` isn't named.
    let mut asked = referenced_unpackaged_modules(&root, &outer, &nested_dir);
    asked.sort();
    assert_eq!(asked, ["built", "dep"]);

    std::fs::create_dir_all(root.join("built/target")).unwrap();
    std::fs::write(root.join("built/target/b.jar"), "").unwrap();
    assert_eq!(
        referenced_unpackaged_modules(&root, &outer, &nested_dir),
        ["dep"]
    );
}

/// REQ-9759, REQ-9762: an outer Gradle module in the directory of a nested
/// Maven build has an id that reads like one of that build's, and still
/// supplies the dependency the Maven build names it by.
#[test]
fn a_gradle_module_inside_a_nested_maven_build_supplies_its_dependency() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = vlie_sync_inputs::build_inputs::resolved(tmp.path());
    let libraries = root.join("libraries");
    std::fs::create_dir_all(&libraries).unwrap();
    std::fs::write(
        libraries.join("pom.xml"),
        "<project><groupId>g</groupId><artifactId>libraries</artifactId><dependencies>\
         <dependency><groupId>g</groupId><artifactId>api</artifactId></dependency>\
         </dependencies></project>",
    )
    .unwrap();
    let mut outer = config("gradle");
    let mut api = module(":libraries:api", "libraries/api", "libraries/api/src");
    api.coordinates = Some(ModuleCoordinates {
        group: "g".into(),
        artifact: "api".into(),
    });
    outer.modules = vec![api];
    let mut nested = config("maven");
    let mut reactor = module(":root", ".", "src/main/java");
    reactor.compilations = vec![compilation("main", &["src/main/java"])];
    reactor.unresolved_dependencies = vec!["g:api:1".into()];
    nested.modules = vec![reactor];

    let merged = merge_build(&root, &mut outer, nested, "libraries");
    let warnings = vlie_sync_core::nested::wire::wire_nested_maven_to_outer_gradle(
        &mut outer,
        &libraries,
        "libraries",
        &merged.modules,
    );

    assert!(warnings.is_empty(), "{warnings:?}");
    let reactor = &outer.modules[1];
    assert_eq!(reactor.id, ":libraries");
    assert_eq!(reactor.module_deps.len(), 1);
    assert_eq!(reactor.module_deps[0].id, ":libraries:api");
    assert!(reactor.unresolved_dependencies.is_empty());
}

/// The driver passes the merge's actual set of nested module ids to the
/// wiring step, so an outer module beneath the Maven build keeps supplying
/// its API. Both build-tool interactions are substituted at extraction.
#[test]
fn driver_wires_a_retained_outer_gradle_module_after_nested_extraction() {
    use vlie_project_model::{BuildSystem, TrustPolicy};
    use vlie_sync_core::{CaptureMode, Extracted, SyncOptions, sync_locked};
    use vlie_test_mocks::sync_backend::MockSyncBackend;

    let tmp = tempfile::tempdir().unwrap();
    let root = vlie_sync_inputs::build_inputs::resolved(tmp.path());
    let nested_dir = root.join("libraries");
    std::fs::create_dir_all(&nested_dir).unwrap();
    std::fs::write(root.join("build.gradle"), "").unwrap();
    std::fs::write(nested_dir.join("pom.xml"), "<project><groupId>g</groupId><artifactId>libraries</artifactId><dependencies><dependency><groupId>g</groupId><artifactId>api</artifactId></dependency></dependencies></project>").unwrap();
    let mut outer = config("gradle");
    let mut api = module(":libraries:api", "libraries/api", "libraries/api/src");
    api.coordinates = Some(ModuleCoordinates {
        group: "g".into(),
        artifact: "api".into(),
    });
    outer.modules.push(api);
    let mut nested = config("maven");
    let mut reactor = module(":root", ".", "src/main/java");
    reactor.compilations = vec![compilation("main", &["src/main/java"])];
    reactor.unresolved_dependencies.push("g:api:1".into());
    nested.modules.push(reactor);
    let backend = MockSyncBackend::new(|request, _| {
        let config = match request.tool {
            BuildSystem::Gradle => outer.clone(),
            BuildSystem::Maven => nested.clone(),
            tool => panic!("unexpected tool {tool:?}"),
        };
        Ok(Extracted {
            config,
            raw_output: None,
        })
    });
    let options = SyncOptions::new(root.clone())
        .with_environment([("PATH", "")].into_iter().collect())
        .with_cache_root(root.join("cache"))
        .with_trust_config_dir(root.join("unused-trust"))
        .with_trust_policy(TrustPolicy::ClientTrusted)
        .capture_mode(CaptureMode::Disabled);
    let published = sync_locked(&root, &options, None, &backend).unwrap();
    let requests = backend.recorded_requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].root, root);
    assert_eq!(requests[0].tool, BuildSystem::Gradle);
    assert_eq!(requests[1].root, nested_dir);
    assert_eq!(requests[1].tool, BuildSystem::Maven);
    assert!(backend.recorded_packages().is_empty());
    assert!(published.is_complete());
    assert_eq!(published.modules.len(), 2);
    let reactor = published
        .modules
        .iter()
        .find(|module| module.id == ":libraries")
        .unwrap();
    assert_eq!(reactor.module_deps.len(), 1);
    assert_eq!(reactor.module_deps[0].id, ":libraries:api");
    assert!(reactor.unresolved_dependencies.is_empty());
}

#[test]
fn nested_modules_without_directories_inherit_the_mount_boundary() {
    use vlie_sync_core::nested::{merge_build_from, paths::confine_to_root_from};
    use vlie_test_mocks::MemoryWorkspaceSource;

    let root = Path::new("/virtual/project");
    let source = MemoryWorkspaceSource::new(root);
    let mut outer = config("gradle");
    outer.modules.push(module(":app", ".", "src"));

    let mut nested = config("gradle");
    let mut without_directory = module(":", ".", "src");
    without_directory.path = None;
    nested.modules.push(without_directory);
    merge_build_from(&source, root, &mut outer, nested.clone(), "tools");
    merge_build_from(&source, root, &mut outer, nested, "D:/outside");

    assert_eq!(outer.modules[1].path.as_deref(), Some("tools"));
    assert_eq!(outer.modules[2].path.as_deref(), Some("D:/outside"));
    let warnings = confine_to_root_from(&source, &mut outer, root);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("D:/outside"), "{warnings:?}");
    assert_eq!(outer.modules.len(), 2);
    assert_eq!(outer.modules[0].id, ":app");
    assert_eq!(outer.modules[1].id, ":tools");
}
