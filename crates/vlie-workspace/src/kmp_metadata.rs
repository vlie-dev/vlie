// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source sets each metadata compilation reads of the Kotlin
//! Multiplatform composite metadata archives on its classpath.
//!
//! A composite metadata archive holds one klib per source set of the
//! library. The classpath pool holds one entry per source set it holds
//! ([`vlie_salsa::JarEntry::source_set`]), and a metadata compilation, one
//! whose target is common, ranks the entries of the source sets it sees,
//! as [`vlie_stubs::ProjectStructure::visible_source_sets`] decides from
//! the variants its platform compilations resolved the library to.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::TargetPlatform;
use vlie_project::{CompilationConfig, ModuleConfig, ProjectConfig};
use vlie_stubs::CompositeArchive;

/// The composite metadata archives bootstrap has opened, by path: `None`
/// for an archive that is no composite one.
#[derive(Default)]
pub(crate) struct CompositeArchives {
    opened: FxHashMap<PathBuf, Option<Arc<CompositeArchive>>>,
}

impl CompositeArchives {
    /// The composite metadata archive at `path`, opened once.
    pub(crate) fn get(&mut self, path: &Path) -> Option<Arc<CompositeArchive>> {
        if let Some(opened) = self.opened.get(path) {
            return opened.clone();
        }
        let opened = CompositeArchive::open(path).map(Arc::new);
        self.opened.insert(path.to_path_buf(), opened.clone());
        opened
    }
}

/// The source sets compilation `compilation` of `module` reads of each
/// composite metadata archive among `archives`, most specific first.
///
/// Only a metadata compilation reads a composite archive: kotlinc compiles
/// a platform compilation against the platform artifacts its build
/// resolves, and a composite archive declares no class of those. A
/// metadata compilation sees, of each library, the source sets the
/// platform compilations that compile it see, by the variants the project
/// model records each of them resolved the library to
/// ([`CompilationConfig::kmp_variants`]); a platform compilation that
/// records none, or an archive without coordinates, leaves the source sets
/// every published variant includes.
pub(crate) fn kmp_source_sets(
    config: &ProjectConfig,
    module: &ModuleConfig,
    compilations: &[CompilationConfig],
    compilation: &CompilationConfig,
    archives: &[PathBuf],
    composites: &mut CompositeArchives,
) -> BTreeMap<PathBuf, Arc<[SmolStr]>> {
    if compilation.target_platform != TargetPlatform::Common {
        return BTreeMap::new();
    }
    let platforms = depending_platforms(compilations, compilation);
    let libraries = library_ids(config, module);
    let mut views = BTreeMap::new();
    for path in archives {
        let Some(composite) = composites.get(path) else {
            continue;
        };
        let library = path.to_str().and_then(|p| libraries.get(p));
        let resolved: Vec<Option<&[String]>> = platforms
            .iter()
            .map(|platform| {
                let recorded = platform.kmp_variants.as_ref()?;
                let library = library?;
                Some(
                    recorded
                        .get(library.as_str())
                        .map_or(&[][..], Vec::as_slice),
                )
            })
            .collect();
        let visible = composite.structure.visible_source_sets(&resolved);
        views.insert(path.clone(), visible.into());
    }
    views
}

/// The platform compilations of `compilations` that compile `compilation`,
/// as the Kotlin Gradle plugin's platform compilations do: those whose
/// target isn't common, that no other compilation refines, and whose
/// `kmp_depends_on` closure holds it. A source set another one refines,
/// such as `androidMain` under `androidDebug`, is shared, not a compilation
/// of its own.
fn depending_platforms<'a>(
    compilations: &'a [CompilationConfig],
    compilation: &CompilationConfig,
) -> Vec<&'a CompilationConfig> {
    let by_name: FxHashMap<&str, &CompilationConfig> =
        compilations.iter().map(|c| (c.name.as_str(), c)).collect();
    let refined: FxHashSet<&str> = compilations
        .iter()
        .flat_map(|c| c.kmp_depends_on.iter().map(String::as_str))
        .collect();
    compilations
        .iter()
        .filter(|c| {
            c.target_platform != TargetPlatform::Common
                && c.name != compilation.name
                && !refined.contains(c.name.as_str())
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

/// The `group:module` of each dependency archive of `module` with
/// coordinates, by path.
fn library_ids<'a>(
    config: &'a ProjectConfig,
    module: &'a ModuleConfig,
) -> FxHashMap<&'a str, String> {
    module
        .dependency_refs
        .iter()
        .filter_map(|r| config.jar_pool.get(r.index))
        .chain(&module.dependencies)
        .filter(|dep| !dep.group.is_empty() && !dep.artifact.is_empty())
        .map(|dep| (dep.path.as_str(), format!("{}:{}", dep.group, dep.artifact)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compilation(name: &str, target: TargetPlatform, parents: &[&str]) -> CompilationConfig {
        CompilationConfig {
            name: name.to_owned(),
            target_platform: target,
            kmp_depends_on: parents.iter().map(|p| (*p).to_owned()).collect(),
            ..CompilationConfig::default()
        }
    }

    fn names(platforms: &[&CompilationConfig]) -> Vec<String> {
        platforms.iter().map(|c| c.name.clone()).collect()
    }

    /// The platforms of a shared source set are the leaf compilations
    /// under it: `androidMain`, which `androidDebug` refines, compiles
    /// nothing of its own, and `jvmMain` doesn't refine `webMain`.
    #[test]
    fn a_shared_source_set_is_compiled_by_the_leaf_platforms_under_it() {
        let compilations = [
            compilation("commonMain", TargetPlatform::Common, &[]),
            compilation("webMain", TargetPlatform::Common, &["commonMain"]),
            compilation("jvmMain", TargetPlatform::Jvm, &["commonMain"]),
            compilation("androidMain", TargetPlatform::Jvm, &["commonMain"]),
            compilation("androidDebug", TargetPlatform::Jvm, &["androidMain"]),
            compilation("jsMain", TargetPlatform::Js, &["webMain"]),
            compilation("wasmJsMain", TargetPlatform::Wasm, &["webMain"]),
        ];
        assert_eq!(
            names(&depending_platforms(&compilations, &compilations[0])),
            ["jvmMain", "androidDebug", "jsMain", "wasmJsMain"]
        );
        assert_eq!(
            names(&depending_platforms(&compilations, &compilations[1])),
            ["jsMain", "wasmJsMain"]
        );
    }

    /// A refinement cycle, which the project model rejects, ends the walk.
    #[test]
    fn a_refinement_cycle_ends_the_walk() {
        let compilations = [
            compilation("a", TargetPlatform::Common, &["b"]),
            compilation("b", TargetPlatform::Common, &["a"]),
            compilation("jvmMain", TargetPlatform::Jvm, &["a"]),
            compilation("other", TargetPlatform::Common, &[]),
        ];
        assert_eq!(
            names(&depending_platforms(&compilations, &compilations[1])),
            ["jvmMain"]
        );
        assert!(depending_platforms(&compilations, &compilations[3]).is_empty());
    }
}
