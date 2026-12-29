// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::sync::config::{
    ClasspathItem, CompilationConfig, DependencyConfig, DependencyRef, ModuleConfig,
    ModuleCoordinates, ModuleDepConfig, SourceRootConfig,
};

use super::ownership::{confine_to_root, normalize_rel_path};
use super::*;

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

fn jar(path: &str) -> DependencyConfig {
    DependencyConfig {
        id: path.to_string(),
        group: "g".to_string(),
        artifact: "a".to_string(),
        version: "1".to_string(),
        classifier: None,
        path: path.to_string(),
        source_path: None,
        scope: "compile".to_string(),
        direct: true,
    }
}

/// REQ-9762: a nested build's modules replace the outer module in its
/// directory, with ids, paths and jar references remapped.
#[test]
fn a_nested_build_replaces_the_outer_module_in_its_directory() {
    let mut outer = config("maven");
    outer.module_edges_complete = Some(true);
    outer.jar_pool.push(jar("/outer.jar"));
    outer
        .modules
        .push(module(":core", "core", "/r/core/src/main/java"));
    outer
        .modules
        .push(module(":plugin", "plugin", "/r/plugin/src/main/java"));

    let mut nested = config("gradle");
    nested.jar_pool.push(jar("/gradle-api.jar"));
    let mut root = module(":", "", "src/main/java");
    root.dependency_refs.push(DependencyRef {
        index: 0,
        scope: "compile".into(),
    });
    let mut sub = module(":bridge", "bridge", "bridge/src/main/java");
    sub.module_deps.push(ModuleDepConfig {
        id: ":".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    });
    nested.modules = vec![root, sub];

    merge_build(Path::new("/r"), &mut outer, nested, "plugin");

    let ids: Vec<&str> = outer.modules.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [":core", ":plugin", ":plugin:bridge"]);
    assert_eq!(
        outer.modules[1].source_roots[0].path,
        "plugin/src/main/java"
    );
    assert_eq!(outer.modules[1].dependency_refs[0].index, 1);
    assert_eq!(outer.modules[2].path.as_deref(), Some("plugin/bridge"));
    assert_eq!(outer.modules[2].module_deps[0].id, ":plugin");
    assert_eq!(outer.module_edges_complete, Some(true));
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

/// The script walk skips JavaScript package directories, as it skips
/// build outputs and hidden directories.
#[test]
fn the_script_walk_skips_package_directories() {
    let tmp = tempfile::TempDir::new().unwrap();
    let nested = tmp.path();
    std::fs::create_dir_all(nested.join("node_modules/pkg")).unwrap();
    std::fs::create_dir_all(nested.join("sub")).unwrap();
    std::fs::write(nested.join("node_modules/pkg/build.gradle"), "skipped").unwrap();
    std::fs::write(nested.join("sub/build.gradle"), "kept").unwrap();
    let text = gradle_scripts(nested);
    assert!(text.contains("kept"), "{text}");
    assert!(!text.contains("skipped"), "{text}");
}

/// A nested compilation is dropped only when the filter removed its
/// roots, and an edge to it then points at the outer compilation that
/// compiles them; a compilation the nested build gave no root stays.
#[test]
fn a_compilation_left_without_roots_is_replaced_by_the_outer_one() {
    let mut outer = config("maven");
    let mut owner = module(":core", "core", "core/src/main/java");
    owner.compilations = vec![compilation("main", &["core/src/main/java"])];
    outer.modules.push(owner);

    let mut nested = config("gradle");
    let mut lint = module(":", "", "../core/src/main/java");
    lint.compilations = vec![
        compilation("main", &["../core/src/main/java"]),
        compilation("generated", &[]),
        {
            let mut test = compilation("test", &["src/test/java"]);
            test.depends_on = vec!["main".into()];
            test
        },
    ];
    let mut user = module(":user", "user", "user/src/main/java");
    user.module_deps = vec![ModuleDepConfig {
        id: ":".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    }];
    user.compilations = vec![{
        let mut main = compilation("main", &["user/src/main/java"]);
        main.classpath = vec![ClasspathItem::Compilation {
            module: ":".into(),
            compilation: "main".into(),
        }];
        main
    }];
    nested.modules = vec![lint, user];

    merge_build(Path::new("/r"), &mut outer, nested, "lint");

    let lint = outer.modules.iter().find(|m| m.id == ":lint").unwrap();
    let names: Vec<&str> = lint.compilations.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["generated", "test"]);
    let to_core = ClasspathItem::Compilation {
        module: ":core".into(),
        compilation: "main".into(),
    };
    let test = &lint.compilations[1];
    assert!(test.depends_on.is_empty());
    assert_eq!(test.classpath, std::slice::from_ref(&to_core));
    let user = outer.modules.iter().find(|m| m.id == ":lint:user").unwrap();
    assert_eq!(user.compilations[0].classpath, [to_core]);
    let deps: Vec<(&str, Option<&str>)> = user
        .module_deps
        .iter()
        .map(|d| (d.id.as_str(), d.compilation.as_deref()))
        .collect();
    assert_eq!(deps, [(":core", None)]);
}

/// A nested Gradle build's script that names an outer module's build
/// directory, relative to the nested build or absolute, in the build
/// file or a subproject's, asks for that module's jar until one exists.
#[test]
fn a_script_naming_an_outer_build_directory_asks_for_its_jar() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = crate::sync::build_inputs::resolved(tmp.path());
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

#[test]
fn normalize_rel_path_collapses_dots_but_keeps_leading_parents() {
    assert_eq!(normalize_rel_path("a/./b/../c"), "a/c");
    assert_eq!(normalize_rel_path("../../x/src"), "../../x/src");
    assert_eq!(normalize_rel_path("lint/../core/"), "core");
    assert_eq!(normalize_rel_path(""), "");
}

/// Outer Maven modules record absolute source-root paths while nested
/// Gradle wrappers rebase relative paths (including individual `.java`
/// files expanded by `fileTree('../../mod/src/main/java')`): stripping the
/// outer canonical root and matching strict descendants prevents duplicate
/// FileViews under incomplete classpaths while keeping outer compilation
/// visibility for the nested module's own sources.
#[test]
fn absolute_outer_maven_roots_deduplicate_nested_gradle_filetree_paths() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let autolink_root = root
        .join("commonmark-ext-autolink/src/main/java")
        .to_string_lossy()
        .into_owned();

    let mut outer = config("maven");
    let mut autolink = module(
        ":commonmark-ext-autolink",
        "commonmark-ext-autolink",
        &autolink_root,
    );
    autolink.compilations = vec![compilation("main", &[&autolink_root])];
    outer.modules.push(autolink);

    let mut nested = config("gradle");
    // commonmark-android-test/app adds the commonmark-ext-autolink source tree
    // alongside its own `src/main/java`, plus a wrapper compilation containing only borrowed files.
    let mut app = module(":app", "app", "app/src/main/java");
    app.source_roots.push(SourceRootConfig {
        path: "../commonmark-ext-autolink/src/main/java/\
            org/commonmark/ext/autolink/AutolinkPostProcessor.java"
            .to_string(),
        kind: "source".to_string(),
        language: Some("java".to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    });
    let mut main_comp = compilation(
        "main",
        &[
            "app/src/main/java",
            "../commonmark-ext-autolink/src/main/java/\
                org/commonmark/ext/autolink/AutolinkPostProcessor.java",
        ],
    );
    main_comp.scopes = vec!["compile".into()];
    let borrowed_only = compilation(
        "lintOnly",
        &["../commonmark-ext-autolink/src/main/java/\
                org/commonmark/ext/autolink/AutolinkPostProcessor.java"],
    );
    let mut test_comp = compilation("test", &["app/src/test/java"]);
    test_comp.depends_on = vec!["lintOnly".into()];
    app.compilations = vec![main_comp, borrowed_only, test_comp];
    nested.modules.push(app);

    merge_build(&root, &mut outer, nested, "commonmark-android-test");

    let merged = outer
        .modules
        .iter()
        .find(|m| m.id == ":commonmark-android-test:app")
        .unwrap();
    let root_paths: Vec<&str> = merged
        .source_roots
        .iter()
        .map(|r| r.path.as_str())
        .collect();
    assert_eq!(
        root_paths,
        ["commonmark-android-test/app/src/main/java"],
        "nested file inside outer Maven absolute root must be dropped: {root_paths:?}"
    );
    let comp_names: Vec<&str> = merged
        .compilations
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(
        comp_names,
        ["main", "test"],
        "compilation emptied by dropping outer files must be removed: {comp_names:?}"
    );
    assert_eq!(
        merged.compilations[0].source_roots,
        ["commonmark-android-test/app/src/main/java"]
    );
    assert!(
        merged
            .module_deps
            .iter()
            .any(|d| d.id == ":commonmark-ext-autolink"),
        "non-empty nested compilation keeps dependency on outer module: {:?}",
        merged.module_deps
    );
    let to_autolink = ClasspathItem::Compilation {
        module: ":commonmark-ext-autolink".into(),
        compilation: "main".into(),
    };
    assert_eq!(
        merged.compilations[1].classpath,
        [to_autolink],
        "test depending on emptied lintOnly must redirect to outer compilation"
    );
}

/// The model of build `a`, which includes its sibling `../b`, as the nested
/// merge produces it: `b` merged into `a` with the relative path `../b`.
fn a_with_sibling_b() -> ProjectConfig {
    let mut a = config("gradle");
    a.modules = vec![module(":", "", "src/main/kotlin")];
    let mut b = config("gradle");
    let mut plugin = module(":plugin", "plugin", "plugin/src/main/kotlin");
    plugin.module_deps.push(ModuleDepConfig {
        id: ":lib".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    });
    plugin.compilations = vec![compilation("main", &["plugin/src/main/kotlin"])];
    b.modules = vec![module(":", "", "src/main/kotlin"), plugin];
    b.failed_builds.push(FailedBuild {
        path: "tool".into(),
        error: "failed".into(),
        unresolved_only: false,
        downloads: Vec::new(),
    });
    merge_build(Path::new("/r/a"), &mut a, b, "../b");
    a
}

/// REQ-9762: a nested build included through `..` merges once, with the path
/// and module id it has when reached directly.
#[test]
fn a_sibling_build_included_through_a_nested_build_merges_without_dotdot() {
    let a = a_with_sibling_b();
    assert_eq!(a.modules[2].id, ":..:b:plugin", "kept for the outer root");
    assert_eq!(a.modules[2].path.as_deref(), Some("../b/plugin"));

    let mut outer = config("gradle");
    assert!(merge_build(Path::new("/r"), &mut outer, a, "a").is_empty());

    let ids: Vec<&str> = outer.modules.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [":a", ":b", ":b:plugin"]);
    let plugin = &outer.modules[2];
    assert_eq!(plugin.path.as_deref(), Some("b/plugin"));
    assert_eq!(plugin.source_roots[0].path, "b/plugin/src/main/kotlin");
    assert_eq!(
        plugin.compilations[0].source_roots,
        ["b/plugin/src/main/kotlin"]
    );
    assert_eq!(plugin.module_deps[0].id, ":b:lib");
    assert_eq!(outer.failed_builds[0].path, "b/tool");
    assert!(confine_to_root(&mut outer).is_empty());
    assert_eq!(crate::sync::refinement::validate(&outer), Ok(()));

    // The same build reached by a second route merges once.
    let mut route_two = config("gradle");
    route_two.modules = vec![module(":plugin", "plugin", "plugin/src")];
    let mut outer_twice = outer.clone();
    assert!(merge_build(Path::new("/r"), &mut outer_twice, route_two, "b").is_empty());
    assert_eq!(
        outer_twice
            .modules
            .iter()
            .filter(|m| m.id == ":b:plugin")
            .count(),
        1
    );
}

/// A module id held by a different module is kept, and the clash is reported.
#[test]
fn a_nested_module_with_the_id_of_another_module_is_reported() {
    let mut outer = config("gradle");
    outer.modules = vec![module(":b", "libs/b", "libs/b/src")];
    let mut nested = config("gradle");
    nested.modules = vec![module(":", "", "src")];
    let warnings = merge_build(Path::new("/r"), &mut outer, nested, "b");
    assert_eq!(outer.modules.len(), 1);
    assert_eq!(outer.modules[0].path.as_deref(), Some("libs/b"));
    assert!(warnings[0].contains(":b") && warnings[0].contains("libs/b"));
}

/// What still climbs above the outermost root is dropped, with a warning that
/// names the module and the path, and no edge keeps its id.
#[test]
fn the_outermost_model_drops_what_leaves_the_project_root() {
    let mut a = config("gradle");
    let mut kept = module(":", "", "src");
    kept.source_roots.push(kept.source_roots[0].clone());
    kept.source_roots[1].path = "../../shared/src".into();
    kept.module_deps.push(ModuleDepConfig {
        id: ":..:escaped".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    });
    kept.compilations = vec![compilation("main", &["src", "../../shared/src"])];
    a.modules = vec![kept, module(":..:escaped", "../escaped", "../escaped/src")];
    a.failed_builds.push(FailedBuild {
        path: "../gone".into(),
        error: "failed".into(),
        unresolved_only: false,
        downloads: Vec::new(),
    });
    let mut outer = config("gradle");
    assert!(merge_build(Path::new("/r"), &mut outer, a, "a").is_empty());
    assert_eq!(outer.modules.len(), 2, "`:..:escaped` of `a` is `:escaped`");

    // A build one level deeper climbs out of the project.
    let mut deeper = config("gradle");
    deeper.modules = vec![module(":..:escaped", "../escaped", "../escaped/src")];
    assert!(merge_build(Path::new("/r"), &mut outer, deeper, "x").is_empty());
    outer
        .modules
        .push(module(":..:out", "../out", "../out/src"));

    let warnings = confine_to_root(&mut outer).join("\n");
    assert!(warnings.contains("../shared/src") && warnings.contains(":a"));
    assert!(warnings.contains("../out"));
    assert!(outer.modules.iter().all(|m| !m.id.contains("..")));
    assert_eq!(crate::sync::refinement::validate(&outer), Ok(()));
}

/// A dependency on a dropped module goes with it, and a failed build outside
/// the root stays on record (REQ-7067).
#[test]
fn the_outermost_model_drops_edges_and_keeps_failed_builds_outside_the_root() {
    let mut outer = config("gradle");
    let mut user = module(":user", "user", "user/src");
    user.module_deps.push(ModuleDepConfig {
        id: ":..:out".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    });
    outer.modules = vec![user, module(":..:out", "../out", "../out/src")];
    outer.failed_builds.push(FailedBuild {
        path: "../gone".into(),
        error: "failed".into(),
        unresolved_only: false,
        downloads: Vec::new(),
    });
    let warnings = confine_to_root(&mut outer).join("\n");
    assert_eq!(outer.modules.len(), 1);
    assert!(outer.modules[0].module_deps.is_empty());
    assert_eq!(outer.failed_builds[0].path, "../gone");
    assert!(warnings.contains(":..:out"));
    assert_eq!(crate::sync::refinement::validate(&outer), Ok(()));
}

/// A source root outside an intermediate build but inside the project is kept.
#[test]
fn a_source_root_outside_an_intermediate_build_but_inside_the_project_is_kept() {
    let mut a = config("gradle");
    let mut c = config("gradle");
    let mut app = module(":", "", "src");
    app.source_roots[0].path = "../../shared/src".into();
    c.modules = vec![app];
    merge_build(Path::new("/r"), &mut a, c, "c");
    assert_eq!(a.modules[0].source_roots[0].path, "../shared/src");

    let mut outer = config("gradle");
    merge_build(Path::new("/r"), &mut outer, a, "a/x");
    assert_eq!(outer.modules[0].source_roots[0].path, "a/shared/src");
}
