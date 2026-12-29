// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which outer compilation already compiles a source root a nested build
//! borrows, and whether the nested one sees the files the same way
//! (`REQ-9906`).

use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;
use vlie_common::TargetPlatform;

use super::super::config::{
    ClasspathItem, CompilationConfig, ModuleConfig, ProjectConfig, SourceFilter, SourceRootConfig,
};
use super::paths::{BuildRoot, path_is_within};

/// What a compilation reads its sources against. Two compilations of one
/// file with equal views give it the same diagnostics.
#[derive(Debug, PartialEq, Eq)]
struct CompilationView {
    archives: Vec<PathBuf>,
    release: Option<u8>,
    /// The source level, where no `--release` decides it.
    source: Option<u8>,
    java_args: Vec<String>,
    platform_home: Option<String>,
    target_platform: TargetPlatform,
    /// Whether the model lacks part of what the compilation reads.
    incomplete: bool,
}

impl CompilationView {
    fn of(
        config: &ProjectConfig,
        module: &ModuleConfig,
        compilation: &CompilationConfig,
        incomplete: bool,
    ) -> Self {
        let release = module.release_of(compilation);
        Self {
            archives: module.compilation_archives(config, compilation),
            release,
            source: match release {
                Some(_) => None,
                None => module.source_of(compilation),
            },
            java_args: compilation.java_compiler_args.clone().unwrap_or_else(|| {
                let compiler = module.compiler.as_ref();
                compiler.map_or_else(Vec::new, |c| c.java_compiler_args.clone())
            }),
            platform_home: module.platform_home(compilation).map(str::to_string),
            target_platform: compilation.target_platform,
            incomplete,
        }
    }
}

/// Whether a compiler reads `source_root`: it is no directory of resources.
pub(super) fn is_compiled(source_root: &SourceRootConfig) -> bool {
    let resource = matches!(source_root.kind.as_str(), "resource" | "test-resource");
    source_root.language.is_some() && !resource
}

/// The kotlinc settings a compilation reads its Kotlin sources with.
#[derive(Debug, Default, PartialEq, Eq)]
struct KotlinView {
    args: Vec<String>,
    version: Option<String>,
    language_version: Option<String>,
    api_version: Option<String>,
    plugin_ids: Vec<String>,
}

impl KotlinView {
    fn of(module: &ModuleConfig, compilation: &CompilationConfig) -> Self {
        let own_args = compilation.kotlin_compiler_args.clone();
        let Some(compiler) = &module.compiler else {
            return Self {
                args: own_args.unwrap_or_default(),
                ..Self::default()
            };
        };
        let mut plugin_ids = compiler.kotlin_plugin_ids.clone();
        plugin_ids.sort();
        plugin_ids.dedup();
        Self {
            args: own_args.unwrap_or_else(|| compiler.kotlin_compiler_args.clone()),
            version: compiler.kotlin_version.clone(),
            language_version: compiler.kotlin_language_version.clone(),
            api_version: compiler.kotlin_api_version.clone(),
            plugin_ids,
        }
    }
}

/// Whether `compilation` reads no other compilation of its module and no
/// class directory of another compiler, which its [`CompilationView`]
/// doesn't hold.
fn stands_alone(compilation: &CompilationConfig) -> bool {
    compilation.depends_on.is_empty()
        && compilation.kmp_depends_on.is_empty()
        && compilation.other_outputs.is_empty()
}

/// A compilation of the outer model that compiles source roots by itself.
#[derive(Debug)]
pub(super) struct OuterCompilation {
    pub(super) module: String,
    pub(super) name: String,
    view: CompilationView,
    kotlin: KotlinView,
}

/// One source root an outer compilation compiles.
#[derive(Debug)]
struct OwnedRoot {
    /// The root, relative to the project root.
    path: String,
    language: String,
    /// The files under the root the outer compilation compiles.
    filter: SourceFilter,
    /// Its compilation's index in [`OuterOwners::compilations`].
    owner: usize,
}

impl OwnedRoot {
    fn covers(
        &self,
        nested_root: &str,
        language: Option<&str>,
        nested_excludes: &[String],
    ) -> bool {
        if language != Some(self.language.as_str()) {
            return false;
        }
        if !path_is_within(nested_root, &self.path) {
            return false;
        }
        let rel_inside = nested_root
            .strip_prefix(&self.path)
            .unwrap_or("")
            .trim_start_matches('/');
        let is_single_source_file = nested_root.ends_with(".java") || nested_root.ends_with(".kt");
        if is_single_source_file {
            return self.filter.admits(Path::new(rel_inside));
        }
        // A compilation that selects its files compiles no whole subtree.
        if !self.filter.includes.is_empty() {
            return false;
        }
        // Patterns are relative to the owning root. For a subtree, even the
        // same pattern on each side may select different files. Keep the
        // nested view unless the outer compilation covers the whole subtree.
        self.filter.excludes.iter().all(|pattern| {
            if rel_inside.is_empty() {
                return nested_excludes.contains(pattern);
            }
            let prefix = pattern.split(['*', '?']).next().unwrap_or("");
            let dir = prefix.rsplit_once('/').map_or("", |(dir, _)| dir);
            !dir.is_empty() && !path_is_within(dir, rel_inside) && !path_is_within(rel_inside, dir)
        })
    }
}

/// The source roots the compilations of an outer model compile, the
/// innermost first, so a root inside another goes to its own compilation.
#[derive(Debug, Default)]
pub(super) struct OuterOwners {
    compilations: Vec<OuterCompilation>,
    roots: Vec<OwnedRoot>,
}

impl OuterOwners {
    /// The roots of `outer`, the model of the build at `root`. A compilation
    /// that reads another one is no owner: a cross-build compilation has its
    /// own module identities, and equal archives alone cannot show that both
    /// read the same.
    pub(super) fn of(outer: &ProjectConfig, root: &BuildRoot<'_>) -> Self {
        let incomplete = outer.incomplete_compilations();
        let mut owners = Self::default();
        for module in &outer.modules {
            let mut declared: FxHashMap<String, Vec<usize>> = FxHashMap::default();
            for (index, source_root) in module.source_roots.iter().enumerate() {
                if is_compiled(source_root) {
                    declared
                        .entry(root.relative(&source_root.path))
                        .or_default()
                        .push(index);
                }
            }
            for compilation in module.effective_compilations() {
                let reads_modules = compilation
                    .classpath
                    .iter()
                    .any(|item| matches!(item, ClasspathItem::Compilation { .. }))
                    || module
                        .module_deps
                        .iter()
                        .any(|d| compilation.scopes.contains(&d.scope));
                if reads_modules || !stands_alone(&compilation) {
                    continue;
                }
                let owner = owners.compilations.len();
                for path in &compilation.source_roots {
                    let path = root.relative(path);
                    if path.is_empty() {
                        continue;
                    }
                    for &index in declared.get(&path).into_iter().flatten() {
                        let source_root = &module.source_roots[index];
                        let Some(language) = &source_root.language else {
                            continue;
                        };
                        owners.roots.push(OwnedRoot {
                            path: path.clone(),
                            language: language.clone(),
                            filter: compilation.filter_for(source_root),
                            owner,
                        });
                    }
                }
                if owners.roots.last().is_some_and(|last| last.owner == owner) {
                    let key = (module.id.clone(), compilation.name.clone());
                    let is_incomplete = incomplete.contains(&key);
                    owners.compilations.push(OuterCompilation {
                        view: CompilationView::of(outer, module, &compilation, is_incomplete),
                        kotlin: KotlinView::of(module, &compilation),
                        module: key.0,
                        name: key.1,
                    });
                }
            }
        }
        owners.roots.sort_by(|a, b| {
            b.path
                .len()
                .cmp(&a.path.len())
                .then_with(|| a.path.cmp(&b.path))
        });
        owners
    }

    fn owner_of(
        &self,
        nested_root: &str,
        language: Option<&str>,
        excludes: &[String],
    ) -> Option<&OuterCompilation> {
        self.roots
            .iter()
            .find(|root| root.covers(nested_root, language, excludes))
            .and_then(|root| self.compilations.get(root.owner))
    }
}

/// A compilation of a nested build, already spelled from the outer root, to
/// be compared with the outer ones.
pub(super) struct NestedCompilation<'a> {
    module: &'a ModuleConfig,
    compilation: &'a CompilationConfig,
    view: CompilationView,
    kotlin: KotlinView,
}

impl<'a> NestedCompilation<'a> {
    /// `compilation` of `module`, whose archives index the pool of `outer`.
    pub(super) fn of(
        outer: &ProjectConfig,
        module: &'a ModuleConfig,
        compilation: &'a CompilationConfig,
        incomplete: bool,
    ) -> Self {
        Self {
            module,
            compilation,
            view: CompilationView::of(outer, module, compilation, incomplete),
            kotlin: KotlinView::of(module, compilation),
        }
    }

    /// The outer compilations that stand for this one over the source root
    /// `path`: one for each of `roots`, which declare it once for each
    /// language with the files that one leaves out. `None` where any of them
    /// has no outer compilation that compiles all of it and sees it the same
    /// way, so the root stays with the nested build.
    pub(super) fn owners_of<'o>(
        &self,
        owners: &'o OuterOwners,
        path: &str,
        roots: &[&SourceRootConfig],
    ) -> Option<Vec<&'o OuterCompilation>> {
        let filter = self.compilation.source_filter.as_ref();
        // A compilation that selects its own files compiles no whole root.
        if roots.is_empty() || filter.is_some_and(|f| !f.includes.is_empty()) {
            return None;
        }
        roots
            .iter()
            .map(|root| {
                let language = root.language.as_deref();
                let excludes = filter.map_or(&root.excludes, |f| &f.excludes);
                owners
                    .owner_of(path, language, excludes)
                    .filter(|owner| !self.differs_from(owner, language))
            })
            .collect()
    }

    /// Whether this compilation is a view of its own of sources in
    /// `language` beside `owner`'s (`REQ-9906`).
    fn differs_from(&self, owner: &OuterCompilation, language: Option<&str>) -> bool {
        !stands_alone(self.compilation)
            || self.reads_module_beside(owner)
            || self.view != owner.view
            || (language == Some("kotlin") && self.kotlin != owner.kotlin)
    }

    /// Whether it reads a compilation other than itself and `owner`.
    fn reads_module_beside(&self, owner: &OuterCompilation) -> bool {
        let is_owner =
            |module: &str, name: &str| module == owner.module.as_str() && name == owner.name;
        if self.compilation.classpath.is_empty() {
            return self.module.module_deps.iter().any(|d| {
                self.compilation.scopes.contains(&d.scope)
                    && !is_owner(&d.id, d.compilation.as_deref().unwrap_or("main"))
            });
        }
        self.compilation.classpath.iter().any(|item| match item {
            ClasspathItem::Compilation {
                module,
                compilation,
            } => {
                let is_self = *module == self.module.id && *compilation == self.compilation.name;
                !is_self && !is_owner(module, compilation)
            }
            ClasspathItem::Archive { .. } => false,
        })
    }
}

#[cfg(test)]
#[path = "ownership_tests.rs"]
mod tests;
