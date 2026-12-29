// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::sync::config::{CompilerConfig, DependencyConfig, DependencyRef, SourceRootConfig};

use super::*;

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

    merge_build(Path::new("/r"), &mut outer, nested, "nested");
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

    merge_build(Path::new("/r"), &mut outer, nested, "android-app");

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

    merge_build(Path::new("/r"), &mut outer, nested, "lint");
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
    merge_build(Path::new("/r"), &mut outer, nested, "nested");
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
    merge_build(Path::new("/r"), &mut outer, nested, "nested");
    assert_eq!(outer.modules[1].source_roots.len(), 1);
}

#[test]
fn an_emptied_nested_compilation_leaves_no_friend_edge_to_it() {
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

    merge_build(Path::new("/r"), &mut outer, nested, "lint");
    let merged = outer.modules.iter().find(|m| m.id == ":lint").unwrap();
    let test = merged
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert!(test.depends_on.is_empty());
    assert!(test.friend_compilations.is_empty());
    crate::sync::refinement::validate(&outer).unwrap();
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

    merge_build(Path::new("/r"), &mut outer, nested, "sub");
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

        merge_build(Path::new("/r"), &mut outer, nested, "sub");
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

        merge_build(Path::new("/r"), &mut outer, nested, "sub");
        let merged = outer.modules.iter().find(|m| m.id == ":sub").unwrap();
        assert_eq!(merged.compilations.len(), 1);
        assert_eq!(merged.compilations[0].source_roots, ["core/src"]);
        assert!(!merged.unresolved_dependencies.is_empty());
    }
}
