// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validate compilation references before any path or graph is used.

use rustc_hash::{FxHashMap, FxHashSet};

use super::config::{ClasspathItem, ProjectConfig};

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
}

impl ModelViolation {
    /// A rule the whole model breaks.
    pub(super) const fn model(rule: &'static str) -> Self {
        Self {
            rule,
            module: None,
            compilation: None,
        }
    }

    fn in_module(rule: &'static str, module: &str) -> Self {
        Self {
            rule,
            module: Some(module.to_owned()),
            compilation: None,
        }
    }

    fn in_compilation(rule: &'static str, module: &str, compilation: &str) -> Self {
        Self {
            compilation: Some(compilation.to_owned()),
            ..Self::in_module(rule, module)
        }
    }

    fn describe(&self) -> String {
        match (&self.module, &self.compilation) {
            (Some(module), Some(compilation)) => {
                format!(
                    "{} (module `{module}`, compilation `{compilation}`)",
                    self.rule
                )
            }
            (Some(module), None) => format!("{} (module `{module}`)", self.rule),
            _ => self.rule.to_owned(),
        }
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

/// Whether validation checks a standalone/outermost model or a nested build's
/// raw model before `nested::merge_build` rebases relative `..` source roots
/// onto the enclosing build root.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum ExtractionScope {
    /// Outermost or published model: every source root must stay inside the root.
    Root,
    /// Nested build before rebasing: relative `..` source roots are allowed until
    /// `merge_build` rebases them and `confine_to_root` drops anything escaping
    /// the outermost root.
    Nested,
}

/// Check the model's version, references and graph: every path, archive index,
/// module id and compilation edge the rest of the product follows without
/// checking again.
///
/// # Errors
///
/// The [`ModelViolation`] naming the first rule the model breaks and the
/// module it breaks it in.
pub(super) fn validate(model: &ProjectConfig) -> Result<(), ModelViolation> {
    validate_with_scope(model, ExtractionScope::Root)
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
    let mut modules = FxHashSet::default();
    let valid_path = |path: &str| !path.is_empty() && !path.contains('\0');
    let source_path = |path: &str| {
        valid_path(path)
            && !path.starts_with(['/', '\\'])
            && path.as_bytes().get(1) != Some(&b':')
            && (scope == ExtractionScope::Nested
                || !path.split(['/', '\\']).any(|part| part == ".."))
    };
    if model.jar_pool.iter().any(|entry| !valid_path(&entry.path)) {
        return Err(ModelViolation::model("invalid archive path"));
    }
    for module in &model.modules {
        if module.id.is_empty() || !modules.insert(&module.id) {
            return Err(ModelViolation::in_module(
                "empty or duplicate module id",
                &module.id,
            ));
        }
        if module.source_roots.iter().any(|r| !source_path(&r.path))
            || module
                .dependency_refs
                .iter()
                .any(|r| r.index >= model.jar_pool.len())
        {
            return Err(ModelViolation::in_module(
                "invalid source path or archive reference",
                &module.id,
            ));
        }
        let mut edges = FxHashMap::default();
        for c in &module.compilations {
            if c.name.is_empty() || edges.insert(&c.name, &c.kmp_depends_on).is_some() {
                return Err(ModelViolation::in_compilation(
                    "empty or duplicate compilation name",
                    &module.id,
                    &c.name,
                ));
            }
            if c.source_roots.iter().any(|path| !source_path(path))
                || c.java_output
                    .as_deref()
                    .is_some_and(|path| !valid_path(path))
                || c.classpath.iter().any(|item| {
                    matches!(item,
                    ClasspathItem::Archive { index } if *index >= model.jar_pool.len())
                })
            {
                return Err(ModelViolation::in_compilation(
                    "invalid compilation path or archive reference",
                    &module.id,
                    &c.name,
                ));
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
        let mut done = FxHashSet::default();
        for c in &module.compilations {
            if c.friend_module_compilations.iter().any(|friend| {
                (friend.module == module.id && friend.compilation == c.name)
                    || !model.modules.iter().any(|producer| {
                        producer.id == friend.module
                            && producer
                                .effective_compilations()
                                .iter()
                                .any(|comp| comp.name == friend.compilation)
                    })
            }) {
                return Err(ModelViolation::in_compilation(
                    "invalid qualified friend compilation",
                    &module.id,
                    &c.name,
                ));
            }
            if c.friend_compilations
                .iter()
                .chain(&c.depends_on)
                .any(|id| id == &c.name || !edges.contains_key(id))
            {
                return Err(ModelViolation::in_compilation(
                    "invalid compilation dependency",
                    &module.id,
                    &c.name,
                ));
            }
            let mut active = FxHashSet::default();
            let mut stack = vec![(&c.name, false)];
            while let Some((id, exit)) = stack.pop() {
                if exit {
                    active.remove(id);
                    done.insert(id);
                } else if !done.contains(id) {
                    if !active.insert(id) {
                        return Err(ModelViolation::in_compilation(
                            "cyclic Kotlin source set refinement",
                            &module.id,
                            id,
                        ));
                    }
                    let parents = edges.get(id).ok_or_else(|| {
                        ModelViolation::in_compilation("unknown Kotlin source set", &module.id, id)
                    })?;
                    stack.push((id, true));
                    stack.extend(parents.iter().map(|name| (name, false)));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
