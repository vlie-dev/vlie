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
//! A consumer's metadata compilation reads source sets selected by its
//! platform resolutions and its plugin's visibility rule. [`ProjectStructure::visible_source_sets_for`]
//! computes them as the Kotlin Gradle plugin's `SourceSetVisibilityProvider`
//! does: for each platform compilation that compiles the consumer source set,
//! the source sets of the variants the compilation resolved the library to,
//! intersected across those compilations.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek};

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::KmpMetadataVisibility;

use crate::jar::JarReadError;

/// The archive entry a composite metadata archive describes itself in.
pub const PROJECT_STRUCTURE_ENTRY: &str = "META-INF/kotlin-project-structure-metadata.json";

/// The suffix Gradle gives the published copy of a variant, which the
/// structure metadata names without it.
const PUBLISHED_SUFFIX: &str = "-published";

/// The usages the Kotlin Gradle plugin appends to a target's name to name
/// the variant it publishes for that usage.
const VARIANT_USAGES: [&str; 3] = ["ApiElements", "RuntimeElements", "SourcesElements"];

/// The target name variant `name` is published for, as in `jvm` for
/// `jvmApiElements`: the name without the `-published` suffix and the
/// usage. A name with no usage suffix is its own target name.
fn variant_target(name: &str) -> &str {
    let name = name.strip_suffix(PUBLISHED_SUFFIX).unwrap_or(name);
    VARIANT_USAGES
        .iter()
        .find_map(|usage| name.strip_suffix(usage))
        .unwrap_or(name)
}

/// How a platform compilation resolved a composite metadata library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformResolution<'a, S> {
    /// The project model recorded no variant table for this platform
    /// compilation (for example, its classpath couldn't be resolved); leave
    /// it out of the intersection.
    Unrecorded,
    /// The platform compilation resolved the library to these published
    /// Gradle variants (empty when the platform did not resolve the library
    /// at all, which hides the library from any shared source set).
    Variants(&'a [S]),
    /// The platform compilation resolved a concrete artifact of the library
    /// (such as a plain Java POM JAR on JVM) whose Gradle variant carried no
    /// Kotlin platform attribute; it contributes the source sets every
    /// standalone variant of the library includes.
    ConcreteArtifact,
}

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
        let entry = match archive.by_name(PROJECT_STRUCTURE_ENTRY) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::FileNotFound) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let bytes = crate::jar::read_entry(entry, 16 << 20)?;
        Self::parse(&bytes)
            .map(Some)
            .map_err(|e| JarReadError::ParseFailed(e.to_string()))
    }

    /// The source sets a consumer source set sees, most specific first.
    ///
    /// `platforms` holds, for each platform compilation that compiles the
    /// consumer source set, the names of the variants that compilation
    /// resolved the library to, or `None` when the project model records
    /// none for it. Gradle names a published variant `<name>-published`,
    /// which the structure metadata lists as `<name>`.
    ///
    /// Over the recorded platform compilations, this is the Kotlin Gradle
    /// plugin's selected rule: an empty variant list hides the library under
    /// `AllPlatforms` or is omitted under `ResolvedPlatforms`. The result is
    /// the intersection of the source sets of the variants each resolving
    /// compilation selected; a compilation whose variants the structure
    /// metadata doesn't list is left out of the intersection. An unrecorded
    /// platform compilation (`PlatformResolution::Unrecorded`), such as one
    /// whose classpath the build couldn't resolve, is left out too. A platform
    /// resolving a concrete non-KMP artifact (`PlatformResolution::ConcreteArtifact`)
    /// contributes the common source sets. When no platform compilation is
    /// recorded, the consumer sees the source sets every platform variant
    /// includes, leaving out feature variants that a consumer never resolves
    /// alone.
    pub fn visible_source_sets_for<S: AsRef<str>>(
        &self,
        platforms: &[PlatformResolution<'_, S>],
        visibility: KmpMetadataVisibility,
    ) -> Vec<SmolStr> {
        let mut recorded = platforms
            .iter()
            .filter(|p| !matches!(p, PlatformResolution::Unrecorded))
            .peekable();
        let visible = if recorded.peek().is_none() {
            self.common_source_sets()
        } else {
            self.resolved_source_sets(recorded, visibility)
        };
        self.most_specific_first(&visible)
    }

    /// The source sets every platform variant includes: the intersection
    /// over the published variants that a consumer resolves on its own.
    ///
    /// A variant that publishes a feature of another variant's target under
    /// a capability of its own, such as kotlin-test's `jvmJUnitApiElements`
    /// beside `jvmApiElements`, is resolved only beside that variant, so it
    /// adds to what a consumer sees and narrows nothing; it is left out. The
    /// structure metadata doesn't name capabilities, so such a variant is
    /// recognized as the Kotlin Gradle plugin names it: its target name
    /// extends another variant's, and it holds fewer source sets.
    fn common_source_sets(&self) -> BTreeSet<SmolStr> {
        // A proper prefix sorts before every name that extends it. Keep
        // just those prefixes on the stack, including all their usages.
        let mut variants: Vec<_> = self
            .variants
            .iter()
            .map(|(name, sets)| (variant_target(name), sets))
            .collect();
        variants.sort_unstable_by_key(|&(target, _)| target);
        let mut bases: Vec<(&str, &BTreeSet<SmolStr>)> = Vec::new();
        let mut common: Option<BTreeSet<SmolStr>> = None;
        for (target, sets) in variants {
            while bases
                .last()
                .is_some_and(|(base, _)| !target.starts_with(*base))
            {
                bases.pop();
            }
            let feature = bases.iter().any(|(base, other)| {
                base.len() < target.len() && sets.len() < other.len() && sets.is_subset(other)
            });
            bases.push((target, sets));
            if !feature {
                if let Some(common) = &mut common {
                    common.retain(|name| sets.contains(name));
                    if common.is_empty() {
                        return BTreeSet::new();
                    }
                } else {
                    common = Some(sets.clone());
                }
            }
        }
        common.unwrap_or_default()
    }

    /// The source sets seen through platform compilations that resolved
    /// the library as described in `platforms`.
    fn resolved_source_sets<'a, S: AsRef<str> + 'a>(
        &self,
        platforms: impl Iterator<Item = &'a PlatformResolution<'a, S>>,
        visibility: KmpMetadataVisibility,
    ) -> BTreeSet<SmolStr> {
        let mut visible: Option<BTreeSet<SmolStr>> = None;
        let mut saw_concrete = false;
        for resolution in platforms {
            let sets: BTreeSet<SmolStr> = match resolution {
                PlatformResolution::Unrecorded => continue,
                PlatformResolution::Variants(variants) => {
                    if variants.is_empty() {
                        if visibility == KmpMetadataVisibility::AllPlatforms {
                            return BTreeSet::new();
                        }
                        continue;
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
                    sets
                }
                PlatformResolution::ConcreteArtifact => {
                    if saw_concrete {
                        continue;
                    }
                    saw_concrete = true;
                    let common = self.common_source_sets();
                    if common.is_empty() {
                        return BTreeSet::new();
                    }
                    common
                }
            };
            visible = Some(match visible {
                Some(acc) => acc.intersection(&sets).cloned().collect(),
                None => sets,
            });
        }
        visible.unwrap_or_default()
    }

    /// `visible` ordered so that a source set comes before every source set
    /// it depends on, as the Kotlin Gradle plugin orders a consumer's
    /// libraries so that an `actual` comes before its `expect`. The traversal
    /// starts from declared source sets in document order.
    pub(crate) fn most_specific_first(&self, visible: &BTreeSet<SmolStr>) -> Vec<SmolStr> {
        let edges: FxHashMap<&str, &[SmolStr]> = self
            .source_sets
            .iter()
            .map(|(name, parents)| (name.as_str(), parents.as_slice()))
            .collect();
        let roots = self
            .source_sets
            .iter()
            .map(|(name, _)| name)
            .filter(|name| visible.contains(*name))
            .chain(
                visible
                    .iter()
                    .filter(|name| !edges.contains_key(name.as_str())),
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


