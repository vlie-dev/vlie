// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_core::TargetPlatform;
use vlie_sync_core::config::{
    CompilationConfig, DependencyConfig, ModuleConfig, ModuleCoordinates, SourceRootConfig,
};
use vlie_sync_core::{ClasspathItem, DependencyRef, ModuleDepConfig, ProjectConfig};
use vlie_test_mocks::MemoryWorkspaceSource;

/// Wire the nested Maven build whose modules in `outer` have the ids under
/// `rel`, which in these models no outer module has.
fn wire_nested_maven_to_outer_gradle(
    source: &MemoryWorkspaceSource,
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
    vlie_sync_core::nested::wire::wire_nested_maven_to_outer_gradle_from(
        source, outer, nested_dir, rel, &nested,
    )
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
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
        compiler: None,
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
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

fn coords(group: &str, artifact: &str) -> Option<ModuleCoordinates> {
    Some(ModuleCoordinates {
        group: group.into(),
        artifact: artifact.into(),
    })
}

fn comp_item(module: &str, compilation: &str) -> ClasspathItem {
    ClasspathItem::Compilation {
        module: module.into(),
        compilation: compilation.into(),
    }
}

fn write_pom(source: &mut MemoryWorkspaceSource, dir: &Path, xml: &str) {
    source.file(dir.join("pom.xml"), xml);
}

fn kmp_stdlib_module(api_archive: Option<usize>) -> ModuleConfig {
    let mut stdlib = module(
        ":kotlin-stdlib",
        "libraries/stdlib",
        "libraries/stdlib/jvm/src",
    );
    stdlib.coordinates = coords("org.jetbrains.kotlin", "kotlin-stdlib");
    let mut common_main = compilation("commonMain", &["libraries/stdlib/common/src"]);
    common_main.target_platform = TargetPlatform::Common;
    let mut jvm_main = compilation("jvmMain", &["libraries/stdlib/jvm/src"]);
    jvm_main.target_platform = TargetPlatform::Jvm;
    let mut js_main = compilation("jsMain", &["libraries/stdlib/js/src"]);
    js_main.target_platform = TargetPlatform::Js;
    stdlib.compilations = vec![common_main, jvm_main, js_main];
    stdlib.exported_classpath = vec![comp_item(":kotlin-stdlib", "jvmMain")];
    if let Some(index) = api_archive {
        stdlib
            .exported_classpath
            .push(ClasspathItem::Archive { index });
    }
    stdlib
}

#[test]
fn a_nested_maven_dependency_wires_only_an_unresolved_unique_sibling() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("maven");
    write_pom(
        &mut source,
        &nested_dir,
        r#"<project>
              <dependencyManagement><dependencies>
                <dependency><groupId>g</groupId><artifactId>managed</artifactId></dependency>
              </dependencies></dependencyManagement>
              <build><plugins><plugin><artifactId>p</artifactId><dependencies>
                <dependency><groupId>g</groupId><artifactId>plugindep</artifactId></dependency>
              </dependencies></plugin></plugins></build>
              <dependencies>
                <dependency><groupId>g</groupId><artifactId>api</artifactId></dependency>
                <dependency><groupId>g</groupId><artifactId>testkit</artifactId>
                  <scope>test</scope></dependency>
                <dependency><groupId>ext</groupId><artifactId>resolved</artifactId></dependency>
                <dependency><groupId>g</groupId><artifactId>core</artifactId></dependency>
              </dependencies>
            </project>"#,
    );
    let mut outer = config("gradle");
    for id in [
        ":api",
        ":testkit",
        ":managed",
        ":plugindep",
        ":resolved",
        ":a:core",
        ":b:core",
    ] {
        outer
            .modules
            .push(module(id, id.trim_start_matches(':'), "src"));
    }
    let mut nested = module(":maven", "maven", "maven/src/main/java");
    nested.compilations = vec![
        compilation("main", &["maven/src/main/java"]),
        compilation("test", &["maven/src/test/java"]),
    ];
    let available = root.join("resolved.jar");
    source.file(&available, b"jar");
    let mut resolved = jar(available.to_str().unwrap());
    resolved.group = "ext".into();
    resolved.artifact = "resolved".into();
    nested.dependencies.push(resolved);
    let mut missing = jar(root.join("absent.jar").to_str().unwrap());
    missing.artifact = "api".into();
    let mut other = jar(available.to_str().unwrap());
    other.artifact = "testkit".into();
    outer.jar_pool = vec![missing, other];
    nested.dependency_refs.push(DependencyRef {
        index: 0,
        scope: "compile".into(),
    });
    outer.modules.push(nested);

    wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "maven");

    let wired = outer.modules.last().unwrap();
    let deps: Vec<&str> = wired.module_deps.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(deps, [":api", ":testkit"]);
}

#[test]
fn consumer_visible_wiring_exports_api_and_excludes_private_compile_only_and_boot_jars() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("osgi");
    write_pom(
        &mut source,
        &nested_dir,
        r#"<project>
              <dependencies>
                <dependency><groupId>org.apache.poi</groupId><artifactId>poi</artifactId>
                  <scope>test</scope></dependency>
                <dependency><groupId>org.apache.poi</groupId>
                  <artifactId>poi-ooxml</artifactId><scope>compile</scope></dependency>
              </dependencies>
            </project>"#,
    );

    let mut outer = config("gradle");
    outer.jar_pool = vec![
        jar("/sdk/boot.jar"),
        jar("/m2/api-xmlbeans.jar"),
        jar("/m2/private-impl.jar"),
        jar("/m2/compile-only.jar"),
        jar("/m2/poi-api-commons.jar"),
    ];

    let mut poi = module(":poi", "poi", "poi/src/main/java");
    poi.coordinates = coords("org.apache.poi", "poi");
    poi.exported_classpath = vec![
        comp_item(":poi", "main"),
        ClasspathItem::Archive { index: 4 },
    ];

    let mut private_mod = module(":private-helper", "private-helper", "private/src");
    private_mod.coordinates = coords("org.apache.poi", "private-helper");

    let mut ooxml = module(":poi-ooxml", "poi-ooxml", "poi-ooxml/src/main/java");
    ooxml.coordinates = coords("org.apache.poi", "poi-ooxml");
    let mut ooxml_main = compilation("main", &["poi-ooxml/src/main/java"]);
    ooxml_main.classpath = vec![
        ClasspathItem::Archive { index: 0 },
        ClasspathItem::Archive { index: 1 },
        ClasspathItem::Archive { index: 2 },
        ClasspathItem::Archive { index: 3 },
        comp_item(":poi", "main"),
        comp_item(":private-helper", "main"),
    ];
    ooxml.compilations = vec![ooxml_main];
    ooxml.exported_classpath = vec![
        comp_item(":poi-ooxml", "main"),
        ClasspathItem::Archive { index: 1 },
        comp_item(":poi", "main"),
        ClasspathItem::Archive { index: 4 },
    ];

    let mut osgi = module(":osgi", "osgi", "osgi/src/main/java");
    osgi.unresolved_dependencies = vec![
        "org.apache.poi:poi-ooxml:5.4.1-SNAPSHOT".into(),
        "org.missing:other:1.0".into(),
    ];
    osgi.compilations = vec![
        compilation("main", &["osgi/src/main/java"]),
        compilation("test", &["osgi/src/test/java"]),
    ];

    outer.modules = vec![poi, private_mod, ooxml, osgi];
    wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "osgi");

    let wired = outer.modules.iter().find(|m| m.id == ":osgi").unwrap();
    assert_eq!(wired.unresolved_dependencies, ["org.missing:other:1.0"]);
    let poi_edge = wired.module_deps.iter().find(|d| d.id == ":poi").unwrap();
    assert_eq!(poi_edge.scope, "compile");
    assert!(!wired.module_deps.iter().any(|d| d.id == ":private-helper"));

    let main_cp = &wired
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap()
        .classpath;
    assert_eq!(
        main_cp,
        &[
            comp_item(":poi-ooxml", "main"),
            ClasspathItem::Archive { index: 1 },
            comp_item(":poi", "main"),
            ClasspathItem::Archive { index: 4 },
        ],
    );
}

#[test]
fn kmp_outer_producer_wires_jvm_compilation_in_maven_classpath_order() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("app"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>app</artifactId>
              <dependencies>
                <dependency><groupId>ext</groupId><artifactId>before</artifactId><version>1.0</version></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
                <dependency><groupId>ext</groupId><artifactId>after</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );

    let before_jar = root.join("before.jar");
    let after_jar = root.join("after.jar");
    let api_jar = root.join("annotations.jar");
    let absent_jar = root.join("kotlin-stdlib-2.5.255-SNAPSHOT.jar");
    for p in [&before_jar, &after_jar, &api_jar] {
        source.file(p, b"jar");
    }
    let mk_jar = |p: &Path, g: &str, a: &str| {
        let mut d = jar(p.to_str().unwrap());
        d.group = g.into();
        d.artifact = a.into();
        d
    };

    let mut outer = config("gradle");
    outer.jar_pool = vec![
        mk_jar(&before_jar, "ext", "before"),
        mk_jar(&after_jar, "ext", "after"),
        mk_jar(&api_jar, "org.jetbrains", "annotations"),
        mk_jar(&absent_jar, "org.jetbrains.kotlin", "kotlin-stdlib"),
    ];

    let mut app = module(
        ":libraries:app",
        "libraries/app",
        "libraries/app/src/main/java",
    );
    app.unresolved_dependencies =
        vec!["org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into()];
    app.dependency_refs = vec![
        DependencyRef {
            index: 0,
            scope: "compile".into(),
        },
        DependencyRef {
            index: 1,
            scope: "compile".into(),
        },
        DependencyRef {
            index: 3,
            scope: "test".into(),
        },
    ];
    let mut app_main = compilation("main", &["libraries/app/src/main/java"]);
    app_main.classpath = vec![
        ClasspathItem::Archive { index: 0 },
        ClasspathItem::Archive { index: 1 },
    ];
    let mut app_test = compilation("test", &["libraries/app/src/test/java"]);
    app_test.classpath = vec![
        comp_item(":libraries:app", "main"),
        ClasspathItem::Archive { index: 0 },
        ClasspathItem::Archive { index: 3 },
        ClasspathItem::Archive { index: 1 },
    ];
    app.compilations = vec![app_main, app_test];

    outer.modules = vec![kmp_stdlib_module(Some(2)), app];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let wired = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:app")
        .unwrap();
    assert!(wired.unresolved_dependencies.is_empty());
    assert_eq!(wired.module_deps.len(), 1);
    assert_eq!(wired.module_deps[0].id, ":kotlin-stdlib");
    assert_eq!(wired.module_deps[0].compilation.as_deref(), Some("jvmMain"));
    assert_eq!(
        wired.compilations[0].classpath,
        vec![
            ClasspathItem::Archive { index: 0 },
            comp_item(":kotlin-stdlib", "jvmMain"),
            ClasspathItem::Archive { index: 2 },
            ClasspathItem::Archive { index: 1 },
        ],
    );
    assert_eq!(
        wired.compilations[1].classpath,
        vec![
            comp_item(":libraries:app", "main"),
            ClasspathItem::Archive { index: 0 },
            comp_item(":kotlin-stdlib", "jvmMain"),
            ClasspathItem::Archive { index: 2 },
            ClasspathItem::Archive { index: 1 },
        ],
    );
    assert!(outer.incomplete_compilations().is_empty());
}

#[test]
fn transitive_outer_snapshot_dependencies_wire_through_maven_reactor_siblings() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("tools/kotlin-maven-plugin"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-maven-plugin</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-compiler-embeddable</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-test-only</artifactId><version>2.5.255-SNAPSHOT</version><scope>test</scope></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-optional</artifactId><version>2.5.255-SNAPSHOT</version><optional>true</optional></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("tools/kotlin-maven-plugin-test"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-maven-plugin-test</artifactId>
              <dependencies>
                <dependency><groupId>ext</groupId><artifactId>before</artifactId><version>1.0</version></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-maven-plugin</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
                <dependency><groupId>ext</groupId><artifactId>after</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );

    let before_jar = root.join("before.jar");
    let after_jar = root.join("after.jar");
    source.file(&before_jar, b"jar");
    source.file(&after_jar, b"jar");
    let mut before_dep = jar(before_jar.to_str().unwrap());
    before_dep.group = "ext".into();
    before_dep.artifact = "before".into();
    let mut after_dep = jar(after_jar.to_str().unwrap());
    after_dep.group = "ext".into();
    after_dep.artifact = "after".into();

    let mut outer = config("gradle");
    outer.jar_pool = vec![before_dep, after_dep];

    let mut compiler = module(
        ":kotlin-compiler-embeddable",
        "prepare/compiler-embeddable",
        "prepare/compiler-embeddable/src",
    );
    compiler.coordinates = coords("org.jetbrains.kotlin", "kotlin-compiler-embeddable");
    compiler.exported_classpath = vec![comp_item(":kotlin-compiler-embeddable", "main")];

    let mut test_only = module(":kotlin-test-only", "test-only", "test-only/src");
    test_only.coordinates = coords("org.jetbrains.kotlin", "kotlin-test-only");
    let mut optional_mod = module(":kotlin-optional", "optional", "optional/src");
    optional_mod.coordinates = coords("org.jetbrains.kotlin", "kotlin-optional");

    let mut plugin = module(
        ":libraries:tools:kotlin-maven-plugin",
        "libraries/tools/kotlin-maven-plugin",
        "libraries/tools/kotlin-maven-plugin/src/main/java",
    );
    plugin.coordinates = coords("org.jetbrains.kotlin", "kotlin-maven-plugin");
    plugin.unresolved_dependencies = vec![
        "org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into(),
        "org.jetbrains.kotlin:kotlin-compiler-embeddable:2.5.255-SNAPSHOT".into(),
    ];
    plugin.compilations = vec![compilation(
        "main",
        &["libraries/tools/kotlin-maven-plugin/src/main/java"],
    )];

    let mut plugin_test = module(
        ":libraries:tools:kotlin-maven-plugin-test",
        "libraries/tools/kotlin-maven-plugin-test",
        "libraries/tools/kotlin-maven-plugin-test/src/main/java",
    );
    plugin_test.coordinates = coords("org.jetbrains.kotlin", "kotlin-maven-plugin-test");
    plugin_test.unresolved_dependencies = vec![
        "org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into(),
        "org.jetbrains.kotlin:kotlin-compiler-embeddable:2.5.255-SNAPSHOT".into(),
    ];
    plugin_test.module_deps = vec![ModuleDepConfig {
        id: ":libraries:tools:kotlin-maven-plugin".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    }];
    let mut pt_main = compilation(
        "main",
        &["libraries/tools/kotlin-maven-plugin-test/src/main/java"],
    );
    pt_main.classpath = vec![
        ClasspathItem::Archive { index: 0 },
        comp_item(":libraries:tools:kotlin-maven-plugin", "main"),
        ClasspathItem::Archive { index: 1 },
    ];
    plugin_test.compilations = vec![pt_main];

    outer.modules = vec![
        kmp_stdlib_module(None),
        compiler,
        test_only,
        optional_mod,
        plugin,
        plugin_test,
    ];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let wired = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:tools:kotlin-maven-plugin-test")
        .unwrap();
    assert!(wired.unresolved_dependencies.is_empty());
    assert_eq!(
        wired.compilations[0].classpath,
        vec![
            ClasspathItem::Archive { index: 0 },
            comp_item(":libraries:tools:kotlin-maven-plugin", "main"),
            comp_item(":kotlin-stdlib", "jvmMain"),
            comp_item(":kotlin-compiler-embeddable", "main"),
            ClasspathItem::Archive { index: 1 },
        ],
    );
    assert!(
        !wired
            .module_deps
            .iter()
            .any(|d| d.id == ":kotlin-test-only" || d.id == ":kotlin-optional")
    );
    assert!(outer.incomplete_compilations().is_empty());
}

#[test]
fn ambiguous_outer_artifact_name_warns_and_keeps_compilation_incomplete() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("maven");
    write_pom(
        &mut source,
        &nested_dir,
        r#"<project>
              <groupId>org.example</groupId><artifactId>consumer</artifactId>
              <dependencies>
                <dependency><groupId>org.example</groupId><artifactId>shared-core</artifactId><version>1.0-SNAPSHOT</version></dependency>
                <dependency><groupId>org.missing</groupId><artifactId>absent</artifactId><version>2.0-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );

    let mut outer = config("gradle");
    for id in [":a:shared-core", ":b:shared-core"] {
        let mut m = module(id, id.trim_start_matches(':'), "src");
        m.coordinates = coords("org.example", "shared-core");
        outer.modules.push(m);
    }
    let mut consumer = module(":maven", "maven", "maven/src/main/java");
    consumer.unresolved_dependencies = vec![
        "org.example:shared-core:1.0-SNAPSHOT".into(),
        "org.missing:absent:2.0-SNAPSHOT".into(),
    ];
    consumer.compilations = vec![
        compilation("main", &["maven/src/main/java"]),
        compilation("test", &["maven/src/test/java"]),
    ];
    outer.modules.push(consumer);

    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "maven");

    assert_eq!(warnings.len(), 1);
    assert!(
        warnings[0].contains("org.example:shared-core:1.0-SNAPSHOT")
            && warnings[0].contains(":a:shared-core")
            && warnings[0].contains(":b:shared-core"),
    );
    let wired = outer.modules.iter().find(|m| m.id == ":maven").unwrap();
    assert!(wired.module_deps.is_empty());
    assert_eq!(
        wired.unresolved_dependencies,
        [
            "org.example:shared-core:1.0-SNAPSHOT",
            "org.missing:absent:2.0-SNAPSHOT",
        ]
    );
    assert!(wired.compilations[0].classpath_incomplete);
    assert!(wired.compilations[1].classpath_incomplete);
    assert!(!outer.is_complete());
    let incomplete = outer.incomplete_compilations();
    assert!(incomplete.contains(&(":maven".into(), "main".into())));
    assert!(incomplete.contains(&(":maven".into(), "test".into())));
}

#[test]
fn last_or_model_only_sibling_anchors_transitive_closure_before_trailing_archives() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("sib"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>sib</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-reflect</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );
    // Consumer's POM lists `sib` as its LAST dependency (no later POM dep),
    // yet `comp.classpath` has a resolved trailing transitive archive after `sib`.
    write_pom(
        &mut source,
        &nested_dir.join("consumer"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>consumer</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>sib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );

    let trailing_jar = root.join("trailing.jar");
    source.file(&trailing_jar, b"jar");
    let mut outer = config("gradle");
    outer.jar_pool = vec![jar(trailing_jar.to_str().unwrap())];

    let mut reflect = module(
        ":kotlin-reflect",
        "libraries/reflect",
        "libraries/reflect/src",
    );
    reflect.coordinates = coords("org.jetbrains.kotlin", "kotlin-reflect");
    reflect.exported_classpath = vec![comp_item(":kotlin-reflect", "main")];

    let mut sib = module(
        ":libraries:sib",
        "libraries/sib",
        "libraries/sib/src/main/java",
    );
    sib.coordinates = coords("org.jetbrains.kotlin", "sib");
    sib.compilations = vec![compilation("main", &["libraries/sib/src/main/java"])];

    let mut consumer = module(
        ":libraries:consumer",
        "libraries/consumer",
        "libraries/consumer/src/main/java",
    );
    consumer.coordinates = coords("org.jetbrains.kotlin", "consumer");
    let mut main = compilation("main", &["libraries/consumer/src/main/java"]);
    main.classpath = vec![
        comp_item(":libraries:sib", "main"),
        ClasspathItem::Archive { index: 0 },
    ];
    consumer.compilations = vec![main];

    outer.modules = vec![kmp_stdlib_module(None), reflect, sib, consumer];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let wired = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:consumer")
        .unwrap();
    assert_eq!(
        wired.compilations[0].classpath,
        vec![
            comp_item(":libraries:sib", "main"),
            comp_item(":kotlin-stdlib", "jvmMain"),
            comp_item(":kotlin-reflect", "main"),
            ClasspathItem::Archive { index: 0 },
        ],
        "transitive closure must stay anchored immediately after the introducing sibling"
    );
}

#[test]
fn optional_reactor_sibling_edge_is_not_bypassed_by_model_module_deps() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("d"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>d</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("c"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>c</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>d</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("f"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>f</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-reflect</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("e"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>e</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>f</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("b"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>b</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>c</artifactId><version>1.0</version><optional>true</optional></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>e</artifactId><version>1.0</version><scope>provided</scope></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("a"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>a</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>b</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );

    let mut outer = config("gradle");
    let mut reflect = module(
        ":kotlin-reflect",
        "libraries/reflect",
        "libraries/reflect/src",
    );
    reflect.coordinates = coords("org.jetbrains.kotlin", "kotlin-reflect");
    reflect.exported_classpath = vec![comp_item(":kotlin-reflect", "main")];

    let mk_nested = |name: &str| {
        let mut m = module(
            &format!(":libraries:{name}"),
            &format!("libraries/{name}"),
            &format!("libraries/{name}/src"),
        );
        m.coordinates = coords("org.jetbrains.kotlin", name);
        m.compilations = vec![compilation("main", &[&format!("libraries/{name}/src")])];
        m
    };
    let d = mk_nested("d");
    let c = mk_nested("c");
    let f = mk_nested("f");
    let e = mk_nested("e");
    let mut b = mk_nested("b");
    // Synced Maven model writes flattened `module_deps` for `b` (including
    // `d` reached through optional `c`, and `f` reached through provided `e`).
    b.module_deps = [
        ":libraries:c",
        ":libraries:d",
        ":libraries:e",
        ":libraries:f",
    ]
    .into_iter()
    .map(|id| ModuleDepConfig {
        id: id.into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    })
    .collect();
    let mut a = mk_nested("a");
    a.module_deps = vec![ModuleDepConfig {
        id: ":libraries:b".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    }];

    outer.modules = vec![kmp_stdlib_module(None), reflect, d, c, f, e, b, a];
    wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    let mod_b = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:b")
        .unwrap();
    let mod_a = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:a")
        .unwrap();
    assert!(
        mod_b
            .module_deps
            .iter()
            .any(|dep| dep.id == ":kotlin-stdlib")
            && mod_b
                .module_deps
                .iter()
                .any(|dep| dep.id == ":kotlin-reflect"),
        "b directly depends on optional c and provided e so b gets their transitive outer snapshots"
    );
    assert!(
        !mod_a
            .module_deps
            .iter()
            .any(|dep| dep.id == ":kotlin-stdlib")
            && !mod_a
                .module_deps
                .iter()
                .any(|dep| dep.id == ":kotlin-reflect"),
        "a must not inherit outer snapshots through flattened model edges behind optional or provided POM edges"
    );
}

#[test]
fn unmatched_transitive_unresolved_coordinate_propagates_to_clean_consumer() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("sib"),
        r#"<project>
              <groupId>org.example</groupId><artifactId>sib</artifactId>
              <dependencies>
                <dependency><groupId>org.missing</groupId><artifactId>trans-dep</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("consumer"),
        r#"<project>
              <groupId>org.example</groupId><artifactId>consumer</artifactId>
              <dependencies>
                <dependency><groupId>org.example</groupId><artifactId>sib</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );

    let mut outer = config("gradle");
    let mut sib = module(":libraries:sib", "libraries/sib", "libraries/sib/src");
    sib.coordinates = coords("org.example", "sib");
    sib.unresolved_dependencies = vec!["org.missing:trans-dep:1.0".into()];
    sib.compilations = vec![compilation("main", &["libraries/sib/src"])];

    let mut consumer = module(
        ":libraries:consumer",
        "libraries/consumer",
        "libraries/consumer/src",
    );
    consumer.coordinates = coords("org.example", "consumer");
    // Consumer's unresolved list starts empty.
    consumer.compilations = vec![compilation("main", &["libraries/consumer/src"])];

    outer.modules = vec![sib, consumer];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    let wired = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:consumer")
        .unwrap();
    assert_eq!(wired.unresolved_dependencies, ["org.missing:trans-dep:1.0"]);
    assert!(wired.compilations[0].classpath_incomplete);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains(":libraries:consumer") && w.contains("org.missing:trans-dep:1.0")),
        "expected warning for propagated unresolved coordinate: {warnings:?}"
    );
    assert!(
        outer
            .incomplete_compilations()
            .contains(&(":libraries:consumer".into(), "main".into()))
    );
}

#[test]
fn no_jvm_producer_and_incomplete_api_export_keep_consumer_incomplete() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("js-consumer"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>js-consumer</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-js-only</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("partial-consumer"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>partial-consumer</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );

    let mut outer = config("gradle");

    let mut js_only = module(":kotlin-js-only", "js-only", "js-only/src");
    js_only.coordinates = coords("org.jetbrains.kotlin", "kotlin-js-only");
    let mut js_main = compilation("jsMain", &["js-only/src"]);
    js_main.target_platform = TargetPlatform::Js;
    js_only.compilations = vec![js_main];

    let mut partial_stdlib = kmp_stdlib_module(None);
    partial_stdlib.exported_classpath_incomplete = true;

    let mut js_consumer = module(
        ":libraries:js-consumer",
        "libraries/js-consumer",
        "libraries/js-consumer/src",
    );
    js_consumer.compilations = vec![compilation("main", &["libraries/js-consumer/src"])];

    let mut partial_consumer = module(
        ":libraries:partial-consumer",
        "libraries/partial-consumer",
        "libraries/partial-consumer/src",
    );
    partial_consumer.unresolved_dependencies =
        vec!["org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into()];
    partial_consumer.compilations = vec![compilation("main", &["libraries/partial-consumer/src"])];

    outer.modules = vec![js_only, partial_stdlib, js_consumer, partial_consumer];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    let js_c = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:js-consumer")
        .unwrap();
    assert!(js_c.module_deps.is_empty());
    assert_eq!(
        js_c.unresolved_dependencies,
        ["org.jetbrains.kotlin:kotlin-js-only:2.5.255-SNAPSHOT"]
    );
    assert!(js_c.compilations[0].classpath_incomplete);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains(":libraries:js-consumer") && w.contains(":kotlin-js-only")),
        "expected no-JVM producer warning: {warnings:?}"
    );

    let part_c = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:partial-consumer")
        .unwrap();
    assert_eq!(
        part_c.compilations[0].classpath,
        vec![comp_item(":kotlin-stdlib", "jvmMain")],
        "resolved portion of incomplete API export still wires"
    );
    assert_eq!(
        part_c.unresolved_dependencies,
        ["org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT"],
        "incomplete API export must not clear consumer unresolved_dependencies"
    );
    assert!(part_c.compilations[0].classpath_incomplete);
    assert!(
        warnings
            .iter()
            .any(|w| w.contains(":libraries:partial-consumer") && w.contains("incomplete")),
        "expected incomplete API export warning: {warnings:?}"
    );
}

#[test]
fn three_level_reactor_chain_wires_outer_snapshot_without_readding_unresolved() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("c"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>c</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("b"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>b</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>c</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("a"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>a</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>b</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );

    let mut outer = config("gradle");
    let mut c = module(":libraries:c", "libraries/c", "libraries/c/src");
    c.coordinates = coords("org.jetbrains.kotlin", "c");
    c.unresolved_dependencies = vec!["org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into()];
    c.compilations = vec![compilation("main", &["libraries/c/src"])];

    let mut b = module(":libraries:b", "libraries/b", "libraries/b/src");
    b.coordinates = coords("org.jetbrains.kotlin", "b");
    b.unresolved_dependencies = vec!["org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into()];
    b.compilations = vec![compilation("main", &["libraries/b/src"])];

    let mut a = module(":libraries:a", "libraries/a", "libraries/a/src");
    a.coordinates = coords("org.jetbrains.kotlin", "a");
    a.unresolved_dependencies = vec!["org.jetbrains.kotlin:kotlin-stdlib:2.5.255-SNAPSHOT".into()];
    a.compilations = vec![compilation("main", &["libraries/a/src"])];

    outer.modules = vec![kmp_stdlib_module(None), c, b, a];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    assert!(warnings.is_empty(), "unexpected warnings: {warnings:?}");
    let mod_a = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:a")
        .unwrap();
    assert!(mod_a.module_deps.iter().any(|d| d.id == ":kotlin-stdlib"));
    assert!(mod_a.unresolved_dependencies.is_empty());
    assert!(!mod_a.compilations[0].classpath_incomplete);
    assert!(outer.incomplete_compilations().is_empty());
}

#[test]
fn non_transitive_sibling_unresolved_coordinates_do_not_leak_to_consumer() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("c"),
        r#"<project>
              <groupId>org.example</groupId><artifactId>c</artifactId>
              <dependencies>
                <dependency><groupId>org.missing</groupId><artifactId>test-only</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("d"),
        r#"<project>
              <groupId>org.example</groupId><artifactId>d</artifactId>
              <dependencies>
                <dependency><groupId>org.missing</groupId><artifactId>opt-only</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("b"),
        r#"<project>
              <groupId>org.example</groupId><artifactId>b</artifactId>
              <dependencies>
                <dependency><groupId>org.example</groupId><artifactId>c</artifactId><version>1.0</version><scope>test</scope></dependency>
                <dependency><groupId>org.example</groupId><artifactId>d</artifactId><version>1.0</version><optional>true</optional></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("a"),
        r#"<project>
              <groupId>org.example</groupId><artifactId>a</artifactId>
              <dependencies>
                <dependency><groupId>org.example</groupId><artifactId>b</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );

    let mut outer = config("gradle");
    let mut c = module(":libraries:c", "libraries/c", "libraries/c/src");
    c.coordinates = coords("org.example", "c");
    c.unresolved_dependencies = vec!["org.missing:test-only:1.0".into()];
    c.compilations = vec![compilation("main", &["libraries/c/src"])];

    let mut d = module(":libraries:d", "libraries/d", "libraries/d/src");
    d.coordinates = coords("org.example", "d");
    d.unresolved_dependencies = vec!["org.missing:opt-only:1.0".into()];
    d.compilations = vec![compilation("main", &["libraries/d/src"])];

    let mut b = module(":libraries:b", "libraries/b", "libraries/b/src");
    b.coordinates = coords("org.example", "b");
    b.unresolved_dependencies = vec![
        "org.missing:test-only:1.0".into(),
        "org.missing:opt-only:1.0".into(),
    ];
    b.compilations = vec![compilation("main", &["libraries/b/src"])];

    let mut a = module(":libraries:a", "libraries/a", "libraries/a/src");
    a.coordinates = coords("org.example", "a");
    a.compilations = vec![compilation("main", &["libraries/a/src"])];

    outer.modules = vec![c, d, b, a];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    let mod_a = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:a")
        .unwrap();
    assert!(
        mod_a.unresolved_dependencies.is_empty(),
        "test-scoped and optional sibling unresolved coordinates must not leak to consumer: {:?}",
        mod_a.unresolved_dependencies
    );
    assert!(!mod_a.compilations[0].classpath_incomplete);
    assert!(
        !warnings.iter().any(|w| w.contains(":libraries:a")),
        "consumer a must not receive warnings for non-transitive sibling deps: {warnings:?}"
    );
}

#[test]
fn mixed_absent_archive_and_omitted_transitive_preserves_sibling_order() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("libraries");
    write_pom(
        &mut source,
        &nested_dir.join("sib"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>sib</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-stdlib</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>kotlin-reflect</artifactId><version>2.5.255-SNAPSHOT</version></dependency>
              </dependencies>
            </project>"#,
    );
    write_pom(
        &mut source,
        &nested_dir.join("consumer"),
        r#"<project>
              <groupId>org.jetbrains.kotlin</groupId><artifactId>consumer</artifactId>
              <dependencies>
                <dependency><groupId>org.jetbrains.kotlin</groupId><artifactId>sib</artifactId><version>1.0</version></dependency>
              </dependencies>
            </project>"#,
    );

    let absent_stdlib = root.join("kotlin-stdlib-2.5.255-SNAPSHOT.jar");
    let after_jar = root.join("after.jar");
    source.file(&after_jar, b"jar");
    let mut absent_dep = jar(absent_stdlib.to_str().unwrap());
    absent_dep.group = "org.jetbrains.kotlin".into();
    absent_dep.artifact = "kotlin-stdlib".into();

    let mut outer = config("gradle");
    outer.jar_pool = vec![absent_dep, jar(after_jar.to_str().unwrap())];

    let mut reflect = module(
        ":kotlin-reflect",
        "libraries/reflect",
        "libraries/reflect/src",
    );
    reflect.coordinates = coords("org.jetbrains.kotlin", "kotlin-reflect");
    reflect.exported_classpath = vec![comp_item(":kotlin-reflect", "main")];

    let mut sib = module(":libraries:sib", "libraries/sib", "libraries/sib/src");
    sib.coordinates = coords("org.jetbrains.kotlin", "sib");
    sib.compilations = vec![compilation("main", &["libraries/sib/src"])];

    let mut consumer = module(
        ":libraries:consumer",
        "libraries/consumer",
        "libraries/consumer/src",
    );
    consumer.coordinates = coords("org.jetbrains.kotlin", "consumer");
    let mut main = compilation("main", &["libraries/consumer/src"]);
    main.classpath = vec![
        comp_item(":libraries:sib", "main"),
        ClasspathItem::Archive { index: 0 },
        ClasspathItem::Archive { index: 1 },
    ];
    let mut test = compilation("test", &["libraries/consumer/test"]);
    test.scopes.push("test".into());
    test.classpath = vec![
        ClasspathItem::Archive { index: 1 },
        comp_item(":libraries:sib", "main"),
        ClasspathItem::Archive { index: 0 },
    ];
    consumer.compilations = vec![main, test];

    outer.modules = vec![kmp_stdlib_module(None), reflect, sib, consumer];
    wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "libraries");

    let wired = outer
        .modules
        .iter()
        .find(|m| m.id == ":libraries:consumer")
        .unwrap();
    assert_eq!(
        wired.compilations[0].classpath,
        vec![
            comp_item(":libraries:sib", "main"),
            comp_item(":kotlin-stdlib", "jvmMain"),
            comp_item(":kotlin-reflect", "main"),
            ClasspathItem::Archive { index: 1 },
        ],
        "replacing an absent archive in place must advance the sibling cursor so later transitives stay in order"
    );
    assert_eq!(
        wired.compilations[1].classpath,
        vec![
            ClasspathItem::Archive { index: 1 },
            comp_item(":libraries:sib", "main"),
            comp_item(":kotlin-stdlib", "jvmMain"),
            comp_item(":kotlin-reflect", "main"),
        ],
        "each compilation advances the cursor at its own sibling position"
    );
}

/// Separate missing dependencies enter at their own POM positions. A
/// legacy exported-project edge cycle contributes each JVM output once.
#[test]
fn separate_maven_insertion_points_preserve_order_through_an_export_cycle() {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    let nested_dir = root.join("consumer");
    write_pom(
        &mut source,
        &nested_dir,
        r#"<project><dependencies>
            <dependency><groupId>g</groupId><artifactId>first</artifactId></dependency>
            <dependency><groupId>ext</groupId><artifactId>middle</artifactId></dependency>
            <dependency><groupId>g</groupId><artifactId>second</artifactId></dependency>
            <dependency><groupId>ext</groupId><artifactId>last</artifactId></dependency>
        </dependencies></project>"#,
    );
    let mut outer = config("gradle");
    for artifact in ["middle", "last"] {
        let path = root.join(format!("{artifact}.jar"));
        source.file(&path, "jar");
        let mut archive = jar(path.to_str().unwrap());
        archive.group = "ext".into();
        archive.artifact = artifact.into();
        outer.jar_pool.push(archive);
    }
    let edge = |id: &str| ModuleDepConfig {
        id: id.into(),
        scope: "compile".into(),
        exported: true,
        compilation: None,
    };
    let mut first = module(":first", "first", "first/src");
    first.coordinates = coords("g", "first");
    first.module_deps.push(edge(":shared"));
    let mut first_main = compilation("main", &["first/src"]);
    first_main.classpath.push(comp_item(":shared", "main"));
    first.compilations.push(first_main);
    let mut shared = module(":shared", "shared", "shared/src");
    shared.module_deps.push(edge(":first"));
    let mut shared_main = compilation("main", &["shared/src"]);
    shared_main.classpath.push(comp_item(":first", "main"));
    shared.compilations.push(shared_main);
    let mut second = module(":second", "second", "second/src");
    second.coordinates = coords("g", "second");
    let mut consumer = module(":consumer", "consumer", "consumer/src");
    consumer.unresolved_dependencies = vec!["g:first:1".into(), "g:second:1".into()];
    consumer.dependency_refs = (0..2)
        .map(|index| DependencyRef {
            index,
            scope: "compile".into(),
        })
        .collect();
    let mut main = compilation("main", &["consumer/src"]);
    main.classpath = vec![
        ClasspathItem::Archive { index: 0 },
        ClasspathItem::Archive { index: 1 },
    ];
    consumer.compilations.push(main);
    outer.modules = vec![first, shared, second, consumer];
    let warnings = wire_nested_maven_to_outer_gradle(&source, &mut outer, &nested_dir, "consumer");
    assert!(warnings.is_empty(), "{warnings:?}");
    let wired = outer.modules.last().unwrap();
    assert!(wired.unresolved_dependencies.is_empty());
    assert_eq!(
        wired.compilations[0].classpath,
        [
            comp_item(":first", "main"),
            comp_item(":shared", "main"),
            ClasspathItem::Archive { index: 0 },
            comp_item(":second", "main"),
            ClasspathItem::Archive { index: 1 },
        ]
    );
    assert!(!wired.compilations[0].classpath_incomplete);
    assert_eq!(
        wired
            .module_deps
            .iter()
            .map(|edge| edge.id.as_str())
            .collect::<Vec<_>>(),
        [":first", ":shared", ":second"]
    );
}
