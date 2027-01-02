// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the POMs of a nested Maven build declare: each module's
//! dependencies, with those of the local parents it inherits.

use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use vlie_sync_inputs::hashes::{BuildDiscoverySource, element_text};

/// One `<dependency>` as a POM declares it.
#[derive(Clone, Debug)]
pub struct DeclaredDependency {
    /// Group ID of the dependency, when supplied.
    pub group: Option<String>,
    /// Artifact ID of the dependency.
    pub artifact: String,
    /// Declared version, when supplied.
    pub version: Option<String>,
    /// Maven scope of the dependency.
    pub scope: String,
    /// Whether the dependency is optional.
    pub optional: bool,
    /// Excluded transitive group and artifact coordinates.
    pub exclusions: Vec<(String, String)>,
}

impl DeclaredDependency {
    pub(super) fn coord_string(&self) -> String {
        match (self.group.as_deref(), self.version.as_deref()) {
            (Some(g), Some(v)) => format!("{g}:{}:{v}", self.artifact),
            (Some(g), None) => format!("{g}:{}", self.artifact),
            (None, Some(v)) => format!("{}:{v}", self.artifact),
            (None, None) => self.artifact.clone(),
        }
    }
}

/// The group of the project in `doc`, its own or its parent's.
pub(super) fn pom_group(doc: &roxmltree::Document) -> Option<String> {
    child_text(doc.root_element(), "groupId")
        .or_else(|| child_text(parent_element(doc)?, "groupId"))
}

/// The trimmed text of the first child of `node` named `name`, or `None`
/// where it has none. A comment in the text is no part of it.
pub(super) fn child_text(node: roxmltree::Node, name: &str) -> Option<String> {
    element_text(node.children().find(|n| n.has_tag_name(name))?)
}

fn dependency_group(spelled: String, own: Option<&str>) -> Option<String> {
    match spelled.as_str() {
        "${project.groupId}" | "${pom.groupId}" | "${groupId}" => own.map(str::to_string),
        s if s.contains("${") => None,
        _ => Some(spelled),
    }
}

/// Cache of raw POM file contents read from disk so shared parent POMs in a
/// nested reactor are read at most once across all child modules.
pub struct PomReadCache<'a> {
    source: &'a dyn BuildDiscoverySource,
    files: FxHashMap<PathBuf, Option<String>>,
}

impl<'a> PomReadCache<'a> {
    /// Retain the regular file contents observed during one nested wiring.
    pub fn new(source: &'a dyn BuildDiscoverySource) -> Self {
        Self {
            source,
            files: FxHashMap::default(),
        }
    }

    fn read(&mut self, canonical_file: &Path) -> Option<&str> {
        self.files
            .entry(canonical_file.to_path_buf())
            .or_insert_with(|| self.source.read_text(canonical_file))
            .as_deref()
    }
}

/// The POM of the module in `module_dir` and each local one it inherits, the
/// nearest first, as far as they lie in `nested_dir` and parse.
///
/// Maven takes the POM at `relativePath` for the parent only when it has the
/// coordinates `<parent>` names, and looks for none on disk where
/// `relativePath` is empty. The parent then comes from a repository, so what
/// a POM beside the module declares isn't inherited.
pub fn inherited_poms_cached(
    module_dir: &Path,
    nested_dir: &Path,
    cache: &mut PomReadCache<'_>,
) -> Vec<String> {
    let mut poms = Vec::new();
    let mut seen: FxHashSet<PathBuf> = FxHashSet::default();
    let Ok(nested_dir) = cache.source.canonicalize(nested_dir) else {
        return poms;
    };
    let mut next = Some((module_dir.join("pom.xml"), None));
    while let Some((file, named)) = next.take() {
        let Ok(file) = cache.source.canonicalize(&file) else {
            break;
        };
        if !file.starts_with(&nested_dir) || !seen.insert(file.clone()) {
            break;
        }
        let Some(xml) = cache.read(&file).map(str::to_owned) else {
            break;
        };
        {
            let Some(doc) = vlie_sync_inputs::hashes::references::parse_project_xml(&xml) else {
                break;
            };
            let own = PomCoordinates::of_project(&doc);
            if named.is_some_and(|named: PomCoordinates| !named.may_name(&own)) {
                break;
            }
            if let Some(parent) = parent_element(&doc)
                && let Some(path) = parent_path(parent)
                && let Some(dir) = file.parent()
            {
                let path = dir.join(path);
                let path = if cache.source.is_directory(&path) {
                    path.join("pom.xml")
                } else {
                    path
                };
                next = Some((path, Some(PomCoordinates::of(parent))));
            }
        }
        poms.push(xml);
    }
    poms
}

fn parent_element<'a, 'input>(
    doc: &'a roxmltree::Document<'input>,
) -> Option<roxmltree::Node<'a, 'input>> {
    doc.root_element()
        .children()
        .find(|n| n.has_tag_name("parent"))
}

/// Where `<parent>` says its POM is, or `None` for an empty `relativePath`.
fn parent_path(parent: roxmltree::Node) -> Option<String> {
    let declares_path = parent.children().any(|n| n.has_tag_name("relativePath"));
    if !declares_path {
        return Some("../pom.xml".into());
    }
    child_text(parent, "relativePath")
}

/// The coordinates a POM states, each `None` where it states none, spells it
/// with a property or gives a range of versions.
struct PomCoordinates {
    group: Option<String>,
    artifact: Option<String>,
    version: Option<String>,
}

impl PomCoordinates {
    fn of(node: roxmltree::Node) -> Self {
        let stated = |name: &str| child_text(node, name).filter(|t| !t.contains("${"));
        Self {
            group: stated("groupId"),
            artifact: stated("artifactId"),
            version: stated("version").filter(|v| !v.starts_with(['[', '('])),
        }
    }

    /// The coordinates of the project in `doc`, which takes its group and
    /// version from its parent where it states none.
    fn of_project(doc: &roxmltree::Document) -> Self {
        let own = Self::of(doc.root_element());
        let Some(parent) = parent_element(doc).map(Self::of) else {
            return own;
        };
        let states = |name: &str| {
            let mut children = doc.root_element().children();
            children.any(|n| n.has_tag_name(name))
        };
        Self {
            group: if states("groupId") {
                own.group
            } else {
                parent.group
            },
            version: if states("version") {
                own.version
            } else {
                parent.version
            },
            ..own
        }
    }

    /// Whether a `<parent>` with these coordinates can name `project`: no
    /// coordinate both know differs.
    fn may_name(&self, project: &Self) -> bool {
        [
            (&self.group, &project.group),
            (&self.artifact, &project.artifact),
            (&self.version, &project.version),
        ]
        .iter()
        .all(|pair| match pair {
            (Some(named), Some(own)) => named == own,
            _ => true,
        })
    }
}

/// The dependencies of the module whose POM and inherited POMs are `docs`,
/// the nearest first. A POM that declares a dependency its parent declares
/// too replaces the parent's, so the module can narrow its scope.
pub fn declared_dependencies(docs: &[roxmltree::Document]) -> Vec<DeclaredDependency> {
    let Some(own) = docs.first() else {
        return Vec::new();
    };
    let own_group = pom_group(own);
    let mut declared = Vec::new();
    let dependencies = docs.iter().enumerate().flat_map(|(level, doc)| {
        doc.root_element()
            .children()
            .filter(|n| n.has_tag_name("dependencies"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("dependency"))
            .map(move |dep| (level, dep))
    });
    // The POM that declared each dependency first, by what Maven tells
    // dependencies apart by: group, artifact, type and classifier.
    let mut declared_at: FxHashMap<[String; 4], usize> = FxHashMap::default();
    for (level, dep) in dependencies {
        let (Some(raw_group), Some(artifact)) =
            (child_text(dep, "groupId"), child_text(dep, "artifactId"))
        else {
            continue;
        };
        let scope = child_text(dep, "scope").unwrap_or_else(|| "compile".to_string());
        if scope == "import" {
            continue;
        }
        let group = dependency_group(raw_group.clone(), own_group.as_deref());
        let key = [
            group.clone().unwrap_or(raw_group),
            artifact.clone(),
            child_text(dep, "type").unwrap_or_else(|| "jar".into()),
            child_text(dep, "classifier").unwrap_or_default(),
        ];
        if *declared_at.entry(key).or_insert(level) != level {
            continue;
        }
        let version = child_text(dep, "version").filter(|v| !v.contains("${"));
        let optional = child_text(dep, "optional").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let exclusions = dep
            .children()
            .filter(|n| n.has_tag_name("exclusions"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("exclusion"))
            .filter_map(|ex| {
                let eg = child_text(ex, "groupId")?;
                let ea = child_text(ex, "artifactId")?;
                Some((eg, ea))
            })
            .collect();
        declared.push(DeclaredDependency {
            group,
            artifact,
            version,
            scope,
            optional,
            exclusions,
        });
    }
    declared
}
