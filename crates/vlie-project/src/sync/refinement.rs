// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validate compilation references before any path or graph is used.

use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};

use super::config::{
    ClasspathItem, CompilationConfig, DependencyConfig, ModuleConfig, ProjectConfig,
};

/// The rule a project model breaks, and where.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", self.describe())]
pub struct ModelViolation {
    /// The invariant the model breaks.
    pub rule: &'static str,
    /// The id of the module that breaks it; `None` for a rule of the whole
    /// model.
    pub module: Option<String>,
    /// The name of the compilation that breaks it, when it is one's.
    pub compilation: Option<String>,
    /// The path, archive index or name that breaks it, where there is one.
    pub value: Option<String>,
}

impl ModelViolation {
    /// A rule the whole model breaks.
    pub(super) const fn model(rule: &'static str) -> Self {
        Self {
            rule,
            module: None,
            compilation: None,
            value: None,
        }
    }

    fn in_module(rule: &'static str, module: &str) -> Self {
        Self {
            rule,
            module: Some(module.to_owned()),
            compilation: None,
            value: None,
        }
    }

    fn in_compilation(rule: &'static str, module: &str, compilation: &str) -> Self {
        Self {
            compilation: Some(compilation.to_owned()),
            ..Self::in_module(rule, module)
        }
    }

    /// The same violation, naming what breaks the rule.
    fn with_value(self, value: String) -> Self {
        Self {
            value: Some(value),
            ..self
        }
    }

    fn describe(&self) -> String {
        let mut text = self.rule.to_owned();
        match (&self.module, &self.compilation) {
            (Some(module), Some(compilation)) => text.extend([
                " (module `",
                module.as_str(),
                "`, compilation `",
                compilation.as_str(),
                "`)",
            ]),
            (Some(module), None) => text.extend([" (module `", module.as_str(), "`)"]),
            _ => {}
        }
        if let Some(value) = &self.value {
            text.extend([": `", value.as_str(), "`"]);
        }
        text
    }
}

/// Check the schema version a model was read with or is written with. The
/// reader calls it on the version the file holds, before it migrates an
/// older one.
///
/// # Errors
///
/// The [`ModelViolation`] for version 0, which no writer of the schema uses.
pub(super) const fn validate_version(version: u32) -> Result<(), ModelViolation> {
    if version == 0 {
        return Err(ModelViolation::model("invalid project schema version"));
    }
    Ok(())
}

/// What the validated model is: the raw model of the outermost or of a nested
/// build, whose `..` paths the merge still resolves or drops, or a published
/// one, which holds none.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ExtractionScope {
    /// A model in `.vlie/project.json`: every source root and every relative
    /// module directory must stay inside the root.
    Published,
    /// The outermost build before the merge: every source root must stay
    /// inside the root, and `confine_to_root` drops a module whose directory
    /// doesn't.
    Root,
    /// Nested build before rebasing: relative `..` source roots are allowed until
    /// `merge_build` rebases them and `confine_to_root` drops anything escaping
    /// the outermost root.
    Nested,
}

/// Check a published model's version, references and graph: every path,
/// archive index, module id and compilation edge the rest of the product
/// follows without checking again.
///
/// # Errors
///
/// The [`ModelViolation`] naming the first rule the model breaks and the
/// module it breaks it in.
pub(super) fn validate(model: &ProjectConfig) -> Result<(), ModelViolation> {
    validate_with_scope(model, ExtractionScope::Published)
}

/// Whether `path` can name a file: it isn't empty and holds no NUL.
fn valid_path(path: &str) -> bool {
    !path.is_empty() && !path.contains('\0')
}

/// Whether a `..` in the relative `path` can lead out of its root.
fn climbs(path: &str) -> bool {
    !Path::new(path).has_root() && path.split(['/', '\\']).any(|part| part == "..")
}

/// The first of `items` that names an archive outside a pool of `archives`.
fn unpooled(items: &[ClasspathItem], archives: usize) -> Option<usize> {
    items.iter().find_map(|item| match item {
        ClasspathItem::Archive { index } if *index >= archives => Some(*index),
        _ => None,
    })
}

/// The first of `items` that names no compilation: one of a module the model
/// doesn't hold, or without a name. The module may lack the compilation,
/// since only one with sources is listed and a classpath also holds the output
/// of one that has resources alone.
fn unknown_compilation(
    items: &[ClasspathItem],
    by_id: &FxHashMap<&str, &ModuleConfig>,
) -> Option<String> {
    items.iter().find_map(|item| match item {
        ClasspathItem::Compilation {
            module,
            compilation,
        } if compilation.is_empty() || !by_id.contains_key(module.as_str()) => {
            Some(format!("{module}/{compilation}"))
        }
        _ => None,
    })
}

/// A name on a cycle of `edges`, each a name and the names it leads to. A
/// name that has no entry leads nowhere.
fn on_cycle<'a>(edges: &FxHashMap<&'a str, &'a [String]>) -> Option<&'a str> {
    let mut done = FxHashSet::default();
    let mut starts: Vec<&str> = edges.keys().copied().collect();
    starts.sort_unstable();
    for start in starts {
        let mut active = FxHashSet::default();
        let mut stack = vec![(start, false)];
        while let Some((name, exit)) = stack.pop() {
            if exit {
                active.remove(name);
                done.insert(name);
            } else if !done.contains(name) {
                if !active.insert(name) {
                    return Some(name);
                }
                stack.push((name, true));
                let next = edges.get(name).copied().unwrap_or_default();
                stack.extend(next.iter().map(|name| (name.as_str(), false)));
            }
        }
    }
    None
}

/// Check the edges between the compilations of `module`, whose names are
/// known to be distinct.
fn validate_edges(
    module: &ModuleConfig,
    by_id: &FxHashMap<&str, &ModuleConfig>,
    scope: ExtractionScope,
) -> Result<(), ModelViolation> {
    let broken = |rule, name: &str| Err(ModelViolation::in_compilation(rule, &module.id, name));
    let edges = |of: fn(&CompilationConfig) -> &[String]| -> FxHashMap<&str, &[String]> {
        module
            .compilations
            .iter()
            .map(|c| (c.name.as_str(), of(c)))
            .collect()
    };
    let refinement = edges(|c| &c.kmp_depends_on);
    for c in &module.compilations {
        if c.friend_module_compilations.iter().any(|friend| {
            (friend.module == module.id && friend.compilation == c.name)
                || !by_id
                    .get(friend.module.as_str())
                    .is_some_and(|producer| has_compilation(producer, &friend.compilation))
        }) {
            return broken("invalid qualified friend compilation", &c.name);
        }
        if c.friend_compilations
            .iter()
            .chain(&c.depends_on)
            .any(|name| name == &c.name || !refinement.contains_key(name.as_str()))
        {
            return broken("invalid compilation dependency", &c.name);
        }
        if let Some(name) = c
            .kmp_depends_on
            .iter()
            .find(|name| !refinement.contains_key(name.as_str()))
        {
            return broken("unknown Kotlin source set", name);
        }
        if scope == ExtractionScope::Published
            && let Some(value) = unknown_compilation(&c.classpath, by_id)
        {
            return broken("unknown compilation on a classpath", &c.name)
                .map_err(|violation: ModelViolation| violation.with_value(value));
        }
    }
    if let Some(name) = on_cycle(&refinement) {
        return broken("cyclic Kotlin source set refinement", name);
    }
    if let Some(name) = on_cycle(&edges(|c| &c.depends_on)) {
        return broken("cyclic compilation dependency", name);
    }
    Ok(())
}

/// Whether `module` has a compilation called `name`.
fn has_compilation(module: &ModuleConfig, name: &str) -> bool {
    if module.compilations.is_empty() {
        return module
            .effective_compilations()
            .iter()
            .any(|c| c.name == name);
    }
    module.compilations.iter().any(|c| c.name == name)
}

/// Check the paths and the archive indices `module` itself holds.
fn validate_module(
    module: &ModuleConfig,
    archives: usize,
    scope: ExtractionScope,
    source_path: impl Fn(&str) -> bool,
) -> Result<(), ModelViolation> {
    let broken =
        |rule, value: String| Err(ModelViolation::in_module(rule, &module.id).with_value(value));
    if let Some(path) = &module.path
        && (path.contains('\0') || (scope == ExtractionScope::Published && climbs(path)))
    {
        return broken("invalid module directory", path.clone());
    }
    let sources = "invalid source path or archive reference";
    if let Some(root) = module.source_roots.iter().find(|r| !source_path(&r.path)) {
        return broken(sources, root.path.clone());
    }
    let unpooled_index = module
        .dependency_refs
        .iter()
        .map(|r| r.index)
        .find(|index| *index >= archives)
        .or_else(|| unpooled(&module.exported_classpath, archives));
    if let Some(index) = unpooled_index {
        return broken(sources, index.to_string());
    }
    if let Some(path) = module.dependencies.iter().find_map(invalid_archive_path) {
        return broken("invalid archive path", path.to_owned());
    }
    Ok(())
}

/// The path of `dependency` that can name no file.
fn invalid_archive_path(dependency: &DependencyConfig) -> Option<&str> {
    std::iter::once(&dependency.path)
        .chain(&dependency.source_path)
        .map(String::as_str)
        .find(|path| !valid_path(path))
}

/// The path or archive index of `compilation` that breaks a rule.
fn invalid_reference(
    compilation: &CompilationConfig,
    archives: usize,
    source_path: impl Fn(&str) -> bool,
) -> Option<String> {
    compilation
        .source_roots
        .iter()
        .find(|path| !source_path(path))
        .or_else(|| {
            compilation
                .java_output
                .iter()
                .chain(&compilation.java_home)
                .chain(compilation.other_outputs.iter().map(|output| &output.path))
                .find(|path| !valid_path(path))
        })
        .cloned()
        .or_else(|| unpooled(&compilation.classpath, archives).map(|index| index.to_string()))
}

/// Check the model's version, references and graph under `scope`.
///
/// # Errors
///
/// The [`ModelViolation`] naming the first rule the model breaks and the
/// module it breaks it in.
pub(super) fn validate_with_scope(
    model: &ProjectConfig,
    scope: ExtractionScope,
) -> Result<(), ModelViolation> {
    validate_version(model.version)?;
    let archives = model.jar_pool.len();
    let by_id: FxHashMap<&str, &ModuleConfig> =
        model.modules.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut modules = FxHashSet::default();
    let source_path = |path: &str| {
        valid_path(path)
            && !path.starts_with(['/', '\\'])
            && path.as_bytes().get(1) != Some(&b':')
            && (scope == ExtractionScope::Nested
                || !path.split(['/', '\\']).any(|part| part == ".."))
    };
    if let Some(path) = model.jar_pool.iter().find_map(invalid_archive_path) {
        return Err(ModelViolation::model("invalid archive path").with_value(path.to_owned()));
    }
    if let Some(path) = model
        .included_builds
        .iter()
        .chain(model.failed_builds.iter().map(|failed| &failed.path))
        .find(|path| !valid_path(path))
    {
        return Err(ModelViolation::model("invalid build path").with_value(path.clone()));
    }
    for module in &model.modules {
        if module.id.is_empty() || !modules.insert(&module.id) {
            return Err(ModelViolation::in_module(
                "empty or duplicate module id",
                &module.id,
            ));
        }
        validate_module(module, archives, scope, source_path)?;
        // The merge drops what no build of the finished model supplies.
        if scope == ExtractionScope::Published
            && let Some(value) = unknown_compilation(&module.exported_classpath, &by_id)
        {
            return Err(ModelViolation::in_module(
                "unknown compilation on a classpath",
                &module.id,
            )
            .with_value(value));
        }
        let mut names = FxHashSet::default();
        for c in &module.compilations {
            if c.name.is_empty() || !names.insert(&c.name) {
                return Err(ModelViolation::in_compilation(
                    "empty or duplicate compilation name",
                    &module.id,
                    &c.name,
                ));
            }
            if let Some(value) = invalid_reference(c, archives, source_path) {
                return Err(ModelViolation::in_compilation(
                    "invalid compilation path or archive reference",
                    &module.id,
                    &c.name,
                )
                .with_value(value));
            }
            if c.kmp_variants.iter().flatten().any(|(library, variants)| {
                !library
                    .split_once(':')
                    .is_some_and(|(group, name)| !group.is_empty() && !name.is_empty())
                    || variants.iter().any(String::is_empty)
            }) {
                return Err(ModelViolation::in_compilation(
                    "invalid Kotlin variant record",
                    &module.id,
                    &c.name,
                ));
            }
        }
        validate_edges(module, &by_id, scope)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::config::{CompilationReference, DependencyRef, FailedBuild};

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

    /// No build can compile two compilations that need each other's output,
    /// and no Kotlin source set refines itself. Two paths to one compilation
    /// are no cycle.
    #[test]
    fn neither_kind_of_edge_between_compilations_forms_a_cycle() {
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
        for (kind, rule) in [
            ("depends_on", "cyclic compilation dependency"),
            ("kmp_depends_on", "cyclic Kotlin source set refinement"),
        ] {
            assert_eq!(validate(&model(kind, diamond)), Ok(()), "{kind}");
            assert_eq!(validate(&model(kind, cycle)).unwrap_err().rule, rule);
        }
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
                path: path.into(),
                error: "failed".into(),
                unresolved_only: false,
            });
            for model in [included, failed] {
                assert_eq!(validate(&model).is_ok(), valid, "{path:?}");
            }
        }
    }
}
