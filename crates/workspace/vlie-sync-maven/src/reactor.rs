// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Maven reactor as its POM files name it, read before any Maven run.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;

use super::ant::xml_child_text;
use vlie_sync_inputs::hashes::BuildDiscoverySource;

/// The `<module>` entries of a POM's `project` element, those of every
/// profile included.
pub fn listed_modules(project: roxmltree::Node) -> Vec<String> {
    let own = project.children().filter(|n| n.has_tag_name("modules"));
    let profiled = project
        .children()
        .filter(|n| n.has_tag_name("profiles"))
        .flat_map(|ps| ps.children())
        .filter(|n| n.has_tag_name("profile"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("modules"));

    let mut values = Vec::new();
    for block in own.chain(profiled) {
        for module in block.children().filter(|n| n.has_tag_name("module")) {
            let Some(name) = module.text().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if !values.iter().any(|seen| seen == name) {
                values.push(name.to_string());
            }
        }
    }
    values
}

/// A module of the reactor as its POMs name it, before any Maven run.
pub struct PomModule {
    pub dir: PathBuf,
    /// The directory relative to the reactor root, as the model spells a
    /// module's path.
    pub path: String,
    pub pom: PathBuf,
    /// Whether its packaging is `pom`, so it compiles nothing.
    pub aggregator: bool,
}

/// The reactor at `root`, which must be canonical: the root and every
/// module under it that its POMs list, transitively.
pub fn reactor_poms(root: &Path, source: &dyn BuildDiscoverySource) -> Vec<PomModule> {
    let mut pending = vec![root.join("pom.xml")];
    let mut seen = FxHashSet::default();
    let mut modules = Vec::new();
    while let Some(pom) = pending.pop() {
        let pom = source.resolved(&pom);
        if !seen.insert(pom.clone()) {
            continue;
        }
        let Some(dir) = pom.parent() else {
            continue;
        };
        let Ok(relative) = dir.strip_prefix(root) else {
            continue;
        };
        let path = relative
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/");
        let text = source
            .read_bytes(&pom)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or_default();
        let doc = vlie_sync_inputs::hashes::references::parse_project_xml(&text);
        let project = doc.as_ref().map(roxmltree::Document::root_element);
        for name in project.map(listed_modules).unwrap_or_default() {
            let entry = dir.join(name);
            pending.push(if source.is_file(&entry) {
                entry
            } else {
                entry.join("pom.xml")
            });
        }
        modules.push(PomModule {
            dir: dir.to_path_buf(),
            path: if path.is_empty() { ".".into() } else { path },
            aggregator: project
                .and_then(|project| xml_child_text(project, "packaging"))
                .is_some_and(|packaging| packaging == "pom"),
            pom,
        });
    }
    modules
}
