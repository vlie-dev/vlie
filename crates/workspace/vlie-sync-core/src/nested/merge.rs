// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Merging a nested build's model into the model of the build that holds
//! it: what it replaces there, and which outer compilations stand for the
//! source roots it borrows (`REQ-9762`, `REQ-9906`).

use std::cell::OnceCell;
use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_sync_inputs::hashes::{BuildDiscoverySource, DiskBuildDiscoverySource};

use super::super::config::{
    ClasspathItem, CompilationConfig, CompilationReference, DependencyConfig, FailedBuild,
    ModuleConfig, ModuleDepConfig, ProjectConfig, SourceRootConfig,
};
use super::ownership::{NestedCompilation, OuterOwners, is_compiled};
use super::paths::{BuildRoot, Mount, compilations_of, path_is_within, retain_outputs, unsupplied};

/// A compilation by its module's id and its name.
type CompilationKey = (String, String);

/// Each nested compilation the merge emptied, with the outer compilations
/// that compile its sources, in the order of its roots.
type Replaced = FxHashMap<CompilationKey, Vec<CompilationKey>>;

/// What a merge added to the outer model.
#[derive(Debug, Default)]
pub struct Merged {
    /// The ids the nested build's modules have in the outer model.
    pub modules: FxHashSet<String>,
    /// One for each module left out because another module holds its id.
    pub warnings: Vec<String>,
}

/// Merge `nested`, the model of the build in `rel`, into `outer`, the model
/// of the build at `root`.
///
/// Paths and module ids resolve `..` lexically, so a build has one path and
/// one id however it was reached. One that still climbs above `outer`'s root
/// keeps its `..` for the build that includes `outer` to resolve;
/// [`confine_to_root`](super::confine_to_root) drops it once the outermost
/// model is complete.
pub fn merge_build(
    root: &Path,
    outer: &mut ProjectConfig,
    nested: ProjectConfig,
    rel: &str,
) -> Merged {
    merge_build_from(&DiskBuildDiscoverySource, root, outer, nested, rel)
}

/// Merge using the supplied path observations for root identity and ownership.
pub fn merge_build_from(
    source: &dyn BuildDiscoverySource,
    root: &Path,
    outer: &mut ProjectConfig,
    nested: ProjectConfig,
    rel: &str,
) -> Merged {
    let root = BuildRoot::of_from(root, source);
    let mount = Mount::at(rel);
    let remodeled = drop_remodeled(outer, &nested, &root, &mount);

    // Most builds compile their own directory alone, and then no outer
    // compilation stands for any of theirs.
    let borrows = borrows_sources(&nested, &root, &mount);
    let (owners, incomplete) = if borrows {
        (
            OuterOwners::of(outer, &root),
            nested.incomplete_compilations(),
        )
    } else {
        Default::default()
    };
    let edges_complete = outer.module_deps_complete() && nested.module_deps_complete();

    let pool = intern_archives(&mut outer.jar_pool, nested.jar_pool);
    for failed in nested.failed_builds {
        let failed = FailedBuild {
            path: mount.path(&failed.path),
            ..failed
        };
        push_failure(&mut outer.failed_builds, failed);
    }

    let mut held: FxHashMap<String, Option<String>> = outer
        .modules
        .iter()
        .map(|m| (m.id.clone(), m.path.as_deref().map(|p| root.relative(p))))
        .collect();
    let mut merged = Merged::default();
    let mut replaced = Replaced::default();
    let first_nested = outer.modules.len();
    for mut module in nested.modules {
        let id = mount.module_id(&module.id);
        // Spelled as `held` spells it, so an absolute path of a directory
        // under the root equals the relative one. A module with no directory
        // of its own still belongs to the mounted build; its root is the
        // fallback boundary for the final confinement check.
        let path = Some(root.relative(&mount.path(module.path.as_deref().unwrap_or("."))));
        // A build reached by two routes merges once. A different module that
        // holds the id keeps it.
        if let Some(holder) = held.get(&id) {
            if *holder != path {
                merged.warnings.push(format!(
                    "Warning: the module {id} of the nested build in {rel} ({path}) has the id \
                     of the module in {}, so it is left out",
                    holder.as_deref().unwrap_or(""),
                    path = path.as_deref().unwrap_or(""),
                ));
            }
            continue;
        }
        let own_id = std::mem::replace(&mut module.id, id);
        module.path = path;
        rebase_module(&mut module, &mount, &pool);
        // The implicit main and test edges are spelled out before a borrowed
        // root goes, so a derived test inherits every owner of an emptied
        // main.
        if module.compilations.is_empty() {
            module.compilations = module.effective_compilations();
        }
        if borrows {
            let is_incomplete =
                |name: &str| incomplete.contains(&(own_id.clone(), name.to_string()));
            drop_borrowed_roots(
                outer,
                &owners,
                (&root, &mount),
                is_incomplete,
                &mut module,
                &mut replaced,
            );
        }
        held.insert(module.id.clone(), module.path.clone());
        merged.modules.insert(module.id.clone());
        outer.modules.push(module);
    }

    if !replaced.is_empty() {
        redirect_replaced_compilations(&mut outer.modules[first_nested..], &replaced);
    }
    drop_lost_outputs(outer, remodeled, &mut merged.warnings);
    outer.module_edges_complete = Some(edges_complete);
    merged
}

/// Record `failed` once, however many builds include the one that failed.
pub fn push_failure(failures: &mut Vec<FailedBuild>, failed: FailedBuild) {
    if !failures.contains(&failed) {
        failures.push(failed);
    }
}

/// Drop each outer module in the nested build's directory that the nested
/// build models as well: one in the directory of a nested module, or one
/// whose source roots the nested build all compiles, resources aside. The
/// build that owns a directory is the one that compiles it. Any other module
/// there is the outer build's alone, as a Gradle module beside a Maven
/// reactor in one directory is, and stays. Returns the compilations with
/// sources of the modules it drops.
fn drop_remodeled(
    outer: &mut ProjectConfig,
    nested: &ProjectConfig,
    root: &BuildRoot<'_>,
    mount: &Mount,
) -> FxHashSet<CompilationKey> {
    let spelled = |path: &str| root.relative(&mount.path(path));
    let mut dirs: FxHashSet<String> = FxHashSet::default();
    let mut compiled: FxHashSet<String> = FxHashSet::default();
    for module in &nested.modules {
        dirs.extend(module.path.as_deref().map(spelled));
        let roots = module.source_roots.iter().filter(|r| is_compiled(r));
        compiled.extend(roots.map(|r| spelled(&r.path)));
        let in_compilations = module.compilations.iter().flat_map(|c| &c.source_roots);
        compiled.extend(in_compilations.map(|path| spelled(path)));
    }
    let stays = |module: &ModuleConfig| {
        let Some(path) = module.path.as_deref().map(|path| root.relative(path)) else {
            return true;
        };
        if !path_is_within(&path, mount.dir()) {
            return true;
        }
        if dirs.contains(&path) {
            return false;
        }
        let mut roots = module
            .source_roots
            .iter()
            .filter(|r| is_compiled(r))
            .peekable();
        let remodeled = roots.peek().is_some()
            && roots.all(|source_root| {
                let source_root = root.relative(&source_root.path);
                compiled.iter().any(|dir| path_is_within(&source_root, dir))
            });
        !remodeled
    };
    let mut dropped = FxHashSet::default();
    outer.modules.retain(|module| {
        let stays = stays(module);
        if !stays {
            let compiled = module.effective_compilations().into_iter();
            dropped.extend(
                compiled
                    .filter(|c| !c.source_roots.is_empty())
                    .map(|c| (module.id.clone(), c.name)),
            );
        }
        stays
    });
    dropped
}

/// Take the outputs of `remodeled`, the compilations of dropped outer
/// modules, off each classpath where the module that now holds the id has no
/// such compilation. One whose module is gone whole may still come with
/// another build, so [`confine_to_root`](super::confine_to_root) judges it.
fn drop_lost_outputs(
    outer: &mut ProjectConfig,
    remodeled: FxHashSet<CompilationKey>,
    warnings: &mut Vec<String>,
) {
    if remodeled.is_empty() {
        return;
    }
    let held = compilations_of(outer);
    let lost: FxHashSet<CompilationKey> = remodeled
        .into_iter()
        .filter(|(id, name)| held.get(id).is_some_and(|names| !names.contains(name)))
        .collect();
    retain_outputs(outer, |user, producer, compilation| {
        let keep = !lost.contains(&(producer.to_owned(), compilation.to_owned()));
        if !keep {
            let warning = unsupplied(user, producer, compilation);
            if !warnings.contains(&warning) {
                warnings.push(warning);
            }
        }
        keep
    });
}

/// Whether the nested build compiles a source root outside its directory.
fn borrows_sources(nested: &ProjectConfig, root: &BuildRoot<'_>, mount: &Mount) -> bool {
    nested.modules.iter().any(|module| {
        let own = module.source_roots.iter().map(|r| &r.path);
        own.chain(module.compilations.iter().flat_map(|c| &c.source_roots))
            .any(|path| !path_is_within(&root.relative(&mount.path(path)), mount.dir()))
    })
}

/// Add the archives of `nested` to `pool`, each file and artifact once, and
/// return the index in `pool` of each entry of `nested`.
fn intern_archives(pool: &mut Vec<DependencyConfig>, nested: Vec<DependencyConfig>) -> Vec<usize> {
    let mut known: FxHashMap<(String, String), usize> = FxHashMap::default();
    for (index, archive) in pool.iter().enumerate() {
        known
            .entry((archive.path.clone(), archive.id.clone()))
            .or_insert(index);
    }
    nested
        .into_iter()
        .map(|archive| {
            let key = (archive.path.clone(), archive.id.clone());
            let index = *known.entry(key).or_insert(pool.len());
            match pool.get_mut(index) {
                Some(held) => {
                    if held.source_path.is_none() {
                        held.source_path = archive.source_path;
                    }
                }
                None => pool.push(archive),
            }
            index
        })
        .collect()
}

/// Spell every path, module id and archive index of `module` as the outer
/// model does. `pool` holds the new index of each archive; the reader has
/// checked that the model names no other.
fn rebase_module(module: &mut ModuleConfig, mount: &Mount, pool: &[usize]) {
    for source_root in &mut module.source_roots {
        source_root.path = mount.path(&source_root.path);
    }
    module.dependency_refs.retain_mut(|dep| {
        let index = pool.get(dep.index);
        dep.index = index.copied().unwrap_or(dep.index);
        index.is_some()
    });
    for dep in &mut module.module_deps {
        dep.id = mount.module_id(&dep.id);
    }
    let rebase_classpath = |classpath: &mut Vec<ClasspathItem>| {
        classpath.retain_mut(|item| match item {
            ClasspathItem::Archive { index } => match pool.get(*index) {
                Some(&interned) => {
                    *index = interned;
                    true
                }
                None => false,
            },
            ClasspathItem::Compilation { module, .. } => {
                *module = mount.module_id(module);
                true
            }
        });
    };
    rebase_classpath(&mut module.exported_classpath);
    for compilation in &mut module.compilations {
        for source_root in &mut compilation.source_roots {
            *source_root = mount.path(source_root);
        }
        for friend in &mut compilation.friend_module_compilations {
            friend.module = mount.module_id(&friend.module);
        }
        rebase_classpath(&mut compilation.classpath);
    }
}

/// Take from the nested `module` each source root outside its build's own
/// directory that an outer compilation already compiles the same way, and
/// make its compilations depend on that compilation instead. One left with
/// no root is removed and named in `replaced`, for the edges to it to be
/// redirected. A source set that another refines keeps its roots: it is
/// compiled together with that one, and only a source set of the same module
/// can be refined.
fn drop_borrowed_roots(
    outer: &ProjectConfig,
    owners: &OuterOwners,
    (root, mount): (&BuildRoot<'_>, &Mount),
    is_incomplete: impl Fn(&str) -> bool,
    module: &mut ModuleConfig,
    replaced: &mut Replaced,
) {
    // One directory can hold a Java and a Kotlin root, each with files of
    // its own that it leaves out.
    let mut declared: FxHashMap<String, Vec<&SourceRootConfig>> = FxHashMap::default();
    for source_root in &module.source_roots {
        declared
            .entry(root.relative(&source_root.path))
            .or_default()
            .push(source_root);
    }

    let mut compilations = std::mem::take(&mut module.compilations);
    let refined: FxHashSet<String> = compilations
        .iter()
        .flat_map(|c| &c.kmp_depends_on)
        .cloned()
        .collect();
    let of_module: &ModuleConfig = module;
    let mut borrowed: Vec<ModuleDepConfig> = Vec::new();
    let mut kept: FxHashSet<String> = FxHashSet::default();
    let mut dropped: FxHashSet<String> = FxHashSet::default();
    compilations.retain_mut(|compilation| {
        if refined.contains(&compilation.name) {
            kept.extend(
                compilation
                    .source_roots
                    .iter()
                    .map(|path| root.relative(path)),
            );
            return true;
        }
        let mut taken_over: Vec<CompilationKey> = Vec::new();
        let mut own_roots: Vec<String> = Vec::new();
        let source_roots = std::mem::take(&mut compilation.source_roots);
        let of_compilation: &CompilationConfig = compilation;
        let as_nested = OnceCell::new();
        for source_root in source_roots {
            let path = root.relative(&source_root);
            let roots = declared
                .get(&path)
                .filter(|_| !path_is_within(&path, mount.dir()));
            let standing = roots.and_then(|roots| {
                as_nested
                    .get_or_init(|| {
                        let incomplete = is_incomplete(&of_compilation.name);
                        NestedCompilation::of(outer, of_module, of_compilation, incomplete)
                    })
                    .owners_of(owners, &path, roots)
            });
            let Some(standing) = standing else {
                kept.insert(path);
                own_roots.push(source_root);
                continue;
            };
            dropped.insert(path);
            for owner in standing {
                let owner = (owner.module.clone(), owner.name.clone());
                if !taken_over.contains(&owner) {
                    taken_over.push(owner);
                }
            }
        }
        drop(as_nested);
        compilation.source_roots = own_roots;
        if taken_over.is_empty() {
            return true;
        }
        if compilation.source_roots.is_empty() {
            replaced.insert((of_module.id.clone(), compilation.name.clone()), taken_over);
            return false;
        }
        let scope = scope_of(&compilation.scopes);
        let by_scope = reads_by_scope(compilation);
        for owner in taken_over {
            push_dep(&mut borrowed, edge_to(&owner, &scope, false));
            if !by_scope {
                push_item(&mut compilation.classpath, output_of(owner));
            }
        }
        true
    });
    module.compilations = compilations;
    module.source_roots.retain(|source_root| {
        let path = root.relative(&source_root.path);
        kept.contains(&path) || !dropped.contains(&path)
    });
    for dep in borrowed {
        push_dep(&mut module.module_deps, dep);
    }
}

/// Whether `compilation` reads the dependencies its scopes take, and so the
/// new module edges too. One entry on its classpath would make that an
/// ordered one, which hides all of them.
fn reads_by_scope(compilation: &CompilationConfig) -> bool {
    compilation.classpath.is_empty() && !compilation.scopes.is_empty()
}

/// The scope an edge of a compilation that takes `scopes` has.
fn scope_of(scopes: &[String]) -> String {
    scopes.first().cloned().unwrap_or_else(|| "compile".into())
}

/// The module dependency that reads `owner` at `scope`.
fn edge_to(owner: &CompilationKey, scope: &str, exported: bool) -> ModuleDepConfig {
    let (module, compilation) = owner;
    ModuleDepConfig {
        id: module.clone(),
        scope: scope.to_string(),
        exported,
        compilation: (compilation != "main").then(|| compilation.clone()),
    }
}

/// The classpath entry that reads `owner`.
fn output_of((module, compilation): CompilationKey) -> ClasspathItem {
    ClasspathItem::Compilation {
        module,
        compilation,
    }
}

/// Add `dep` unless `deps` reads the same compilation at the same scope.
/// The same one at another scope is an edge of its own: a compilation takes
/// only the scopes it lists.
fn push_dep(deps: &mut Vec<ModuleDepConfig>, dep: ModuleDepConfig) {
    let held = deps
        .iter_mut()
        .find(|d| d.id == dep.id && d.compilation == dep.compilation && d.scope == dep.scope);
    match held {
        Some(held) => held.exported |= dep.exported,
        None => deps.push(dep),
    }
}

fn push_item(classpath: &mut Vec<ClasspathItem>, item: ClasspathItem) {
    if !classpath.contains(&item) {
        classpath.push(item);
    }
}

/// Expand every reference in `modules` (`module_deps`, `depends_on`,
/// `classpath` and friends) to an emptied nested compilation into **all**
/// outer owning compilations in order (`REQ-9759`).
fn redirect_replaced_compilations(modules: &mut [ModuleConfig], replaced: &Replaced) {
    for module in modules {
        for dep in std::mem::take(&mut module.module_deps) {
            let named = dep.compilation.clone().unwrap_or_else(|| "main".into());
            match replaced.get(&(dep.id.clone(), named)) {
                None => push_dep(&mut module.module_deps, dep),
                Some(owners) => {
                    for owner in owners {
                        let edge = edge_to(owner, &dep.scope, dep.exported);
                        push_dep(&mut module.module_deps, edge);
                    }
                }
            }
        }
        redirect_classpath(&mut module.exported_classpath, replaced);

        let module_id = &module.id;
        let local = |name: &String| replaced.get(&(module_id.clone(), name.clone()));
        let mut inherited: Vec<ModuleDepConfig> = Vec::new();
        for compilation in &mut module.compilations {
            let scope = scope_of(&compilation.scopes);
            let by_scope = reads_by_scope(compilation);
            let unordered = compilation.classpath.is_empty();
            let mut redirected = false;
            let mut outputs: Vec<ClasspathItem> = Vec::new();
            compilation.depends_on.retain(|name| {
                let Some(owners) = local(name) else {
                    // An ordered classpath names this one already.
                    if unordered {
                        outputs.push(output_of((module_id.clone(), name.clone())));
                    }
                    return true;
                };
                redirected = true;
                for owner in owners {
                    inherited.push(edge_to(owner, &scope, false));
                    outputs.push(output_of(owner.clone()));
                }
                false
            });

            // A friend the merge emptied is one of another module now. No
            // refinement edge names an emptied compilation, which keeps its
            // roots where another refines it.
            let friends = std::mem::take(&mut compilation.friend_compilations);
            let (emptied, kept): (Vec<String>, Vec<String>) =
                friends.into_iter().partition(|name| local(name).is_some());
            compilation.friend_compilations = kept;
            compilation
                .friend_module_compilations
                .extend(emptied.into_iter().map(|name| CompilationReference {
                    module: module_id.clone(),
                    compilation: name,
                }));

            redirect_friends(
                &mut compilation.friend_module_compilations,
                (module_id, &compilation.name),
                replaced,
            );
            redirect_classpath(&mut compilation.classpath, replaced);
            if redirected && !by_scope {
                for item in outputs {
                    push_item(&mut compilation.classpath, item);
                }
            }
        }
        for dep in inherited {
            push_dep(&mut module.module_deps, dep);
        }
    }
}

/// Point each friend of `compilation` that the merge emptied at the
/// compilations that own its sources, but never at `compilation` itself.
fn redirect_friends(
    friends: &mut Vec<CompilationReference>,
    (own_module, own_name): (&String, &String),
    replaced: &Replaced,
) {
    for friend in std::mem::take(friends) {
        let key = (friend.module, friend.compilation);
        let named = match replaced.get(&key) {
            Some(owners) => owners.clone(),
            None => vec![key],
        };
        for (module, compilation) in named {
            let is_self = module == *own_module && compilation == *own_name;
            let redirected = CompilationReference {
                module,
                compilation,
            };
            if !is_self && !friends.contains(&redirected) {
                friends.push(redirected);
            }
        }
    }
}

fn redirect_classpath(classpath: &mut Vec<ClasspathItem>, replaced: &Replaced) {
    let old = std::mem::take(classpath);
    classpath.reserve(old.len());
    let mut seen: FxHashSet<ClasspathItem> = FxHashSet::default();
    for entry in old {
        let ClasspathItem::Compilation {
            module,
            compilation,
        } = &entry
        else {
            if seen.insert(entry.clone()) {
                classpath.push(entry);
            }
            continue;
        };
        match replaced.get(&(module.clone(), compilation.clone())) {
            Some(owners) => {
                for owner in owners {
                    let item = output_of(owner.clone());
                    if seen.insert(item.clone()) {
                        classpath.push(item);
                    }
                }
            }
            None => {
                if seen.insert(entry.clone()) {
                    classpath.push(entry);
                }
            }
        }
    }
}
