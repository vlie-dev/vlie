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
/// ([`CompilationConfig::kmp_variants`]). A platform compilation that
/// records none is left out; with none recorded, or for an archive without
/// coordinates, the compilation reads the source sets every platform
/// variant includes.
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
        let visible = library_source_sets(
            &composite.structure,
            &platforms,
            library.map(String::as_str),
        );
        views.insert(path.clone(), visible.into());
    }
    views
}

/// The source sets of the library `library`, a `group:module`, with
/// structure metadata `structure`, that a metadata compilation compiled by
/// `platforms` sees, most specific first: each platform contributes the
/// variants its `kmp_variants` record names for the library, none when the
/// record omits it, and an unknown resolution when it has no record or the
/// library has no coordinates.
fn library_source_sets(
    structure: &vlie_stubs::ProjectStructure,
    platforms: &[&CompilationConfig],
    library: Option<&str>,
) -> Vec<SmolStr> {
    let resolved: Vec<Option<&[String]>> = platforms
        .iter()
        .map(|platform| {
            let recorded = platform.kmp_variants.as_ref()?;
            Some(recorded.get(library?).map_or(&[][..], Vec::as_slice))
        })
        .collect();
    structure.visible_source_sets(&resolved)
}

/// The platform compilations of `compilations` that compile `compilation`,
/// as the Kotlin Gradle plugin's platform compilations do: the default
/// source sets of target compilations
/// ([`CompilationConfig::kmp_default_source_set`]) whose target isn't
/// common and whose `kmp_depends_on` closure holds it. The plugin links
/// every source set of a compilation, such as `androidMain` beside
/// `androidDebug`, to `commonMain` directly, so a source set no other one
/// refines is not therefore a compilation of its own.
fn depending_platforms<'a>(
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

    fn source_set(name: &str, target: TargetPlatform, parents: &[&str]) -> CompilationConfig {
        CompilationConfig {
            name: name.to_owned(),
            target_platform: target,
            kmp_depends_on: parents.iter().map(|p| (*p).to_owned()).collect(),
            ..CompilationConfig::default()
        }
    }

    /// The default source set of a target compilation.
    fn compilation(name: &str, target: TargetPlatform, parents: &[&str]) -> CompilationConfig {
        CompilationConfig {
            kmp_default_source_set: true,
            ..source_set(name, target, parents)
        }
    }

    fn names(platforms: &[&CompilationConfig]) -> Vec<String> {
        platforms.iter().map(|c| c.name.clone()).collect()
    }

    /// The source sets and edges the Kotlin Gradle plugin creates for an
    /// `androidTarget()` beside jvm, js and wasmJs targets: each of the
    /// Android compilations' source sets, `androidMain` among them,
    /// depends on `commonMain` or `commonTest` directly, and only the
    /// compilations' default source sets compile anything.
    fn android_build() -> Vec<CompilationConfig> {
        use TargetPlatform::{Android, Common, Js, Jvm, Wasm};
        vec![
            source_set("commonMain", Common, &[]),
            source_set("commonTest", Common, &[]),
            source_set("webMain", Common, &["commonMain"]),
            compilation("jvmMain", Jvm, &["commonMain"]),
            compilation("jvmTest", Jvm, &["commonTest"]),
            source_set("androidMain", Android, &["commonMain"]),
            compilation("androidDebug", Android, &["commonMain"]),
            compilation("androidRelease", Android, &["commonMain"]),
            source_set("androidUnitTest", Android, &["commonTest"]),
            compilation("androidUnitTestDebug", Android, &["commonTest"]),
            compilation("jsMain", Js, &["webMain"]),
            compilation("wasmJsMain", Wasm, &["webMain"]),
        ]
    }

    #[test]
    fn a_shared_source_set_is_compiled_by_the_target_compilations_under_it() {
        let build = android_build();
        let named = |name: &str| build.iter().find(|c| c.name == name).unwrap();
        assert_eq!(
            names(&depending_platforms(&build, named("commonMain"))),
            [
                "jvmMain",
                "androidDebug",
                "androidRelease",
                "jsMain",
                "wasmJsMain"
            ]
        );
        assert_eq!(
            names(&depending_platforms(&build, named("commonTest"))),
            ["jvmTest", "androidUnitTestDebug"]
        );
        assert_eq!(
            names(&depending_platforms(&build, named("webMain"))),
            ["jsMain", "wasmJsMain"]
        );
    }

    /// A refinement cycle, which the project model rejects, ends the walk.
    #[test]
    fn a_refinement_cycle_ends_the_walk() {
        let compilations = [
            source_set("a", TargetPlatform::Common, &["b"]),
            source_set("b", TargetPlatform::Common, &["a"]),
            compilation("jvmMain", TargetPlatform::Jvm, &["a"]),
            source_set("other", TargetPlatform::Common, &[]),
        ];
        assert_eq!(
            names(&depending_platforms(&compilations, &compilations[1])),
            ["jvmMain"]
        );
        assert!(depending_platforms(&compilations, &compilations[3]).is_empty());
    }

    /// kotlin-test's composite metadata, as `crates/vlie-stubs` reads it.
    fn kotlin_test() -> vlie_stubs::ProjectStructure {
        vlie_stubs::ProjectStructure::parse(
            br#"{"projectStructure":{"variants":[
              {"name":"jvmApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
              {"name":"jvmJUnitApiElements","sourceSet":["annotationsCommonMain","commonMain"]},
              {"name":"jsApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]}],
              "sourceSets":[{"name":"annotationsCommonMain","dependsOn":["commonMain"]},
              {"name":"assertionsCommonMain","dependsOn":["commonMain"]},{"name":"commonMain","dependsOn":[]}]}}"#,
        )
        .unwrap()
    }

    /// The variants each platform of `consumer` records for kotlin-test,
    /// `None` for a platform that records none.
    fn recorded<'a>(build: &'a [CompilationConfig], consumer: &str) -> Vec<Option<&'a [String]>> {
        let consumer = build.iter().find(|c| c.name == consumer).unwrap();
        depending_platforms(build, consumer)
            .into_iter()
            .map(|p| {
                let variants = p.kmp_variants.as_ref()?;
                Some(
                    variants
                        .get("org.jetbrains.kotlin:kotlin-test")
                        .map_or(&[][..], Vec::as_slice),
                )
            })
            .collect()
    }

    /// An Android unit test compilation whose classpath the build couldn't
    /// resolve records no variants, and `commonTest` still reads
    /// kotlin-test's assertions through the jvm test compilation.
    #[test]
    fn an_unresolved_android_compilation_leaves_the_recorded_platforms_to_decide() {
        let mut build = android_build();
        for c in &mut build {
            if c.name == "jvmTest" {
                c.kmp_variants = Some(BTreeMap::from([(
                    "org.jetbrains.kotlin:kotlin-test".to_owned(),
                    vec![
                        "jvmApiElements".to_owned(),
                        "jvmJUnitApiElements".to_owned(),
                    ],
                )]));
            }
        }
        let platforms = recorded(&build, "commonTest");
        assert_eq!(platforms.len(), 2);
        let mut visible = kotlin_test().visible_source_sets(&platforms);
        visible.sort();
        assert_eq!(
            visible,
            [
                "annotationsCommonMain",
                "assertionsCommonMain",
                "commonMain"
            ]
        );
    }

    /// The source sets the Kotlin Gradle plugin itself transformed for each
    /// metadata compilation of a recorded build, which a fixture holds as
    /// names: the compilations `vlie sync` wrote for the build, the
    /// structure metadata of each composite library on their classpaths,
    /// with the source sets each holds a klib of, and, per metadata
    /// compilation and library, the source sets the plugin's own transform
    /// handed to its compile task. The plugin hands over no source set the
    /// archive holds no klib of, and the classpath has no entry for one.
    fn matches_gradle(fixture: &str) {
        let build: serde_json::Value = serde_json::from_str(fixture).expect("a recorded build");
        let structure = |id: &str| {
            let document = serde_json::to_vec(&build["libraries"][id]).expect("a structure");
            vlie_stubs::ProjectStructure::parse(&document).expect("a structure")
        };
        let mut checked = 0;
        let mut mismatches = Vec::new();
        for module in build["modules"].as_array().expect("modules") {
            let recorded = module["compilations"].as_array().expect("compilations");
            let compilations: Vec<CompilationConfig> = recorded
                .iter()
                .map(|c| serde_json::from_value(c.clone()).expect("a compilation"))
                .collect();
            for (raw, compilation) in recorded.iter().zip(&compilations) {
                let Some(gradle) = raw["gradle"].as_object() else {
                    continue;
                };
                let platforms = depending_platforms(&compilations, compilation);
                for id in raw["composites"].as_array().expect("composites") {
                    let id = id.as_str().expect("a library id");
                    let library = id.rsplit_once(':').map_or(id, |(library, _)| library);
                    let archived = &build["libraries"][id]["archived"];
                    let archived = |set: &SmolStr| {
                        archived
                            .as_array()
                            .expect("archived source sets")
                            .iter()
                            .any(|a| a.as_str() == Some(set.as_str()))
                    };
                    let mut ours: Vec<SmolStr> =
                        library_source_sets(&structure(id), &platforms, Some(library));
                    ours.retain(archived);
                    ours.sort();
                    let theirs: Vec<SmolStr> = gradle[library]
                        .as_array()
                        .expect("source sets")
                        .iter()
                        .map(|s| SmolStr::new(s.as_str().expect("a source set")))
                        .collect();
                    checked += 1;
                    if ours != theirs {
                        mismatches.push(format!(
                            "{} {} {library}: ours {ours:?}, Gradle {theirs:?}",
                            module["id"], compilation.name
                        ));
                    }
                }
            }
        }
        assert!(checked > 0);
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    /// Decompose, a Kotlin Multiplatform library with Android, JVM, js,
    /// wasm and native targets and intermediate source sets such as
    /// `nonWebMain` and `nonAndroidMain`.
    #[test]
    fn a_recorded_build_sees_what_its_gradle_build_transforms() {
        matches_gradle(include_str!("../tests/fixtures/kmp/decompose.json"));
    }

    /// Haze, a Compose Multiplatform library whose source sets include
    /// `skikoMain` and `webMain`, and whose sample adds a `kameraMain`.
    #[test]
    fn a_compose_build_sees_what_its_gradle_build_transforms() {
        matches_gradle(include_str!("../tests/fixtures/kmp/haze.json"));
    }
}
