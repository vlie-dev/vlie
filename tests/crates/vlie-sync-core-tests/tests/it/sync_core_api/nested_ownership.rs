// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_sync_core::config::{
    ClasspathItem, CompilationConfig, CompilationReference, CompilerConfig, DependencyConfig,
    DependencyRef, ModuleConfig, ModuleDepConfig, ProjectConfig, SourceFilter, SourceRootConfig,
};

use vlie_sync_core::nested::merge_build_from;
use vlie_sync_core::nested::paths::confine_to_root_from;
use vlie_test_mocks::MemoryWorkspaceSource;

/// The Kotlin compiler settings of `version`, with nothing else set.
fn kotlin(version: &str) -> CompilerConfig {
    CompilerConfig {
        kotlin_plugin_ids: Default::default(),
        java_release: None,
        java_source: None,
        java_target: None,
        kotlin_version: Some(version.into()),
        kotlin_api_version: None,
        kotlin_language_version: None,
        annotation_processors: Vec::new(),
        java_compiler_args: Vec::new(),
        java_compiler_command_line: false,
        kotlin_compiler_args: Vec::new(),
    }
}

fn src_root(path: &str, lang: Option<&str>) -> SourceRootConfig {
    SourceRootConfig {
        path: path.into(),
        kind: if lang.is_some() { "source" } else { "resource" }.into(),
        language: lang.map(str::to_string),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    }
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
        build_system: Some(build_system.into()),
        modules: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
    }
}

fn module(id: &str, path: &str, root: &str) -> ModuleConfig {
    ModuleConfig {
        id: id.into(),
        display_name: None,
        path: Some(path.into()),
        source_roots: vec![src_root(root, Some("java"))],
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

#[test]
fn outer_resource_roots_and_excluded_subtrees_do_not_remove_nested_sources() {
    let mut outer = config("maven");
    let mut core = module(":core", "core", "core/src/main/java");
    core.source_roots[0].excludes = vec!["**/excluded/**".into()];
    core.source_roots
        .push(src_root("core/src/main/resources", None));
    core.compilations = vec![compilation("main", &["core/src/main/java"])];
    outer.modules.push(core);

    let mut nested = config("gradle");
    let mut sub = module(":", "", "../core/src/main/resources/gen");
    sub.source_roots.push(src_root(
        "../core/src/main/java/com/foo/excluded",
        Some("java"),
    ));
    sub.compilations = vec![compilation(
        "main",
        &[
            "../core/src/main/resources/gen",
            "../core/src/main/java/com/foo/excluded",
        ],
    )];
    nested.modules.push(sub);

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "nested",
    );
    let merged = outer.modules.iter().find(|m| m.id == ":nested").unwrap();
    assert_eq!(merged.source_roots.len(), 2);
    assert_eq!(merged.compilations.len(), 1);
    assert_eq!(merged.compilations[0].source_roots.len(), 2);
}

#[test]
fn distinct_nested_compilation_view_is_preserved_for_multi_target_analysis() {
    let mut outer = config("maven");
    outer.jar_pool.push(jar("/m2/jre-target.jar"));
    let mut core = module(":core", "core", "core/src/main/java");
    core.dependency_refs.push(DependencyRef {
        index: 0,
        scope: "compile".into(),
    });
    let mut core_main = compilation("main", &["core/src/main/java"]);
    core_main.classpath = vec![ClasspathItem::Archive { index: 0 }];
    core.compilations = vec![core_main];
    core.compiler = Some(CompilerConfig {
        kotlin_plugin_ids: Default::default(),
        java_release: Some(17),
        java_source: None,
        java_target: None,
        kotlin_version: None,
        kotlin_api_version: None,
        kotlin_language_version: None,
        annotation_processors: Vec::new(),
        java_compiler_args: Vec::new(),
        java_compiler_command_line: false,
        kotlin_compiler_args: Vec::new(),
    });
    outer.modules.push(core);

    let mut nested = config("gradle");
    nested.jar_pool.push(jar("/sdk/android-target.jar"));
    let mut android = module(":", "", "../core/src/main/java");
    android.dependency_refs.push(DependencyRef {
        index: 0,
        scope: "compile".into(),
    });
    let mut android_main = compilation("main", &["../core/src/main/java"]);
    android_main.java_source = Some(11);
    android_main.classpath = vec![ClasspathItem::Archive { index: 0 }];
    android.compilations = vec![android_main];
    nested.modules.push(android);

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "android-app",
    );

    let merged = outer
        .modules
        .iter()
        .find(|m| m.id == ":android-app")
        .unwrap();
    assert_eq!(
        merged.compilations.len(),
        1,
        "REQ-9906: distinct target compilation view must be preserved"
    );
    assert_eq!(
        merged.compilations[0].classpath,
        [ClasspathItem::Archive { index: 1 }]
    );
}

#[test]
fn emptied_nested_compilation_with_two_outer_owners_redirects_all_owners_in_order() {
    let mut outer = config("maven");
    let mut mod_a = module(":mod-a", "mod-a", "mod-a/src/main/java");
    mod_a.compilations = vec![compilation("main", &["mod-a/src/main/java"])];
    let mut mod_b = module(":mod-b", "mod-b", "mod-b/src/main/java");
    mod_b.compilations = vec![compilation("main", &["mod-b/src/main/java"])];
    outer.modules = vec![mod_a, mod_b];

    let mut nested = config("gradle");
    let mut lint = module(":", "", "../mod-a/src/main/java");
    lint.source_roots
        .push(src_root("../mod-b/src/main/java", Some("java")));
    let mut lint_test = compilation("test", &["src/test/java"]);
    lint_test.depends_on = vec!["main".into()];
    lint.compilations = vec![
        compilation(
            "main",
            &["../mod-a/src/main/java", "../mod-b/src/main/java"],
        ),
        lint_test,
    ];
    let mut consumer = module(":consumer", "consumer", "consumer/src/main/java");
    consumer.module_deps = vec![ModuleDepConfig {
        id: ":".into(),
        scope: "compile".into(),
        exported: false,
        compilation: None,
    }];
    let mut consumer_main = compilation("main", &["consumer/src/main/java"]);
    consumer_main.classpath = vec![ClasspathItem::Compilation {
        module: ":".into(),
        compilation: "main".into(),
    }];
    consumer.compilations = vec![consumer_main];
    nested.modules = vec![lint, consumer];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "lint",
    );
    let expected = vec![
        ClasspathItem::Compilation {
            module: ":mod-a".into(),
            compilation: "main".into(),
        },
        ClasspathItem::Compilation {
            module: ":mod-b".into(),
            compilation: "main".into(),
        },
    ];
    let merged_lint = outer.modules.iter().find(|m| m.id == ":lint").unwrap();
    assert_eq!(merged_lint.compilations.len(), 1);
    assert!(merged_lint.compilations[0].depends_on.is_empty());
    assert_eq!(merged_lint.compilations[0].classpath, expected);
    let merged_consumer = outer
        .modules
        .iter()
        .find(|m| m.id == ":lint:consumer")
        .unwrap();
    assert_eq!(merged_consumer.compilations[0].classpath, expected);
    let consumer_dep_ids: Vec<&str> = merged_consumer
        .module_deps
        .iter()
        .map(|d| d.id.as_str())
        .collect();
    assert_eq!(consumer_dep_ids, [":mod-a", ":mod-b"]);
}

#[test]
fn empty_classpath_is_a_different_view_from_an_outer_library() {
    let mut outer = config("maven");
    outer.jar_pool.push(jar("/libs/outer.jar"));
    let mut lib = module(":lib", "lib", "lib/src");
    let mut main = compilation("main", &["lib/src"]);
    main.classpath.push(ClasspathItem::Archive { index: 0 });
    lib.compilations.push(main);
    outer.modules.push(lib);

    let mut nested = config("gradle");
    let mut sub = module(":", "", "../lib/src");
    sub.compilations.push(compilation("main", &["../lib/src"]));
    nested.modules.push(sub);
    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "nested",
    );
    assert_eq!(outer.modules[1].compilations.len(), 1);
}

#[test]
fn a_wildcard_exclusion_may_cover_part_of_a_nested_directory() {
    let mut outer = config("maven");
    let mut lib = module(":lib", "lib", "lib/src");
    lib.source_roots[0].excludes.push("*/generated/**".into());
    outer.modules.push(lib);

    let mut nested = config("gradle");
    nested.modules.push(module(":", "", "../lib/src/p"));
    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "nested",
    );
    assert_eq!(outer.modules[1].source_roots.len(), 1);
}

#[test]
fn a_friend_of_an_emptied_compilation_of_its_module_is_redirected() {
    let mut outer = config("maven");
    let mut mod_a = module(":mod-a", "mod-a", "mod-a/src/main/java");
    mod_a.compilations = vec![compilation("main", &["mod-a/src/main/java"])];
    outer.modules = vec![mod_a];

    let mut nested = config("gradle");
    let mut lint = module(":", "", "../mod-a/src/main/java");
    let mut lint_test = compilation("test", &["src/test/java"]);
    lint_test.depends_on = vec!["main".into()];
    lint_test.friend_compilations = vec!["main".into()];
    lint.compilations = vec![compilation("main", &["../mod-a/src/main/java"]), lint_test];
    nested.modules = vec![lint];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "lint",
    );
    let merged = outer.modules.iter().find(|m| m.id == ":lint").unwrap();
    let test = merged
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert!(test.depends_on.is_empty());
    assert!(test.friend_compilations.is_empty());
    let owner = CompilationReference {
        module: ":mod-a".into(),
        compilation: "main".into(),
    };
    assert_eq!(test.friend_module_compilations, [owner]);
    vlie_sync_core::refinement::validate(&outer).unwrap();
}

#[test]
fn an_outer_compilation_that_selects_files_owns_no_whole_nested_root() {
    let mut outer = config("maven");
    let mut core = module(":core", "core", "core/src");
    let mut java9 = compilation("java9", &["core/src"]);
    java9.source_filter = Some(SourceFilter {
        includes: vec!["module-info.java".into()],
        excludes: Vec::new(),
    });
    core.compilations = vec![java9];
    outer.modules.push(core);

    let mut nested = config("gradle");
    let mut sub = module(":", "", "../core/src");
    sub.compilations = vec![compilation("main", &["../core/src"])];
    nested.modules.push(sub);

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "sub",
    );
    let merged = outer.modules.iter().find(|m| m.id == ":sub").unwrap();
    assert_eq!(merged.compilations.len(), 1);
    assert_eq!(merged.compilations[0].source_roots, ["core/src"]);
}

/// REQ-9906, REQ-1113: borrowed source roots with matching resolved archives
/// and options must NOT collapse when one view is incomplete and the other is
/// complete, in either direction (outer incomplete / nested complete, or outer
/// complete / nested incomplete).
#[test]
fn borrowed_root_views_with_different_completeness_are_preserved_in_both_directions() {
    // Direction 1: outer incomplete (classpath_incomplete), nested complete.
    {
        let mut outer = config("gradle");
        let mut core = module(":core", "core", "core/src");
        let mut outer_main = compilation("main", &["core/src"]);
        outer_main.classpath_incomplete = true;
        core.compilations = vec![outer_main];
        outer.modules = vec![core];

        let mut nested = config("gradle");
        let mut sub = module(":", "", "../core/src");
        sub.compilations = vec![compilation("main", &["../core/src"])];
        nested.modules = vec![sub];

        merge_build_from(
            &MemoryWorkspaceSource::new("/r"),
            Path::new("/r"),
            &mut outer,
            nested,
            "sub",
        );
        let merged = outer.modules.iter().find(|m| m.id == ":sub").unwrap();
        assert_eq!(merged.compilations.len(), 1);
        assert_eq!(merged.compilations[0].source_roots, ["core/src"]);
        assert!(!merged.compilations[0].classpath_incomplete);
    }

    // Direction 2: outer complete, nested incomplete (unresolved_dependencies).
    {
        let mut outer = config("gradle");
        let mut core = module(":core", "core", "core/src");
        core.compilations = vec![compilation("main", &["core/src"])];
        outer.modules = vec![core];

        let mut nested = config("maven");
        let mut sub = module(":", "", "../core/src");
        sub.unresolved_dependencies = vec!["org.missing:dep:1.0".into()];
        sub.compilations = vec![compilation("main", &["../core/src"])];
        nested.modules = vec![sub];

        merge_build_from(
            &MemoryWorkspaceSource::new("/r"),
            Path::new("/r"),
            &mut outer,
            nested,
            "sub",
        );
        let merged = outer.modules.iter().find(|m| m.id == ":sub").unwrap();
        assert_eq!(merged.compilations.len(), 1);
        assert_eq!(merged.compilations[0].source_roots, ["core/src"]);
        assert!(!merged.unresolved_dependencies.is_empty());
    }
}

/// The compilations left of a nested module at `sub` that borrows
/// `core/src`, once merged beside an outer module that compiles it. `set`
/// changes each side.
fn left_of_a_borrowed_root(
    language: &str,
    set_outer: impl FnOnce(&mut ModuleConfig),
    set_nested: impl FnOnce(&mut ModuleConfig),
) -> usize {
    let mut outer = config("gradle");
    let mut core = module(":core", "core", "core/src");
    core.source_roots[0].language = Some(language.into());
    core.compilations = vec![compilation("main", &["core/src"])];
    set_outer(&mut core);
    outer.modules = vec![core];

    let mut nested = config("gradle");
    let mut sub = module(":", "", "../core/src");
    sub.source_roots[0].language = Some(language.into());
    sub.compilations = vec![compilation("main", &["../core/src"])];
    set_nested(&mut sub);
    nested.modules = vec![sub];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "sub",
    );
    let merged = outer.modules.iter().find(|m| m.id == ":sub").unwrap();
    merged.compilations.len()
}

/// REQ-9906: Kotlin sources compiled with another Kotlin version, argument,
/// plugin or target are a view of their own. Java sources read none of the
/// Kotlin settings.
#[test]
fn a_nested_compilation_with_other_kotlin_settings_is_kept() {
    let same = |m: &mut ModuleConfig| m.compiler = Some(kotlin("2.2.0"));
    assert_eq!(left_of_a_borrowed_root("kotlin", same, same), 0);
    let version = |m: &mut ModuleConfig| m.compiler = Some(kotlin("2.0.0"));
    assert_eq!(left_of_a_borrowed_root("kotlin", same, version), 1);
    assert_eq!(left_of_a_borrowed_root("java", same, version), 0);
    let argument = |m: &mut ModuleConfig| {
        same(m);
        m.compilations[0].kotlin_compiler_args = Some(vec!["-Xcontext-parameters".into()]);
    };
    assert_eq!(left_of_a_borrowed_root("kotlin", same, argument), 1);
    let plugin = |m: &mut ModuleConfig| {
        same(m);
        if let Some(compiler) = &mut m.compiler {
            compiler.kotlin_plugin_ids = vec!["org.jetbrains.kotlin.plugin.spring".into()];
        }
    };
    assert_eq!(left_of_a_borrowed_root("kotlin", same, plugin), 1);
    let target = |m: &mut ModuleConfig| {
        same(m);
        m.compilations[0].target_platform = vlie_core::TargetPlatform::Js;
    };
    assert_eq!(left_of_a_borrowed_root("kotlin", same, target), 1);
}

/// REQ-9906: a source set that refines another reads that one too, so an
/// outer compilation of its own sources alone doesn't stand for it.
#[test]
fn a_nested_source_set_that_refines_another_is_kept() {
    let plain = |_: &mut ModuleConfig| {};
    let refines = |m: &mut ModuleConfig| {
        m.compilations[0].kmp_depends_on = vec!["common".into()];
        m.compilations.push(compilation("common", &[]));
    };
    assert_eq!(left_of_a_borrowed_root("kotlin", plain, refines), 2);
}

/// REQ-9906: a source set that another refines is compiled together with it,
/// and a refinement edge names no other module, so it keeps the sources an
/// outer compilation compiles too.
#[test]
fn a_nested_source_set_that_another_refines_is_kept() {
    let mut outer = config("gradle");
    let mut common = module(":common", "common", "common/src");
    common.compilations = vec![compilation("main", &["common/src"])];
    outer.modules = vec![common];

    let mut nested = config("gradle");
    let mut app = module(":", "", "../common/src");
    let mut jvm = compilation("jvmMain", &["src/jvm"]);
    jvm.kmp_depends_on = vec!["commonMain".into(), "shared".into()];
    app.compilations = vec![
        compilation("commonMain", &["../common/src"]),
        compilation("shared", &["src/shared"]),
        jvm,
    ];
    nested.modules = vec![app];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "app",
    );

    let app = outer.modules.iter().find(|m| m.id == ":app").unwrap();
    let names: Vec<&str> = app.compilations.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["commonMain", "shared", "jvmMain"]);
    assert_eq!(app.compilations[0].source_roots, ["common/src"]);
    assert_eq!(app.compilations[2].kmp_depends_on, ["commonMain", "shared"]);
    assert_eq!(app.source_roots.len(), 1);
    vlie_sync_core::refinement::validate(&outer).unwrap();
}

/// REQ-9906: a directory with a Java and a Kotlin root goes to the outer
/// build only when that compiles both.
#[test]
fn a_directory_of_two_languages_is_borrowed_as_a_whole() {
    let both = |m: &mut ModuleConfig| {
        let mut java = m.source_roots[0].clone();
        java.language = Some("java".into());
        m.source_roots.push(java);
    };
    let plain = |_: &mut ModuleConfig| {};
    assert_eq!(left_of_a_borrowed_root("kotlin", plain, both), 1);
    assert_eq!(left_of_a_borrowed_root("kotlin", both, both), 0);
}

/// REQ-9759: a compilation that borrows a root the outer build compiles
/// reads it at its own scope, beside an edge another compilation has at
/// another scope.
#[test]
fn a_borrowed_root_adds_an_edge_for_each_scope_that_reads_it() {
    let mut outer = config("gradle");
    let mut core = module(":core", "core", "core/src");
    core.compilations = vec![compilation("main", &["core/src"])];
    outer.modules = vec![core];

    let mut nested = config("gradle");
    let mut app = module(":", "", "src/main");
    app.source_roots.push(src_root("../core/src", Some("java")));
    let mut main = compilation("main", &["src/main", "../core/src"]);
    main.scopes = vec!["compile".into()];
    let mut test = compilation("test", &["src/test", "../core/src"]);
    test.scopes = vec!["test".into()];
    app.compilations = vec![test, main];
    nested.modules = vec![app];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "app",
    );

    let app = outer.modules.iter().find(|m| m.id == ":app").unwrap();
    let edges: Vec<(&str, &str)> = app
        .module_deps
        .iter()
        .map(|d| (d.id.as_str(), d.scope.as_str()))
        .collect();
    assert_eq!(edges, [(":core", "test"), (":core", "compile")]);
}

/// A friend in another module follows an emptied compilation to its owner.
#[test]
fn a_friend_of_an_emptied_compilation_in_another_module_is_redirected() {
    let mut outer = config("gradle");
    let mut core = module(":core", "core", "core/src");
    core.compilations = vec![compilation("main", &["core/src"])];
    outer.modules = vec![core];

    let friend = |module: &str| CompilationReference {
        module: module.into(),
        compilation: "main".into(),
    };
    let mut nested = config("gradle");
    let mut copy = module(":copy", "copy", "../core/src");
    copy.compilations = vec![compilation("main", &["../core/src"])];
    let mut user = module(":user", "user", "user/src");
    user.compilations = vec![compilation("test", &["user/src"])];
    user.compilations[0].friend_module_compilations = vec![friend(":copy")];
    nested.modules = vec![copy, user];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "app",
    );

    let user = outer.modules.iter().find(|m| m.id == ":app:user").unwrap();
    assert_eq!(
        user.compilations[0].friend_module_compilations,
        [friend(":core")]
    );
    vlie_sync_core::refinement::validate(&outer).unwrap();
}

/// REQ-9759: a derived test compilation whose main the outer build compiles
/// still reads the archives of its scopes, beside the outer main.
#[test]
fn a_test_keeps_its_archives_when_its_main_is_an_outer_compilation() {
    let mut outer = config("gradle");
    let mut core = module(":core", "core", "core/src");
    core.compilations = vec![compilation("main", &["core/src"])];
    outer.modules = vec![core];

    let mut nested = config("gradle");
    nested.jar_pool = vec![jar("/junit.jar")];
    let mut copy = module(":", "", "../core/src");
    let mut tests = src_root("src/test", Some("java"));
    tests.kind = "test".into();
    copy.source_roots.push(tests);
    copy.dependency_refs = vec![DependencyRef {
        index: 0,
        scope: "test".into(),
    }];
    nested.modules = vec![copy];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "copy",
    );

    let copy = outer.modules.iter().find(|m| m.id == ":copy").unwrap();
    let [test] = copy.compilations.as_slice() else {
        panic!("{:?}", copy.compilations);
    };
    assert_eq!(test.name, "test");
    assert_eq!(
        copy.compilation_archives(&outer, test),
        [Path::new("/junit.jar")]
    );
    let [edge] = copy.module_deps.as_slice() else {
        panic!("{:?}", copy.module_deps);
    };
    assert_eq!(edge.id, ":core");
    assert!(test.scopes.contains(&edge.scope));
}

/// REQ-9759: a compilation that names no scope reads its siblings alone, and
/// keeps those that stay beside the owner of the one that went.
#[test]
fn a_compilation_without_scopes_reads_each_of_its_siblings() {
    let mut outer = config("gradle");
    let mut core = module(":core", "core", "core/src");
    core.compilations = vec![compilation("main", &["core/src"])];
    outer.modules = vec![core];

    let mut nested = config("gradle");
    let mut copy = module(":", "", "../core/src");
    let mut test = compilation("test", &["src/test"]);
    test.depends_on = vec!["fixtures".into(), "main".into()];
    copy.compilations = vec![
        compilation("main", &["../core/src"]),
        compilation("fixtures", &["src/fixtures"]),
        test,
    ];
    nested.modules = vec![copy];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "copy",
    );

    let output = |module: &str, compilation: &str| ClasspathItem::Compilation {
        module: module.into(),
        compilation: compilation.into(),
    };
    let copy = outer.modules.iter().find(|m| m.id == ":copy").unwrap();
    assert_eq!(copy.compilations[1].depends_on, ["fixtures"]);
    assert_eq!(
        copy.compilations[1].classpath,
        [output(":copy", "fixtures"), output(":core", "main")]
    );
}

/// REQ-9762: a nested module named by the absolute path of its directory has
/// the relative one in the merged model, and merges once by either.
#[test]
fn an_absolute_module_directory_is_the_relative_one() {
    let nested = |path: &str| {
        let mut nested = config("maven");
        nested.modules = vec![module(":lib", path, "/r/tool/lib/src")];
        nested
    };
    let mut outer = config("gradle");
    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested("/r/tool/lib"),
        "tool",
    );
    assert_eq!(outer.modules[0].path.as_deref(), Some("tool/lib"));
    let merged = merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested("lib"),
        "tool",
    );
    // It replaced the first one, in whose directory it is.
    assert!(merged.warnings.is_empty(), "{:?}", merged.warnings);
    assert_eq!(outer.modules.len(), 1);

    // One whose directory the model doesn't name is another module.
    let mut unplaced = nested("lib");
    unplaced.modules[0].path = None;
    unplaced.modules[0].source_roots.clear();
    let merged = merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        unplaced,
        "tool",
    );
    assert_eq!(merged.warnings.len(), 1);
}

/// REQ-9762: only sources say that the nested build compiles an outer module.
/// A directory of resources says nothing, on either side, and neither does a
/// nested module without a directory.
#[test]
fn resources_and_unplaced_modules_replace_no_outer_module() {
    let mut outer = config("gradle");
    let mut both = module(":both", "tool/both", "tool/src/main/java/both");
    both.source_roots
        .push(src_root("tool/both/resources", None));
    outer.modules = vec![
        module(
            ":templates",
            "tool/templates",
            "tool/src/main/resources/java",
        ),
        module(":own", "tool", "tool/own/src"),
        both,
    ];
    let mut nested = config("maven");
    let mut reactor = module(":reactor", "", "src/main/java");
    reactor.path = None;
    reactor
        .source_roots
        .push(src_root("src/main/resources", None));
    nested.modules = vec![reactor];

    merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "tool",
    );

    let ids: Vec<&str> = outer.modules.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [":templates", ":own", ":tool:reactor"]);
}

/// REQ-9762: what an outer module reads of one that a nested build of
/// another shape replaced goes with it, its classpath is said to lack it, and
/// the model still loads.
#[test]
fn a_reference_that_no_build_supplies_is_dropped() {
    let output = |module: &str, compilation: &str| ClasspathItem::Compilation {
        module: module.into(),
        compilation: compilation.into(),
    };
    let friend = |compilation: &str| CompilationReference {
        module: ":plugin".into(),
        compilation: compilation.into(),
    };
    let mut outer = config("maven");
    let mut user = module(":user", "user", "user/src");
    user.exported_classpath = vec![output(":plugin", "main")];
    user.compilations = vec![compilation("main", &["user/src"])];
    user.compilations[0].classpath = vec![output(":plugin", "main"), output(":plugin", "fixtures")];
    user.compilations[0].friend_module_compilations = vec![friend("main"), friend("fixtures")];
    let mut plugin = module(":plugin", "plugin", "plugin/src");
    plugin.compilations = vec![
        compilation("main", &["plugin/src"]),
        compilation("fixtures", &["plugin/fixtures"]),
    ];
    outer.modules = vec![user, plugin];
    let mut nested = config("gradle");
    nested.modules = vec![module(":", "", "src")];

    let warnings = merge_build_from(
        &MemoryWorkspaceSource::new("/r"),
        Path::new("/r"),
        &mut outer,
        nested,
        "plugin",
    )
    .warnings;
    assert_eq!(
        confine_to_root_from(
            &MemoryWorkspaceSource::new("/r"),
            &mut outer,
            Path::new("/r")
        ),
        [""; 0]
    );

    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("fixtures of :plugin") && warnings[0].contains(":user"));
    let user = &outer.modules[0];
    assert_eq!(user.exported_classpath, [output(":plugin", "main")]);
    assert!(!user.exported_classpath_incomplete);
    let main = &user.compilations[0];
    assert_eq!(main.classpath, [output(":plugin", "main")]);
    assert!(main.classpath_incomplete);
    assert_eq!(main.friend_module_compilations, [friend("main")]);
    vlie_sync_core::refinement::validate(&outer).unwrap();
}

/// A sibling with resources alone lists no compilation, though its output is
/// on the classpath: nothing is missing. A module no build models is.
#[test]
fn a_classpath_keeps_the_output_of_a_module_without_sources() {
    let output = |module: &str| ClasspathItem::Compilation {
        module: module.into(),
        compilation: "main".into(),
    };
    for (producer, complete) in [(":resources", true), (":none", false)] {
        let mut model = config("gradle");
        let mut user = module(":user", "user", "user/src");
        user.compilations = vec![compilation("main", &["user/src"])];
        user.compilations[0].classpath = vec![output(producer)];
        let mut resources = module(":resources", "resources", "resources/src");
        resources.source_roots.clear();
        model.modules = vec![user, resources];

        let warnings = confine_to_root_from(
            &MemoryWorkspaceSource::new("/r"),
            &mut model,
            Path::new("/r"),
        );
        assert_eq!(warnings.is_empty(), complete, "{warnings:?}");
        let main = &model.modules[0].compilations[0];
        assert_eq!(main.classpath.is_empty(), !complete);
        assert_eq!(main.classpath_incomplete, !complete);
        vlie_sync_core::refinement::validate(&model).unwrap();
    }
}

#[test]
fn a_borrowed_absolute_source_alias_resolves_to_its_outer_compilation() {
    let root = Path::new("/r");
    let mut source = MemoryWorkspaceSource::new(root);
    source.directory(root.join("shared/src"));
    source.link("/aliases/shared", root.join("shared"));
    let mut outer = config("gradle");
    let mut shared = module(":shared", "shared", "shared/src");
    shared.compilations = vec![compilation("main", &["shared/src"])];
    outer.modules.push(shared);
    let mut nested = config("maven");
    let mut consumer = module(":", ".", "/aliases/shared/src");
    consumer.compilations = vec![compilation("main", &["/aliases/shared/src"])];
    nested.modules.push(consumer);
    merge_build_from(&source, root, &mut outer, nested, "nested");
    let nested = outer
        .modules
        .iter()
        .find(|module| module.id == ":nested")
        .unwrap();
    assert!(nested.source_roots.is_empty());
    assert!(nested.compilations.is_empty());
}
