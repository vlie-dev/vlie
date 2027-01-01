// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Maven reactor as its POM files name it, read before any Maven run.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;

use super::ant::xml_child_text;

/// The `<module>` entries of a POM's `project` element, those of every
/// profile included.
fn listed_modules(project: roxmltree::Node) -> Vec<String> {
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
pub(super) struct PomModule {
    pub(super) dir: PathBuf,
    /// The directory relative to the reactor root, as the model spells a
    /// module's path.
    pub(super) path: String,
    pub(super) pom: PathBuf,
    /// Whether its packaging is `pom`, so it compiles nothing.
    pub(super) aggregator: bool,
}

/// The reactor at `root`, which must be canonical: the root and every
/// module under it that its POMs list, transitively.
pub(super) fn reactor_poms(root: &Path) -> Vec<PomModule> {
    let mut pending = vec![root.join("pom.xml")];
    let mut seen = FxHashSet::default();
    let mut modules = Vec::new();
    while let Some(pom) = pending.pop() {
        let pom = vlie_sync_inputs::build_inputs::resolved(&pom);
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
        let text = std::fs::read_to_string(&pom).unwrap_or_default();
        let doc = roxmltree::Document::parse(&text).ok();
        let project = doc.as_ref().map(roxmltree::Document::root_element);
        for name in project.map(listed_modules).unwrap_or_default() {
            let entry = dir.join(name);
            pending.push(if entry.is_file() {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(xml: &str) -> Vec<String> {
        listed_modules(roxmltree::Document::parse(xml).unwrap().root_element())
    }

    /// pmd's root POM declares a `<profile>` of two modules before its own
    /// list of forty-one; both are indexed, the project's own first.
    #[test]
    fn listed_modules_reads_the_project_list_ahead_of_profiles_and_deduplicates() {
        assert_eq!(
            listed(
                "<project><profiles><profile><id>fast</id><modules>\
                 <module>cli</module><module>core</module></modules></profile></profiles>\
                 <modules><module>core</module><module>java</module></modules></project>"
            ),
            ["core", "java", "cli"]
        );
    }

    #[test]
    fn listed_modules_is_empty_for_a_single_module_pom() {
        assert!(listed("<project></project>").is_empty());
    }

    #[test]
    fn reactor_poms_is_the_root_alone_when_its_pom_is_missing() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let paths: Vec<String> = reactor_poms(&root).into_iter().map(|m| m.path).collect();
        assert_eq!(paths, ["."]);
    }

    #[test]
    fn reactor_poms_follows_nested_aggregators_and_pom_file_entries() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().canonicalize().unwrap().join("root");
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "pom.xml",
            "<project><packaging>pom</packaging><modules>\
             <module>group</module><module>../outside</module></modules></project>",
        );
        write(
            "group/pom.xml",
            "<project><packaging>pom</packaging><modules>\
             <module>leaf/other-pom.xml</module><module>..</module></modules></project>",
        );
        write("group/leaf/other-pom.xml", "<project/>");
        write("../outside/pom.xml", "<project/>");
        let mut modules: Vec<(String, bool)> = reactor_poms(&root)
            .into_iter()
            .map(|m| (m.path, m.aggregator))
            .collect();
        modules.sort();
        assert_eq!(
            modules,
            [
                (".".to_string(), true),
                ("group".to_string(), true),
                ("group/leaf".to_string(), false),
            ]
        );
    }
}
