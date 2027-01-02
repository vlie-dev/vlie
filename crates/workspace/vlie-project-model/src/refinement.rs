// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validate compilation references and traverse source-set refinement graphs.

use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::TargetPlatform;

use crate::model::{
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
    pub const fn model(rule: &'static str) -> Self {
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
pub const fn validate_version(version: u32) -> Result<(), ModelViolation> {
    if version == 0 {
        return Err(ModelViolation::model("invalid project schema version"));
    }
    Ok(())
}

/// What the validated model is: the raw model of the outermost or of a nested
/// build, whose `..` paths the merge still resolves or drops, or a published
/// one, which holds none.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExtractionScope {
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
pub fn validate(model: &ProjectConfig) -> Result<(), ModelViolation> {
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

/// The platform compilations of `compilations` that compile `compilation`,
/// as the Kotlin Gradle plugin's platform compilations do: the default
/// source sets of target compilations
/// ([`CompilationConfig::kmp_default_source_set`]) whose target isn't
/// common and whose `kmp_depends_on` closure holds it. The plugin links
/// every source set of a compilation, such as `androidMain` beside
/// `androidDebug`, to `commonMain` directly, so a source set no other one
/// refines is not therefore a compilation of its own.
pub fn depending_platforms<'a>(
    compilations: &'a [CompilationConfig],
    compilation: &CompilationConfig,
) -> Vec<&'a CompilationConfig> {
    let by_name: FxHashMap<&str, &CompilationConfig> =
        compilations.iter().map(|c| (c.name.as_str(), c)).collect();
    compilations
        .iter()
        .filter(|c| {
            c.kmp_default_source_set
                && c.target_platform != TargetPlatform::Common
                && c.name != compilation.name
        })
        .filter(|c| {
            // The project model rejects a refinement cycle; the visited set
            // bounds the walk all the same.
            let mut visited: FxHashSet<&str> = FxHashSet::default();
            let mut stack: Vec<&str> = c.kmp_depends_on.iter().map(String::as_str).collect();
            while let Some(name) = stack.pop() {
                if name == compilation.name {
                    return true;
                }
                if visited.insert(name)
                    && let Some(parent) = by_name.get(name)
                {
                    stack.extend(parent.kmp_depends_on.iter().map(String::as_str));
                }
            }
            false
        })
        .collect()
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
pub fn validate_with_scope(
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
