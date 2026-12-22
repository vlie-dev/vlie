// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin Multiplatform composite metadata archives.
//!
//! A multiplatform library publishes the metadata of its shared source sets
//! in one archive, its root module's `metadataApiElements` artifact. The
//! archive holds one klib component per source set, under
//! `<sourceSet>/default/`, and `META-INF/kotlin-project-structure-metadata.json`,
//! which lists each source set's `dependsOn` edges and the source sets each
//! published platform variant is compiled from.
//!
//! A consumer's metadata compilation reads only the source sets compiled for
//! every platform it targets. [`ProjectStructure::visible_source_sets`]
//! computes them as the Kotlin Gradle plugin's `SourceSetVisibilityProvider`
//! does: for each platform compilation that compiles the consumer source set,
//! the source sets of the variants the compilation resolved the library to,
//! intersected across those compilations.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use crate::jar::JarReadError;

/// The archive entry a composite metadata archive describes itself in.
pub const PROJECT_STRUCTURE_ENTRY: &str = "META-INF/kotlin-project-structure-metadata.json";

/// The suffix Gradle gives the published copy of a variant, which the
/// structure metadata names without it.
const PUBLISHED_SUFFIX: &str = "-published";

/// What a composite metadata archive's structure metadata declares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectStructure {
    /// The source sets each published variant is compiled from, by variant
    /// name.
    variants: BTreeMap<SmolStr, BTreeSet<SmolStr>>,
    /// Each source set's direct `dependsOn` edges, in declaration order.
    source_sets: Vec<(SmolStr, Vec<SmolStr>)>,
}

/// Why an archive's structure metadata can't be read.
#[derive(Debug, thiserror::Error)]
pub enum ProjectStructureError {
    /// The entry is not the JSON document the Kotlin Gradle plugin writes.
    #[error("malformed Kotlin project structure metadata")]
    Malformed(#[source] serde_json::Error),
}

#[derive(serde::Deserialize)]
struct RawDocument {
    #[serde(rename = "projectStructure")]
    project_structure: RawStructure,
}

#[derive(serde::Deserialize)]
struct RawStructure {
    #[serde(default)]
    variants: Vec<RawVariant>,
    #[serde(default, rename = "sourceSets")]
    source_sets: Vec<RawSourceSet>,
}

#[derive(serde::Deserialize)]
struct RawVariant {
    name: SmolStr,
    #[serde(default, rename = "sourceSet")]
    source_sets: Vec<SmolStr>,
}

#[derive(serde::Deserialize)]
struct RawSourceSet {
    name: SmolStr,
    #[serde(default, rename = "dependsOn")]
    depends_on: Vec<SmolStr>,
}

impl ProjectStructure {
    /// Parse the structure metadata document `bytes`.
    pub fn parse(bytes: &[u8]) -> Result<Self, ProjectStructureError> {
        let raw: RawDocument =
            serde_json::from_slice(bytes).map_err(ProjectStructureError::Malformed)?;
        let raw = raw.project_structure;
        let mut variants: BTreeMap<SmolStr, BTreeSet<SmolStr>> = BTreeMap::new();
        for variant in raw.variants {
            variants
                .entry(variant.name)
                .or_default()
                .extend(variant.source_sets);
        }
        Ok(Self {
            variants,
            source_sets: raw
                .source_sets
                .into_iter()
                .map(|s| (s.name, s.depends_on))
                .collect(),
        })
    }

    /// The structure metadata of the archive, or `None` when it has none
    /// and so is no composite metadata archive.
    pub fn read<R: Read + Seek>(
        archive: &mut zip::ZipArchive<R>,
    ) -> Result<Option<Self>, JarReadError> {
        let Ok(entry) = archive.by_name(PROJECT_STRUCTURE_ENTRY) else {
            return Ok(None);
        };
        let bytes = crate::jar::read_metadata(entry, 16 << 20)?;
        Self::parse(&bytes)
            .map(Some)
            .map_err(|e| JarReadError::ParseFailed(e.to_string()))
    }

    /// The structure metadata of the archive at `path`, or `None` when the
    /// archive can't be opened or isn't a composite metadata archive.
    pub fn of_archive(path: &std::path::Path) -> Option<Self> {
        if path.is_dir() {
            return None;
        }
        let mut archive = crate::jar::open_archive(path).ok()?;
        Self::read(&mut archive).ok().flatten()
    }

    /// The source sets a consumer source set sees, most specific first.
    ///
    /// `platforms` holds, for each platform compilation that compiles the
    /// consumer source set, the names of the variants that compilation
    /// resolved the library to, or `None` when the project model records
    /// none for it. Gradle names a published variant `<name>-published`,
    /// which the structure metadata lists as `<name>`.
    ///
    /// With every platform recorded, this is the Kotlin Gradle plugin's
    /// rule: a library no platform compilation resolves contributes nothing,
    /// and the result is the intersection, over the platform compilations,
    /// of the source sets of the variants each resolved; a compilation whose
    /// variants the structure metadata doesn't list is left out of the
    /// intersection. When no platform compilation is known or one is
    /// unrecorded, the consumer sees the source sets every published variant
    /// includes, which every consumer sees whatever platforms it targets.
    pub fn visible_source_sets<S: AsRef<str>>(&self, platforms: &[Option<&[S]>]) -> Vec<SmolStr> {
        let visible = if platforms.is_empty() || platforms.iter().any(Option::is_none) {
            self.common_source_sets()
        } else {
            self.resolved_source_sets(platforms.iter().flatten())
        };
        self.most_specific_first(&visible)
    }

    /// The source sets every published variant includes.
    fn common_source_sets(&self) -> BTreeSet<SmolStr> {
        let mut variants = self.variants.values();
        let Some(first) = variants.next() else {
            return BTreeSet::new();
        };
        variants.fold(first.clone(), |acc, sets| {
            acc.intersection(sets).cloned().collect()
        })
    }

    /// The source sets seen through platform compilations that resolved
    /// the library to the variants in `platforms`.
    fn resolved_source_sets<'a, S: AsRef<str> + 'a>(
        &self,
        platforms: impl Iterator<Item = &'a &'a [S]>,
    ) -> BTreeSet<SmolStr> {
        let mut visible: Option<BTreeSet<SmolStr>> = None;
        for variants in platforms {
            if variants.is_empty() {
                // The platform compilation doesn't resolve the library, so a
                // source set shared with it can use none of the library.
                return BTreeSet::new();
            }
            let sets: BTreeSet<SmolStr> = variants
                .iter()
                .filter_map(|v| {
                    let name = v.as_ref();
                    self.variants
                        .get(name.strip_suffix(PUBLISHED_SUFFIX).unwrap_or(name))
                })
                .flatten()
                .cloned()
                .collect();
            if sets.is_empty() {
                continue;
            }
            visible = Some(match visible {
                Some(acc) => acc.intersection(&sets).cloned().collect(),
                None => sets,
            });
        }
        visible.unwrap_or_default()
    }

    /// `visible` ordered so that a source set comes before every source set
    /// it depends on, as the Kotlin Gradle plugin orders a consumer's
    /// libraries so that an `actual` comes before its `expect`. Source sets
    /// the `dependsOn` relation doesn't order keep their declaration order.
    pub(crate) fn most_specific_first(&self, visible: &BTreeSet<SmolStr>) -> Vec<SmolStr> {
        let edges: FxHashMap<&str, &[SmolStr]> = self
            .source_sets
            .iter()
            .map(|(name, parents)| (name.as_str(), parents.as_slice()))
            .collect();
        let declared: FxHashSet<&str> = edges.keys().copied().collect();
        let roots = self
            .source_sets
            .iter()
            .map(|(name, _)| name)
            .filter(|name| visible.contains(*name))
            .chain(
                visible
                    .iter()
                    .filter(|name| !declared.contains(name.as_str())),
            );
        let mut visited: FxHashSet<&str> = FxHashSet::default();
        let mut order = Vec::with_capacity(visible.len());
        for root in roots {
            if !visited.insert(root.as_str()) {
                continue;
            }
            // Depth-first post-order over `dependsOn`, on an explicit stack
            // because the archive, not Vlie, decides how deep the relation is.
            let mut stack: Vec<(&SmolStr, usize)> = vec![(root, 0)];
            while let Some(top) = stack.last_mut() {
                let node = top.0;
                let parents = edges.get(node.as_str()).copied().unwrap_or_default();
                if let Some(parent) = parents.get(top.1) {
                    top.1 += 1;
                    if visited.insert(parent.as_str()) {
                        stack.push((parent, 0));
                    }
                } else {
                    stack.pop();
                    if visible.contains(node) {
                        order.push(node.clone());
                    }
                }
            }
        }
        order.reverse();
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The structure metadata of `fixtures/kmplib-metadata-1.0.jar`, as the
    /// Kotlin Gradle plugin 2.4.20 wrote it for a library whose `webMain`
    /// (js, wasmJs) depends on `nonJvmMain`, which depends on `commonMain`.
    const KMPLIB: &str = r#"{"projectStructure":{"formatVersion":"0.3.3","isPublishedAsRoot":"true",
        "variants":[
          {"name":"jsApiElements","sourceSet":["webMain","commonMain","nonJvmMain"]},
          {"name":"jsRuntimeElements","sourceSet":["webMain","commonMain","nonJvmMain"]},
          {"name":"jvmApiElements","sourceSet":["commonMain"]},
          {"name":"jvmRuntimeElements","sourceSet":["commonMain"]},
          {"name":"wasmJsApiElements","sourceSet":["webMain","commonMain","nonJvmMain"]},
          {"name":"wasmJsRuntimeElements","sourceSet":["webMain","commonMain","nonJvmMain"]}],
        "sourceSets":[
          {"name":"commonMain","dependsOn":[],"moduleDependency":["org.jetbrains.kotlin:kotlin-stdlib"],"binaryLayout":"klib"},
          {"name":"nonJvmMain","dependsOn":["commonMain"],"moduleDependency":[],"binaryLayout":"klib"},
          {"name":"webMain","dependsOn":["commonMain","nonJvmMain"],"moduleDependency":[],"binaryLayout":"klib"}]}}"#;

    fn kmplib() -> ProjectStructure {
        ProjectStructure::parse(KMPLIB.as_bytes()).unwrap()
    }

    fn names(sets: &[SmolStr]) -> Vec<&str> {
        sets.iter().map(SmolStr::as_str).collect()
    }

    const JVM: &[&str] = &["jvmApiElements-published"];
    const JS: &[&str] = &["jsApiElements-published"];
    const WASM: &[&str] = &["wasmJsApiElements-published"];

    /// Gradle 9.9.3 with the Kotlin Gradle plugin 2.4.20 gave a consumer
    /// targeting jvm, js and wasmJs these transformed libraries of the
    /// library: `compileCommonMainKotlinMetadata` and
    /// `compileJvmAndJsMainKotlinMetadata` read `commonMain`, and
    /// `compileWebMainKotlinMetadata` read `webMain`, `nonJvmMain` and
    /// `commonMain`, in that order.
    /// The variants each platform compilation of a consumer resolved.
    type Platforms<'a> = &'a [Option<&'a [&'a str]>];

    #[test]
    fn a_consumer_sees_the_source_sets_gradle_transforms_for_it() {
        let structure = kmplib();
        let cases: [(&str, Platforms<'_>, &[&str]); 3] = [
            (
                "commonMain",
                &[Some(JVM), Some(JS), Some(WASM)],
                &["commonMain"],
            ),
            ("jvmAndJsMain", &[Some(JVM), Some(JS)], &["commonMain"]),
            (
                "webMain",
                &[Some(JS), Some(WASM)],
                &["webMain", "nonJvmMain", "commonMain"],
            ),
        ];
        for (consumer, platforms, expected) in cases {
            assert_eq!(
                names(&structure.visible_source_sets(platforms)),
                expected,
                "consumer: {consumer}"
            );
        }
    }

    #[test]
    fn a_platform_that_does_not_resolve_the_library_hides_all_of_it() {
        let none: &[&str] = &[];
        assert!(
            kmplib()
                .visible_source_sets(&[Some(JS), Some(none)])
                .is_empty()
        );
    }

    /// A platform resolving the library to variants the structure metadata
    /// doesn't list, such as a test-fixtures variant, is left out of the
    /// intersection rather than emptying it.
    #[test]
    fn an_unlisted_variant_does_not_narrow_the_intersection() {
        let fixtures: &[&str] = &["jvmTestFixturesApiElements-published"];
        assert_eq!(
            names(&kmplib().visible_source_sets(&[Some(JS), Some(fixtures)])),
            ["webMain", "nonJvmMain", "commonMain"]
        );
    }

    #[test]
    fn variants_of_one_platform_are_joined() {
        let both: &[&str] = &["jvmApiElements", "jsApiElements"];
        assert_eq!(
            names(&kmplib().visible_source_sets(&[Some(both)])),
            ["webMain", "nonJvmMain", "commonMain"]
        );
    }

    #[test]
    fn without_recorded_variants_a_consumer_sees_what_every_variant_includes() {
        let structure = kmplib();
        let none: &[Option<&[&str]>] = &[];
        assert_eq!(names(&structure.visible_source_sets(none)), ["commonMain"]);
        assert_eq!(
            names(&structure.visible_source_sets(&[Some(JS), None])),
            ["commonMain"]
        );
    }

    /// The order puts a source set before those it depends on, whatever
    /// order the document lists them in.
    #[test]
    fn source_sets_are_ordered_most_specific_first() {
        let structure = ProjectStructure::parse(
            br#"{"projectStructure":{"variants":[{"name":"a","sourceSet":["commonMain","nativeMain","linuxMain","appleMain"]}],
                "sourceSets":[{"name":"commonMain","dependsOn":[]},{"name":"nativeMain","dependsOn":["commonMain"]},
                {"name":"linuxMain","dependsOn":["nativeMain"]},{"name":"appleMain","dependsOn":["nativeMain"]}]}}"#,
        )
        .unwrap();
        let order = structure.visible_source_sets(&[Some(&["a"][..])]);
        let at = |name: &str| order.iter().position(|s| s == name).unwrap();
        assert!(at("linuxMain") < at("nativeMain"), "{order:?}");
        assert!(at("appleMain") < at("nativeMain"), "{order:?}");
        assert!(at("nativeMain") < at("commonMain"), "{order:?}");
    }

    /// A `dependsOn` cycle, which no Gradle build publishes, still yields
    /// each visible source set once.
    #[test]
    fn a_depends_on_cycle_terminates() {
        let structure = ProjectStructure::parse(
            br#"{"projectStructure":{"variants":[{"name":"a","sourceSet":["x","y"]}],
                "sourceSets":[{"name":"x","dependsOn":["y"]},{"name":"y","dependsOn":["x"]}]}}"#,
        )
        .unwrap();
        let mut order = structure.visible_source_sets(&[Some(&["a"][..])]);
        order.sort();
        assert_eq!(names(&order), ["x", "y"]);
    }

    #[test]
    fn a_malformed_document_is_rejected() {
        assert!(matches!(
            ProjectStructure::parse(br#"{"projectStructure":{"variants":7}}"#),
            Err(ProjectStructureError::Malformed(_))
        ));
    }
}
