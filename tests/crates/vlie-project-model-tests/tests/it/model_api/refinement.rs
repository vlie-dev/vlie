// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::model::{ClasspathItem, ProjectConfig};
use vlie_project_model::model::{CompilationReference, DependencyRef, FailedBuild};
use vlie_project_model::refinement::{ExtractionScope, validate, validate_with_scope};

fn model_with_source(path: &str) -> ProjectConfig {
    serde_json::from_str(&format!(
        r#"{{
            "version": 2,
            "modules": [{{
                "id": ":conv",
                "path": ".",
                "source_roots": [{{"path": "{path}", "kind": "source", "language": "kotlin"}}],
                "compilations": [{{"name": "main", "source_roots": ["{path}"], "scopes": ["compile"]}}]
            }}]
        }}"#
    ))
    .unwrap()
}

/// REQ-1127, REQ-8721: root/published models reject parent traversal in
/// source roots, while nested build extraction defers parent-path checks
/// until `nested::merge_build` rebases them onto the enclosing root.
#[test]
fn nested_extraction_allows_parent_source_paths_while_root_rejects_them() {
    let relative_parent = model_with_source("../../libraries/src");
    let root_err = validate(&relative_parent).unwrap_err();
    assert_eq!(root_err.module.as_deref(), Some(":conv"));
    assert_eq!(root_err.rule, "invalid source path or archive reference");
    assert!(validate_with_scope(&relative_parent, ExtractionScope::Nested).is_ok());

    let absolute = model_with_source("/abs/libraries/src");
    assert_eq!(
        validate_with_scope(&absolute, ExtractionScope::Nested)
            .unwrap_err()
            .rule,
        "invalid source path or archive reference"
    );

    let mut bad_archive = model_with_source("../../libraries/src");
    bad_archive.modules[0].compilations[0]
        .classpath
        .push(ClasspathItem::Archive { index: 5 });
    assert_eq!(
        validate_with_scope(&bad_archive, ExtractionScope::Nested)
            .unwrap_err()
            .rule,
        "invalid compilation path or archive reference"
    );
}

/// An archive index outside the pool is refused wherever the model holds
/// one, before the merge moves the indices of a nested build.
#[test]
fn every_archive_index_must_name_a_pooled_archive() {
    for index in [0, usize::MAX] {
        let mut exported = model_with_source("src");
        exported.modules[0]
            .exported_classpath
            .push(ClasspathItem::Archive { index });
        let mut referenced = model_with_source("src");
        referenced.modules[0].dependency_refs.push(DependencyRef {
            index,
            scope: "compile".into(),
        });
        for model in [exported, referenced] {
            for scope in [
                ExtractionScope::Published,
                ExtractionScope::Root,
                ExtractionScope::Nested,
            ] {
                let violation = validate_with_scope(&model, scope).unwrap_err();
                assert_eq!(violation.rule, "invalid source path or archive reference");
                assert_eq!(violation.value, Some(index.to_string()));
            }
        }
    }
}

/// Only a published model has no module left outside the root: the
/// merge resolves or drops the ones of a raw model.
#[test]
fn only_a_raw_model_may_hold_a_module_outside_the_root() {
    let mut model = model_with_source("src");
    model.modules[0].path = Some("../conv".into());
    assert_eq!(
        validate(&model).unwrap_err().to_string(),
        "invalid module directory (module `:conv`): `../conv`"
    );
    assert_eq!(validate_with_scope(&model, ExtractionScope::Root), Ok(()));
    assert_eq!(validate_with_scope(&model, ExtractionScope::Nested), Ok(()));
    model.modules[0].path = Some("/r/../conv".into());
    assert_eq!(validate(&model), Ok(()));
}

/// No path of a model is empty or holds a NUL, so none resolves to the
/// workspace root or fails in the reader that opens it.
#[test]
fn every_path_of_a_model_can_name_a_file() {
    let paths = [
        r#"{"jar_pool": [{"path": "BAD"}]}"#,
        r#"{"jar_pool": [{"path": "a.jar", "source_path": "BAD"}]}"#,
        r#"{"dependencies": [{"path": "BAD"}]}"#,
        r#"{"dependencies": [{"path": "a.jar", "source_path": "BAD"}]}"#,
        r#"{"java_home": "BAD"}"#,
        r#"{"java_output": "BAD"}"#,
        r#"{"other_outputs": [{"compiler": "ajc", "path": "BAD"}]}"#,
    ];
    for holder in paths {
        for (bad, fails) in [("", true), ("a\\u0000b", true), ("ok", false)] {
            let mut given: serde_json::Value =
                serde_json::from_str(&holder.replace("BAD", bad)).unwrap();
            for list in ["jar_pool", "dependencies"] {
                if let Some(archive) = given.pointer_mut(&format!("/{list}/0")) {
                    for key in ["id", "group", "artifact", "version"] {
                        archive[key] = "x".into();
                    }
                }
            }
            let mut take = |key: &str| given.get_mut(key).map(serde_json::Value::take);
            let pool = take("jar_pool").unwrap_or_else(|| serde_json::json!([]));
            let inline = take("dependencies").unwrap_or_else(|| serde_json::json!([]));
            given["name"] = "main".into();
            given["source_roots"] = serde_json::json!([]);
            given["scopes"] = serde_json::json!([]);
            let model: ProjectConfig = serde_json::from_value(serde_json::json!({
                "version": 4,
                "jar_pool": pool,
                "modules": [{"id": ":a", "source_roots": [], "dependencies": inline,
                             "compilations": [given]}]
            }))
            .unwrap();
            assert_eq!(validate(&model).is_err(), fails, "{holder} with {bad:?}");
        }
    }
}

/// A friend must be a compilation its module names, or one derived for a
/// module that names none.
#[test]
fn a_qualified_friend_names_a_compilation_of_its_module() {
    let friend_of = |module: &str, compilation: &str| {
        let mut model = model_with_source("src");
        let mut derived = model.modules[0].clone();
        derived.id = ":derived".into();
        derived.compilations.clear();
        model.modules.push(derived);
        model.modules[0].compilations[0]
            .friend_module_compilations
            .push(CompilationReference {
                module: module.into(),
                compilation: compilation.into(),
            });
        validate(&model)
    };
    assert_eq!(friend_of(":derived", "main"), Ok(()));
    for (module, compilation) in [(":derived", "test"), (":none", "main"), (":conv", "main")] {
        assert_eq!(
            friend_of(module, compilation).unwrap_err().rule,
            "invalid qualified friend compilation"
        );
    }
}
fn two_modules() -> ProjectConfig {
    let mut model = model_with_source("src");
    let mut resources = model.modules[0].clone();
    resources.id = ":resources".into();
    resources.source_roots.clear();
    resources.compilations.clear();
    model.modules.push(resources);
    model
}

/// A classpath entry names a module of the model. That module may list no
/// such compilation: one that holds resources alone isn't listed.
#[test]
fn a_classpath_names_a_module_of_the_model() {
    let item = |module: &str, compilation: &str| ClasspathItem::Compilation {
        module: module.into(),
        compilation: compilation.into(),
    };
    for (entry, valid) in [
        (item(":resources", "main"), true),
        (item(":none", "main"), false),
        (item("", "main"), false),
        (item(":resources", ""), false),
    ] {
        let mut read = two_modules();
        read.modules[0].compilations[0]
            .classpath
            .push(entry.clone());
        let mut exported = two_modules();
        exported.modules[0].exported_classpath.push(entry.clone());
        for model in [read, exported] {
            let rule = validate(&model).map_err(|violation| violation.rule);
            let expected = if valid {
                Ok(())
            } else {
                Err("unknown compilation on a classpath")
            };
            assert_eq!(rule, expected, "{entry:?}");
        }
    }
}

/// Local compilation edges describe source visibility: mixed Java and
/// Kotlin compilations can read each other. Kotlin source-set refinement
/// remains acyclic; two paths to one source set are no cycle.
#[test]
fn only_source_set_refinement_requires_acyclic_edges() {
    let model = |kind: &str, edges: &[(&str, &[&str])]| {
        let compilations: Vec<_> = edges
            .iter()
            .map(|(name, to)| {
                serde_json::json!({
                    "name": name, "source_roots": [], "scopes": [], kind: to
                })
            })
            .collect();
        serde_json::from_value::<ProjectConfig>(serde_json::json!({
            "version": 4,
            "modules": [{"id": ":a", "source_roots": [], "compilations": compilations}]
        }))
        .unwrap()
    };
    let diamond: &[(&str, &[&str])] =
        &[("a", &["b", "c"]), ("b", &["d"]), ("c", &["d"]), ("d", &[])];
    let cycle: &[(&str, &[&str])] = &[("a", &["b"]), ("b", &["c"]), ("c", &["b"])];
    assert_eq!(validate(&model("depends_on", diamond)), Ok(()));
    assert_eq!(validate(&model("depends_on", cycle)), Ok(()));
    assert_eq!(validate(&model("kmp_depends_on", diamond)), Ok(()));
    assert_eq!(
        validate(&model("kmp_depends_on", cycle)).unwrap_err().rule,
        "cyclic Kotlin source set refinement"
    );
}

/// The path of an included or a failed build can name a directory.
#[test]
fn every_build_of_a_model_has_a_path() {
    for (path, valid) in [
        ("../tools", true),
        (".", true),
        ("", false),
        ("a\0b", false),
    ] {
        let mut included = model_with_source("src");
        included.included_builds.push(path.into());
        let mut failed = model_with_source("src");
        failed.failed_builds.push(FailedBuild {
            downloads: Vec::new(),
            path: path.into(),
            error: "failed".into(),
            unresolved_only: false,
        });
        for model in [included, failed] {
            assert_eq!(validate(&model).is_ok(), valid, "{path:?}");
        }
    }
}
