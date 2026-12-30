// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::sync::config::{
    ClasspathItem, CompilationConfig, DependencyConfig, DependencyRef, ModuleConfig,
    ModuleCoordinates, ModuleDepConfig, SourceRootConfig,
};

use super::*;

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
    super::wire::wire_nested_maven_to_outer_gradle(outer, nested_dir, rel, &nested)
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
    assert!(
        merge_build(Path::new("/r"), &mut outer, a, "a")
            .warnings
            .is_empty()
    );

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
    assert!(confine_to_root(&mut outer, Path::new("/r")).is_empty());
    assert_eq!(crate::sync::refinement::validate(&outer), Ok(()));

    // The same build reached by a second route merges once.
    let mut route_two = config("gradle");
    route_two.modules = vec![module(":plugin", "plugin", "plugin/src")];
    let mut outer_twice = outer.clone();
    assert!(
        merge_build(Path::new("/r"), &mut outer_twice, route_two, "b")
            .warnings
            .is_empty()
    );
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
    let warnings = merge_build(Path::new("/r"), &mut outer, nested, "b").warnings;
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
    assert!(
        merge_build(Path::new("/r"), &mut outer, a, "a")
            .warnings
            .is_empty()
    );
    assert_eq!(outer.modules.len(), 2, "`:..:escaped` of `a` is `:escaped`");

    // A build one level deeper climbs out of the project.
    let mut deeper = config("gradle");
    deeper.modules = vec![module(":..:escaped", "../escaped", "../escaped/src")];
    assert!(
        merge_build(Path::new("/r"), &mut outer, deeper, "x")
            .warnings
            .is_empty()
    );
    outer
        .modules
        .push(module(":..:out", "../out", "../out/src"));

    let warnings = confine_to_root(&mut outer, Path::new("/r")).join("\n");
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
    let warnings = confine_to_root(&mut outer, Path::new("/r")).join("\n");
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

/// REQ-9762: a nested build replaces the outer modules it models too, by
/// their directory or by the sources they compile, and leaves the others in
/// its directory with the build that has them, as a Gradle module beside a
/// Maven reactor is.
#[test]
fn a_nested_build_leaves_the_outer_modules_it_does_not_model() {
    let mut outer = config("gradle");
    outer.modules = vec![
        module(":libraries", "libraries", "libraries/src"),
        module(":stdlib", "libraries/stdlib", "libraries/stdlib/src"),
        module(":api", "libraries/view", "/r/libraries/tools/src/main/java"),
        module(":libraries:own", "libraries/own", "libraries/own/src"),
    ];
    let mut nested = config("maven");
    nested.modules = vec![
        module(":root", ".", "/r/libraries/src"),
        module(":tools", "tools", "/r/libraries/tools/src/main/java"),
    ];

    let merged = merge_build(Path::new("/r"), &mut outer, nested, "libraries");

    let ids: Vec<&str> = outer.modules.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            ":stdlib",
            ":libraries:own",
            ":libraries",
            ":libraries:tools"
        ]
    );
    assert!(merged.warnings.is_empty(), "{:?}", merged.warnings);
    assert!(!merged.modules.contains(":libraries:own"));
    assert_eq!(merged.modules.len(), 2);
}

/// REQ-9762: two included builds, one inside the other, give one model
/// whichever is merged first.
#[test]
fn an_inner_build_survives_the_merge_of_the_one_around_it() {
    let inner = || {
        let mut inner = config("gradle");
        inner.modules = vec![module(":", "", "src")];
        inner
    };
    let around = || {
        let mut around = config("gradle");
        around.modules = vec![module(":", "", "src"), module(":lib", "lib", "lib/src")];
        around
    };
    let ids_after = |builds: [(ProjectConfig, &str); 2]| -> Vec<String> {
        let mut outer = config("gradle");
        for (nested, rel) in builds {
            merge_build(Path::new("/r"), &mut outer, nested, rel);
        }
        let mut ids: Vec<String> = outer.modules.into_iter().map(|m| m.id).collect();
        ids.sort();
        ids
    };
    let expected = [":a", ":a:lib", ":a:tools"];
    assert_eq!(ids_after([(inner(), "a/tools"), (around(), "a")]), expected);
    assert_eq!(ids_after([(around(), "a"), (inner(), "a/tools")]), expected);
}

/// REQ-8701: an archive both builds use is in the pool once, and each
/// reference of the nested model names the entry that holds it.
#[test]
fn an_archive_both_builds_use_is_pooled_once() {
    let mut outer = config("maven");
    outer.jar_pool = vec![jar("/shared.jar"), jar("/outer.jar")];
    let mut nested = config("gradle");
    let mut shared = jar("/shared.jar");
    shared.source_path = Some("/shared-sources.jar".into());
    nested.jar_pool = vec![jar("/nested.jar"), shared];
    let mut lib = module(":", "", "src");
    let on = |index: usize| ClasspathItem::Archive { index };
    lib.dependency_refs = [1, 0]
        .map(|index| DependencyRef {
            index,
            scope: "compile".into(),
        })
        .into();
    lib.exported_classpath = vec![on(1)];
    lib.compilations = vec![compilation("main", &["src"])];
    lib.compilations[0].classpath = vec![on(0), on(1)];
    nested.modules = vec![lib];

    merge_build(Path::new("/r"), &mut outer, nested, "tool");

    let pool: Vec<&str> = outer.jar_pool.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(pool, ["/shared.jar", "/outer.jar", "/nested.jar"]);
    assert_eq!(
        outer.jar_pool[0].source_path.as_deref(),
        Some("/shared-sources.jar")
    );
    let lib = &outer.modules[0];
    let refs: Vec<usize> = lib.dependency_refs.iter().map(|r| r.index).collect();
    assert_eq!(refs, [0, 2]);
    assert_eq!(lib.exported_classpath, [on(0)]);
    assert_eq!(lib.compilations[0].classpath, [on(2), on(0)]);
}

/// REQ-7067: a build that failed under two builds that include it is on
/// record once.
#[test]
fn a_failure_two_builds_report_is_recorded_once() {
    let failed = |path: &str| FailedBuild {
        downloads: Vec::new(),
        path: path.into(),
        error: "no plugin".into(),
        unresolved_only: false,
    };
    let mut outer = config("gradle");
    outer.failed_builds = vec![failed("b")];
    let mut a = config("gradle");
    a.failed_builds = vec![failed("../b"), failed("../c")];
    merge_build(Path::new("/r"), &mut outer, a, "a");
    assert_eq!(outer.failed_builds, [failed("b"), failed("c")]);
}

/// REQ-9762: a source root a build compiles by an absolute path outside the
/// project is dropped with a warning, once, and doesn't fail the sync.
#[test]
fn an_absolute_source_root_outside_the_project_is_dropped() {
    let mut outer = config("maven");
    let mut app = module(":app", "app", "/r/app/src/main/java");
    app.source_roots
        .push(module("", "", "/shared/src").source_roots.remove(0));
    app.compilations = vec![compilation(
        "main",
        &["/r/app/src/main/java", "/shared/src"],
    )];
    outer.modules = vec![app];

    let warnings = confine_to_root(&mut outer, Path::new("/r"));

    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("/shared/src") && warnings[0].contains(":app"));
    assert_eq!(outer.modules[0].source_roots.len(), 1);
    assert_eq!(
        outer.modules[0].compilations[0].source_roots,
        ["/r/app/src/main/java"]
    );
    outer.relativize_sources(Path::new("/r"));
    assert_eq!(crate::sync::refinement::validate(&outer), Ok(()));
}

/// REQ-9759, REQ-9762: an outer Gradle module in the directory of a nested
/// Maven build has an id that reads like one of that build's, and still
/// supplies the dependency the Maven build names it by.
#[test]
fn a_gradle_module_inside_a_nested_maven_build_supplies_its_dependency() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = crate::sync::build_inputs::resolved(tmp.path());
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
    let warnings = super::wire::wire_nested_maven_to_outer_gradle(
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
