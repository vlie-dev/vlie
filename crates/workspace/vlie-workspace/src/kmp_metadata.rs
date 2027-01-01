// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source sets each metadata compilation reads of the Kotlin
//! Multiplatform composite metadata archives on its classpath.
//!
//! A composite metadata archive holds one klib per source set of the
//! library. The classpath pool holds one entry per source set it holds
//! ([`vlie_salsa::JarEntry::source_set`]), and a metadata compilation, one
//! whose target is common, ranks the entries of the source sets it sees,
//! as [`vlie_binary_archives::ProjectStructure::visible_source_sets_for`] decides from
//! the variants its platform compilations resolved the library to.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_binary_archives::{CompositeArchive, PlatformResolution};
use vlie_core::{KmpMetadataVisibility, TargetPlatform};
use vlie_project_model::{ClasspathItem, CompilationConfig, ModuleConfig, ProjectConfig};

/// The composite metadata archives bootstrap has opened, by path: `None`
/// for an archive that is no composite one.
#[derive(Default)]
pub struct CompositeArchives {
    opened: FxHashMap<PathBuf, Option<Arc<CompositeArchive>>>,
}

impl CompositeArchives {
    /// The composite metadata archive at `path`, opened once.
    pub fn get(&mut self, path: &Path) -> Option<Arc<CompositeArchive>> {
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
/// ([`CompilationConfig::kmp_variants`]). A platform compilation that
/// records none is left out; with none recorded, or for an archive without
/// coordinates, the compilation reads the source sets every platform
/// variant includes.
pub fn kmp_source_sets(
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
    let mut views = BTreeMap::new();
    let mut platforms: Option<Vec<&CompilationConfig>> = None;
    let mut libraries: Option<FxHashMap<&str, (&str, &str, String)>> = None;
    let mut concrete_cache: PlatformCoordPaths<'_> = FxHashMap::default();
    let visibility = compilation.kmp_metadata_visibility.unwrap_or_default();
    for path in archives {
        let Some(composite) = composites.get(path) else {
            continue;
        };
        let platforms =
            platforms.get_or_insert_with(|| depending_platforms(compilations, compilation));
        let libraries = libraries.get_or_insert_with(|| library_ids(config, module));
        let library = path.to_str().and_then(|p| libraries.get(p));
        let visible = library_source_sets(
            config,
            module,
            &composite.structure,
            platforms,
            library.map(|(g, a, id)| (*g, *a, id.as_str())),
            visibility,
            composites,
            &mut concrete_cache,
        );
        views.insert(path.clone(), visible.into());
    }
    views
}

/// The source sets of the library `library`, a `group:module`, with
/// structure metadata `structure`, that a metadata compilation compiled by
/// `platforms` sees, most specific first: each platform contributes the
/// variants its `kmp_variants` record names for the library. A library
/// omitted from a present record has no usable variant. A platform with
/// no record, or a library without coordinates, has an unknown resolution.
/// When `kmp_variants` omits the library but the platform's own classpath
/// resolves a concrete (non-composite) archive of the same `group:module`
/// (such as a plain Java POM JAR on JVM whose Gradle variant carries no
/// `org.jetbrains.kotlin.platform.type`), the platform instead contributes
/// [`PlatformResolution::ConcreteArtifact`].
#[expect(
    clippy::too_many_arguments,
    reason = "internal helper threading per-module lookup caches without wrapping"
)]
pub fn library_source_sets<'a>(
    config: &'a ProjectConfig,
    module: &'a ModuleConfig,
    structure: &vlie_binary_archives::ProjectStructure,
    platforms: &[&'a CompilationConfig],
    library: Option<(&str, &str, &str)>,
    visibility: KmpMetadataVisibility,
    composites: &mut CompositeArchives,
    concrete_cache: &mut PlatformCoordPaths<'a>,
) -> Vec<SmolStr> {
    let resolved: Vec<PlatformResolution<'_, String>> = platforms
        .iter()
        .map(|platform| {
            let Some(recorded) = platform.kmp_variants.as_ref() else {
                return PlatformResolution::Unrecorded;
            };
            let Some((group, artifact, full_id)) = library else {
                return PlatformResolution::Unrecorded;
            };
            match recorded.get(full_id) {
                Some(variants) => PlatformResolution::Variants(variants.as_slice()),
                None if platform_has_concrete_library(
                    config,
                    module,
                    platform,
                    group,
                    artifact,
                    composites,
                    concrete_cache,
                ) =>
                {
                    PlatformResolution::ConcreteArtifact
                }
                None => PlatformResolution::Variants(&[]),
            }
        })
        .collect();
    structure.visible_source_sets_for(&resolved, visibility)
}

pub type CoordPaths<'a> = FxHashMap<(&'a str, &'a str), Vec<&'a str>>;
pub type PlatformCoordPaths<'a> = FxHashMap<&'a str, CoordPaths<'a>>;

/// Whether `platform`'s compilation classpath contains a concrete
/// (non-composite) dependency archive with Maven coordinates `(group, artifact)`.
fn platform_has_concrete_library<'a>(
    config: &'a ProjectConfig,
    module: &'a ModuleConfig,
    platform: &'a CompilationConfig,
    group: &str,
    artifact: &str,
    composites: &mut CompositeArchives,
    concrete_cache: &mut PlatformCoordPaths<'a>,
) -> bool {
    let by_coords = concrete_cache
        .entry(platform.name.as_str())
        .or_insert_with(|| {
            let mut map: FxHashMap<(&'a str, &'a str), Vec<&'a str>> = FxHashMap::default();
            for dep in module.compilation_dependencies(config, platform) {
                if !dep.group.is_empty() && !dep.artifact.is_empty() {
                    map.entry((dep.group.as_str(), dep.artifact.as_str()))
                        .or_default()
                        .push(dep.path.as_str());
                }
            }
            map
        });
    by_coords.get(&(group, artifact)).is_some_and(|paths| {
        paths
            .iter()
            .any(|path| composites.get(Path::new(path)).is_none())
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

/// The `(group, artifact, "group:artifact")` of each dependency archive of
/// `module` with coordinates, by path.
fn library_ids<'a>(
    config: &'a ProjectConfig,
    module: &'a ModuleConfig,
) -> FxHashMap<&'a str, (&'a str, &'a str, String)> {
    module
        .dependency_refs
        .iter()
        .filter_map(|r| config.jar_pool.get(r.index))
        .chain(
            module
                .compilations
                .iter()
                .flat_map(|c| &c.classpath)
                .filter_map(|item| match item {
                    ClasspathItem::Archive { index } => config.jar_pool.get(*index),
                    ClasspathItem::Compilation { .. } => None,
                }),
        )
        .chain(&module.dependencies)
        .filter(|dep| !dep.group.is_empty() && !dep.artifact.is_empty())
        .map(|dep| {
            (
                dep.path.as_str(),
                (
                    dep.group.as_str(),
                    dep.artifact.as_str(),
                    format!("{}:{}", dep.group, dep.artifact),
                ),
            )
        })
        .collect()
}
