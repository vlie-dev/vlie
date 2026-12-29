// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nested-build model merging, outer compilation ownership checks, distinct
//! compilation view preservation (`REQ-9906`), and multi-owner redirection.

use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::config::{
    ClasspathItem, CompilationConfig, FailedBuild, ModuleConfig, ModuleDepConfig, ProjectConfig,
    SourceFilter,
};

pub(super) fn normalize_rel_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Resolves `..` and `.` segments of a `:`-separated module id. A `..` that
/// climbs above the id's root stays, for the build that includes this one to
/// resolve.
fn normalize_module_id(id: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in id.split(':').filter(|s| !s.is_empty() && *s != ".") {
        if seg == ".." && parts.last().is_some_and(|p| *p != "..") {
            parts.pop();
        } else {
            parts.push(seg);
        }
    }
    format!(":{}", parts.join(":"))
}

fn id_escapes_root(id: &str) -> bool {
    id.split(':').any(|seg| seg == "..")
}

fn path_escapes_root(path: &str) -> bool {
    !Path::new(path).is_absolute() && path.split(['/', '\\']).any(|seg| seg == "..")
}

/// Drops what the outermost build's model holds outside its root: a build a
/// nested build includes through `..` resolves against each including
/// build's directory as it is merged outward, so only the model of the
/// outermost build can say a path or module id leaves the project. Returns
/// one warning for each module, source root, or dependency dropped, naming the
/// module and path. A failed build stays, wherever it is: its entry is the
/// model's record of what didn't sync (REQ-7067), and nothing reads files
/// through it.
pub(in crate::sync) fn confine_to_root(model: &mut ProjectConfig) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut dropped: FxHashSet<String> = FxHashSet::default();
    model.modules.retain(|module| {
        let path = module.path.as_deref().unwrap_or("");
        let keep = !id_escapes_root(&module.id) && !path_escapes_root(path);
        if !keep {
            warnings.push(format!(
                "Warning: dropping module {} ({path}), which is outside the project root",
                module.id
            ));
            dropped.insert(module.id.clone());
        }
        keep
    });
    let gone = |id: &str| id_escapes_root(id) || dropped.contains(id);
    for module in &mut model.modules {
        let id = module.id.clone();
        module.source_roots.retain(|sr| {
            let keep = !path_escapes_root(&sr.path);
            if !keep {
                warnings.push(format!(
                    "Warning: dropping source root {} of module {id}, which is outside the project root",
                    sr.path
                ));
            }
            keep
        });
        module.module_deps.retain(|dep| {
            let keep = !gone(&dep.id);
            if !keep {
                warnings.push(format!(
                    "Warning: dropping the dependency of module {id} on {}, which is outside the project root",
                    dep.id
                ));
            }
            keep
        });
        let keeps_item = |item: &ClasspathItem| match item {
            ClasspathItem::Archive { .. } => true,
            ClasspathItem::Compilation { module, .. } => !gone(module),
        };
        module.exported_classpath.retain(keeps_item);
        for compilation in &mut module.compilations {
            compilation.source_roots.retain(|root| {
                let keep = !path_escapes_root(root);
                if !keep {
                    warnings.push(format!(
                        "Warning: dropping source root {root} of module {id}, which is outside the project root"
                    ));
                }
                keep
            });
            compilation.classpath.retain(keeps_item);
            compilation
                .friend_module_compilations
                .retain(|friend| !gone(&friend.module));
        }
    }
    warnings
}

fn relativize_to_root(path: &str, root: &Path, canon_root: &Path) -> String {
    let p = Path::new(path);
    let rel = if p.is_absolute() {
        let stripped = crate::trust::strip_verbatim_prefix(p);
        stripped
            .strip_prefix(canon_root)
            .or_else(|_| stripped.strip_prefix(root))
            .map(Path::to_path_buf)
            .or_else(|_| {
                super::super::build_inputs::resolved(&stripped)
                    .strip_prefix(canon_root)
                    .map(Path::to_path_buf)
            })
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.replace('\\', "/"))
    } else {
        path.replace('\\', "/")
    };
    normalize_rel_path(&rel)
}

fn path_is_within(path: &str, dir: &str) -> bool {
    path == dir
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

#[derive(Clone, Debug)]
struct OuterOwnedRoot {
    norm_path: String,
    language: String,
    /// The files under the root the outer compilation compiles.
    filter: SourceFilter,
    module_id: String,
    compilation_name: String,
    archive_paths: Vec<String>,
    release: Option<u8>,
    source: Option<u8>,
    compiler_args: Vec<String>,
    platform_home: Option<String>,
    classpath_incomplete: bool,
}

impl OuterOwnedRoot {
    fn owns(
        &self,
        nested_norm: &str,
        nested_lang: Option<&str>,
        nested_excludes: &[String],
    ) -> bool {
        if nested_lang != Some(self.language.as_str()) {
            return false;
        }
        if !path_is_within(nested_norm, &self.norm_path) {
            return false;
        }
        let rel_inside = nested_norm
            .strip_prefix(&self.norm_path)
            .unwrap_or("")
            .trim_start_matches('/');
        let is_single_source_file = nested_norm.ends_with(".java") || nested_norm.ends_with(".kt");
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

/// Whether `nested_comp` in `nested_mod` defines a distinct compilation view
/// from `owner` (`REQ-9906`).
fn is_distinct_compilation_view(
    outer_config: &ProjectConfig,
    nested_mod: &ModuleConfig,
    nested_comp: &CompilationConfig,
    nested_incomplete: bool,
    owner: &OuterOwnedRoot,
) -> bool {
    let nested_archives: Vec<String> = nested_mod
        .compilation_archives(outer_config, nested_comp)
        .into_iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let has_other_module_deps = if !nested_comp.classpath.is_empty() {
        nested_comp.classpath.iter().any(|item| match item {
            ClasspathItem::Compilation {
                module,
                compilation,
            } => {
                !(module == &nested_mod.id && compilation == &nested_comp.name)
                    && !(module == &owner.module_id && compilation == &owner.compilation_name)
            }
            ClasspathItem::Archive { .. } => false,
        })
    } else {
        nested_mod.module_deps.iter().any(|d| {
            nested_comp.scopes.contains(&d.scope)
                && !(d.id == owner.module_id
                    && d.compilation.as_deref().unwrap_or("main") == owner.compilation_name)
        })
    };
    let nested_release = nested_mod.release_of(nested_comp);
    let nested_source = nested_mod.source_of(nested_comp);
    let nested_args: &[String] = nested_comp
        .java_compiler_args
        .as_deref()
        .unwrap_or_else(|| {
            nested_mod
                .compiler
                .as_ref()
                .map_or(&[], |c| c.java_compiler_args.as_slice())
        });
    let nested_home = nested_mod.platform_home(nested_comp);

    has_other_module_deps
        || !nested_comp.depends_on.is_empty()
        || !nested_comp.other_outputs.is_empty()
        || nested_archives != owner.archive_paths
        || nested_release != owner.release
        || (nested_release.is_none() && nested_source != owner.source)
        || nested_args != owner.compiler_args.as_slice()
        || nested_home != owner.platform_home.as_deref()
        || nested_incomplete != owner.classpath_incomplete
}

/// Merge `nested`, the model of the build in `rel`, into `outer`, and return
/// a warning for each module of `nested` that a different module of `outer`
/// already holds the id of.
///
/// Paths and module ids resolve `..` lexically, so a build has one path and
/// one id however it was reached. One that still climbs above `outer`'s root
/// keeps its `..` for the build that includes `outer` to resolve;
/// [`confine_to_root`] drops it once the outermost model is complete.
pub(in crate::sync) fn merge_build(
    root: &Path,
    outer: &mut ProjectConfig,
    nested: ProjectConfig,
    rel: &str,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let canon_root = super::super::build_inputs::resolved(root);
    let rel = &normalize_rel_path(rel);
    let prefix = format!(":{}", rel.replace('/', ":"));
    let remap_id = |id: &str| -> String {
        let joined = match id {
            ":" | ":root" | "" => prefix.clone(),
            id if id.starts_with(':') => format!("{prefix}{id}"),
            id => format!("{prefix}:{id}"),
        };
        normalize_module_id(&joined)
    };
    // Rebases a path of the nested build onto the outer root and resolves `..`
    // lexically.
    let rebase = |path: &str| -> String {
        if Path::new(path).is_absolute() {
            return path.to_string();
        }
        let joined = if path.is_empty() || path == "." {
            rel.clone()
        } else {
            format!("{rel}/{path}")
        };
        normalize_rel_path(&joined)
    };
    let owned_by_nested_dir = |path: &Option<String>| -> bool {
        path.as_deref().is_some_and(|p| {
            let p = p.trim_end_matches('/');
            p == rel || p.starts_with(&format!("{rel}/"))
        })
    };
    outer.modules.retain(|m| !owned_by_nested_dir(&m.path));

    let outer_incomplete = outer.incomplete_compilations();
    let nested_incomplete = nested.incomplete_compilations();

    // Index only source roots actually compiled by an outer compilation, with
    // their language, Ant excludes, and effective compilation view.
    let mut outer_owned_roots: Vec<OuterOwnedRoot> = Vec::new();
    for module in &outer.modules {
        let module_args: &[String] = module
            .compiler
            .as_ref()
            .map_or(&[], |c| c.java_compiler_args.as_slice());
        for compilation in module.effective_compilations() {
            // A cross-build compilation has its own module identities.
            // Archive equality alone cannot establish equivalence in this case.
            if !compilation.depends_on.is_empty()
                || !compilation.other_outputs.is_empty()
                || compilation
                    .classpath
                    .iter()
                    .any(|item| matches!(item, ClasspathItem::Compilation { .. }))
                || module
                    .module_deps
                    .iter()
                    .any(|d| compilation.scopes.contains(&d.scope))
            {
                continue;
            }
            let archive_paths: Vec<String> = module
                .compilation_archives(outer, &compilation)
                .into_iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            let release = module.release_of(&compilation);
            let source = module.source_of(&compilation);
            let compiler_args = compilation
                .java_compiler_args
                .clone()
                .unwrap_or_else(|| module_args.to_vec());
            let platform_home = module.platform_home(&compilation).map(str::to_string);
            for comp_root in &compilation.source_roots {
                let norm_comp = relativize_to_root(comp_root, root, &canon_root);
                if norm_comp.is_empty() {
                    continue;
                }
                for sr in &module.source_roots {
                    let Some(lang) = sr.language.as_deref() else {
                        continue;
                    };
                    if matches!(sr.kind.as_str(), "resource" | "test-resource") {
                        continue;
                    }
                    if relativize_to_root(&sr.path, root, &canon_root) == norm_comp {
                        outer_owned_roots.push(OuterOwnedRoot {
                            norm_path: norm_comp.clone(),
                            language: lang.to_string(),
                            filter: compilation.filter_for(sr),
                            module_id: module.id.clone(),
                            compilation_name: compilation.name.clone(),
                            archive_paths: archive_paths.clone(),
                            release,
                            source,
                            compiler_args: compiler_args.clone(),
                            platform_home: platform_home.clone(),
                            classpath_incomplete: outer_incomplete
                                .contains(&(module.id.clone(), compilation.name.clone())),
                        });
                    }
                }
            }
        }
    }
    outer_owned_roots.sort_by(|a, b| {
        b.norm_path
            .len()
            .cmp(&a.norm_path.len())
            .then_with(|| a.norm_path.cmp(&b.norm_path))
    });

    let rel_norm = normalize_rel_path(rel);
    let find_outer_owner =
        |norm: &str, lang: Option<&str>, excludes: &[String]| -> Option<&OuterOwnedRoot> {
            let inside_nested = !rel_norm.is_empty() && path_is_within(norm, &rel_norm);
            if inside_nested {
                return None;
            }
            outer_owned_roots
                .iter()
                .find(|o| o.owns(norm, lang, excludes))
        };

    let mut replaced: FxHashMap<(String, String), Vec<(String, String)>> = FxHashMap::default();
    let complete = outer.module_deps_complete() && nested.module_deps_complete();
    let jar_offset = outer.jar_pool.len();
    outer.jar_pool.extend(nested.jar_pool);
    outer
        .failed_builds
        .extend(nested.failed_builds.into_iter().map(|failed| FailedBuild {
            path: rebase(&failed.path),
            ..failed
        }));

    let mut merged_count = 0;
    for mut module in nested.modules {
        let orig_id = module.id.clone();
        let id = remap_id(&module.id);
        let path = rebase(module.path.as_deref().unwrap_or(""));
        // A build reached by two routes merges once. A different module that
        // holds the id keeps it.
        if let Some(held) = outer.modules.iter().find(|m| m.id == id) {
            if held.path.as_deref().map(normalize_rel_path) != Some(path.clone()) {
                warnings.push(format!(
                    "Warning: the module {id} of the nested build in {rel} ({path}) has the id of the module in {}, so it is left out",
                    held.path.as_deref().unwrap_or("")
                ));
            }
            continue;
        }
        merged_count += 1;
        module.id = id;
        module.path = Some(path);
        for sr in &mut module.source_roots {
            sr.path = rebase(&sr.path);
        }
        for dep in &mut module.dependency_refs {
            dep.index += jar_offset;
        }
        for dep in &mut module.module_deps {
            dep.id = remap_id(&dep.id);
        }
        for item in &mut module.exported_classpath {
            match item {
                ClasspathItem::Archive { index } => *index += jar_offset,
                ClasspathItem::Compilation { module, .. } => *module = remap_id(module),
            }
        }
        for compilation in &mut module.compilations {
            for src_root in &mut compilation.source_roots {
                *src_root = rebase(src_root);
            }
            for friend in &mut compilation.friend_module_compilations {
                friend.module = remap_id(&friend.module);
            }
            for item in &mut compilation.classpath {
                match item {
                    ClasspathItem::Archive { index } => *index += jar_offset,
                    ClasspathItem::Compilation { module, .. } => *module = remap_id(module),
                }
            }
        }

        // Meta lookup for each rebased `module.source_roots` entry.
        let root_meta: FxHashMap<String, (Option<String>, Vec<String>)> = module
            .source_roots
            .iter()
            .map(|sr| {
                (
                    relativize_to_root(&sr.path, root, &canon_root),
                    (sr.language.clone(), sr.excludes.clone()),
                )
            })
            .collect();

        // Materialize implicit main/test edges before dropping any borrowed
        // roots, so a derived test also inherits all owners of an emptied main.
        let mut compilations = if module.compilations.is_empty() {
            module.effective_compilations()
        } else {
            std::mem::take(&mut module.compilations)
        };

        let mut emptied: FxHashSet<String> = FxHashSet::default();
        let mut borrowed_outer_deps: Vec<(String, String, String)> = Vec::new();
        let mut kept_by_any_compilation: FxHashSet<String> = FxHashSet::default();
        let mut dropped_by_some_compilation: FxHashSet<String> = FxHashSet::default();

        for compilation in &mut compilations {
            let mut roots = std::mem::take(&mut compilation.source_roots);
            let mut stripped_outer_comps: Vec<(String, String)> = Vec::new();
            let mut had_owned_elsewhere = false;
            let comp_incomplete =
                nested_incomplete.contains(&(orig_id.clone(), compilation.name.clone()));

            roots.retain(|src_root| {
                let norm = relativize_to_root(src_root, root, &canon_root);
                // A compilation that selects its own files compiles no whole
                // root, so the outer compilation never owns it.
                let selects_files = compilation
                    .source_filter
                    .as_ref()
                    .is_some_and(|f| !f.includes.is_empty());
                if let Some((language, excludes)) = root_meta.get(&norm)
                    && !selects_files
                    && let Some(owner) = find_outer_owner(
                        &norm,
                        language.as_deref(),
                        compilation
                            .source_filter
                            .as_ref()
                            .map_or(excludes, |f| &f.excludes),
                    )
                    && !is_distinct_compilation_view(
                        outer,
                        &module,
                        compilation,
                        comp_incomplete,
                        owner,
                    )
                {
                    had_owned_elsewhere = true;
                    dropped_by_some_compilation.insert(norm);
                    let pair = (owner.module_id.clone(), owner.compilation_name.clone());
                    if !stripped_outer_comps.contains(&pair) {
                        stripped_outer_comps.push(pair);
                    }
                    false
                } else {
                    kept_by_any_compilation.insert(norm);
                    true
                }
            });

            compilation.source_roots = roots;
            if had_owned_elsewhere && compilation.source_roots.is_empty() {
                emptied.insert(compilation.name.clone());
                replaced.insert(
                    (module.id.clone(), compilation.name.clone()),
                    stripped_outer_comps,
                );
            } else if !stripped_outer_comps.is_empty() {
                let scope = compilation
                    .scopes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "compile".into());
                let has_explicit_classpath = !compilation.classpath.is_empty();
                for (outer_mod, outer_comp) in stripped_outer_comps {
                    borrowed_outer_deps.push((
                        outer_mod.clone(),
                        outer_comp.clone(),
                        scope.clone(),
                    ));
                    if has_explicit_classpath {
                        let item = ClasspathItem::Compilation {
                            module: outer_mod,
                            compilation: outer_comp,
                        };
                        if !compilation.classpath.contains(&item) {
                            compilation.classpath.push(item);
                        }
                    }
                }
            }
        }

        module.source_roots.retain(|sr| {
            let norm = relativize_to_root(&sr.path, root, &canon_root);
            kept_by_any_compilation.contains(&norm) || !dropped_by_some_compilation.contains(&norm)
        });
        compilations.retain(|c| !emptied.contains(&c.name));
        module.compilations = compilations;
        for (outer_mod, outer_comp, scope) in borrowed_outer_deps {
            let comp_opt = (outer_comp != "main").then_some(outer_comp);
            if !module
                .module_deps
                .iter()
                .any(|d| d.id == outer_mod && d.compilation == comp_opt)
            {
                module.module_deps.push(ModuleDepConfig {
                    id: outer_mod,
                    scope,
                    exported: false,
                    compilation: comp_opt,
                });
            }
        }
        outer.modules.push(module);
    }

    if !replaced.is_empty() {
        let first_nested = outer.modules.len() - merged_count;
        redirect_replaced_compilations(&mut outer.modules[first_nested..], &replaced);
    }
    outer.module_edges_complete = Some(complete);
    warnings
}

/// Expand every reference in `modules` (`module_deps`, `depends_on`, and
/// `classpath`) to an emptied nested compilation into **all** outer owning
/// compilations in order (`REQ-9759`).
fn redirect_replaced_compilations(
    modules: &mut [ModuleConfig],
    replaced: &FxHashMap<(String, String), Vec<(String, String)>>,
) {
    for module in modules {
        let module_id = &module.id;
        let deps = std::mem::take(&mut module.module_deps);
        for dep in deps {
            let named = dep.compilation.clone().unwrap_or_else(|| "main".into());
            match replaced.get(&(dep.id.clone(), named)) {
                None => {
                    if !module
                        .module_deps
                        .iter()
                        .any(|d| d.id == dep.id && d.compilation == dep.compilation)
                    {
                        module.module_deps.push(dep);
                    }
                }
                Some(owners) => {
                    for (to_module, to_compilation) in owners {
                        let comp_opt = (to_compilation != "main").then(|| to_compilation.clone());
                        if !module
                            .module_deps
                            .iter()
                            .any(|d| d.id == *to_module && d.compilation == comp_opt)
                        {
                            module.module_deps.push(ModuleDepConfig {
                                id: to_module.clone(),
                                scope: dep.scope.clone(),
                                exported: dep.exported,
                                compilation: comp_opt,
                            });
                        }
                    }
                }
            }
        }

        redirect_classpath(&mut module.exported_classpath, replaced);
        let mut extra_module_deps: Vec<(String, String, String)> = Vec::new();
        for compilation in &mut module.compilations {
            let scope = compilation
                .scopes
                .first()
                .cloned()
                .unwrap_or_else(|| "compile".into());
            let mut redirected_from_depends_on: Vec<ClasspathItem> = Vec::new();
            compilation.depends_on.retain(|name| {
                match replaced.get(&(module_id.clone(), name.clone())) {
                    None => true,
                    Some(owners) => {
                        for (to_module, to_compilation) in owners {
                            extra_module_deps.push((
                                to_module.clone(),
                                to_compilation.clone(),
                                scope.clone(),
                            ));
                            redirected_from_depends_on.push(ClasspathItem::Compilation {
                                module: to_module.clone(),
                                compilation: to_compilation.clone(),
                            });
                        }
                        false
                    }
                }
            });

            // A friend edge to a compilation the merge emptied has nothing
            // left to name.
            compilation
                .friend_compilations
                .retain(|name| !replaced.contains_key(&(module_id.clone(), name.clone())));

            let mut friends = Vec::new();
            for friend in std::mem::take(&mut compilation.friend_module_compilations) {
                if let Some(owners) =
                    replaced.get(&(friend.module.clone(), friend.compilation.clone()))
                {
                    for (owner_module, owner_compilation) in owners {
                        if owner_module == module_id && owner_compilation == &compilation.name {
                            continue;
                        }
                        let redirected = crate::sync::CompilationReference {
                            module: owner_module.clone(),
                            compilation: owner_compilation.clone(),
                        };
                        if !friends.contains(&redirected) {
                            friends.push(redirected);
                        }
                    }
                } else if !friends.contains(&friend) {
                    friends.push(friend);
                }
            }
            compilation.friend_module_compilations = friends;
            redirect_classpath(&mut compilation.classpath, replaced);
            for item in redirected_from_depends_on {
                if !compilation.classpath.contains(&item) {
                    compilation.classpath.push(item);
                }
            }
        }

        for (to_module, to_compilation, scope) in extra_module_deps {
            let comp_opt = (to_compilation != "main").then_some(to_compilation);
            if !module
                .module_deps
                .iter()
                .any(|d| d.id == to_module && d.compilation == comp_opt)
            {
                module.module_deps.push(ModuleDepConfig {
                    id: to_module,
                    scope,
                    exported: false,
                    compilation: comp_opt,
                });
            }
        }
    }
}

fn redirect_classpath(
    path: &mut Vec<ClasspathItem>,
    replaced: &FxHashMap<(String, String), Vec<(String, String)>>,
) {
    for entry in std::mem::take(path) {
        if let ClasspathItem::Compilation {
            module,
            compilation,
        } = &entry
            && let Some(owners) = replaced.get(&(module.clone(), compilation.clone()))
        {
            for (id, name) in owners {
                let expanded = ClasspathItem::Compilation {
                    module: id.clone(),
                    compilation: name.clone(),
                };
                if !path.contains(&expanded) {
                    path.push(expanded);
                }
            }
        } else if !path.contains(&entry) {
            path.push(entry);
        }
    }
}

#[cfg(test)]
#[path = "ownership_tests.rs"]
mod tests;
