// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven `dependency:tree` classpath recovery and repository XML helpers.

use std::fmt::Write as _;
use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};

use super::ant::is_classpath_artifact_type;
use super::pom::{MavenRepository, PomDependency, ReactorProject};

/// Full coordinate identity `(group, artifact, normalized_classifier, version)`
/// extracted from Maven resolution error diagnostics.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct FullCoordKey {
    pub(super) group: String,
    pub(super) artifact: String,
    pub(super) classifier: Option<String>,
    pub(super) kind: String,
    pub(super) version: String,
}

pub(super) fn artifact_extension(kind: &str) -> &str {
    match kind {
        "test-jar" | "bundle" | "maven-plugin" | "ejb" | "ejb-client" | "eclipse-plugin"
        | "osgi-bundle" | "hk2-jar" | "hpi" | "jpi" | "orbit" | "takari-jar" | "jar" => "jar",
        other => other,
    }
}

pub(super) fn normalized_classifier<'a>(
    kind: &str,
    classifier: Option<&'a str>,
) -> Option<&'a str> {
    classifier
        .filter(|c| !c.is_empty())
        .or_else(|| (kind == "test-jar").then_some("tests"))
}

pub(super) fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) fn collect_reactor_repositories(reactor: &[ReactorProject]) -> Vec<MavenRepository> {
    let merge_flag = |existing: Option<bool>, incoming: Option<bool>| match (existing, incoming) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), _) | (_, Some(false)) => Some(false),
        (None, None) => None,
    };
    let mut repos: Vec<MavenRepository> = Vec::new();
    let mut by_url: FxHashMap<&str, usize> = FxHashMap::default();
    for project in reactor {
        for repo in &project.repositories {
            if repo.url.is_empty() {
                continue;
            }
            if let Some(&idx) = by_url.get(repo.url.as_str()) {
                repos[idx].releases_enabled =
                    merge_flag(repos[idx].releases_enabled, repo.releases_enabled);
                repos[idx].snapshots_enabled =
                    merge_flag(repos[idx].snapshots_enabled, repo.snapshots_enabled);
                if repos[idx].id.is_empty() && !repo.id.is_empty() {
                    repos[idx].id = repo.id.clone();
                }
            } else {
                by_url.insert(repo.url.as_str(), repos.len());
                repos.push(repo.clone());
            }
        }
    }
    repos
}

pub(super) fn write_repositories_xml(xml: &mut String, repos: &[MavenRepository]) {
    if repos.is_empty() {
        return;
    }
    xml.push_str("<repositories>\n");
    for (i, repo) in repos.iter().enumerate() {
        let id = if repo.id.is_empty() {
            format!("repo-{i}")
        } else {
            xml_escape(&repo.id)
        };
        let _ = write!(
            xml,
            "  <repository><id>{id}</id><url>{}</url>",
            xml_escape(&repo.url)
        );
        if let Some(enabled) = repo.releases_enabled {
            let _ = write!(xml, "<releases><enabled>{enabled}</enabled></releases>");
        }
        if let Some(enabled) = repo.snapshots_enabled {
            let _ = write!(xml, "<snapshots><enabled>{enabled}</enabled></snapshots>");
        }
        xml.push_str("</repository>\n");
    }
    xml.push_str("</repositories>\n");
}

fn dependency_list_lines<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<(String, String)> {
    static LINE: std::sync::OnceLock<Option<regex_lite::Regex>> = std::sync::OnceLock::new();
    let Some(line) = LINE
        .get_or_init(|| {
            regex_lite::Regex::new(concat!(
                r"^[^:\s]+:[^:\s]+:([^:\s]+):(?:[^:\s]+:)?[^:\s]+:",
                r"(compile|provided|runtime|test|system):(.+)$",
            ))
            .ok()
        })
        .as_ref()
    else {
        return Vec::new();
    };
    lines
        .filter_map(|l| {
            let captures = line.captures(l.trim())?;
            if !is_classpath_artifact_type(&captures[1]) {
                return None;
            }
            let mut file = &captures[3];
            if let Some(at) = file.find(" -- ") {
                file = &file[..at];
            }
            let file = file.trim_end_matches(" (optional)").trim();
            Some((captures[2].to_string(), file.to_string()))
        })
        .collect()
}

pub(super) fn dependency_list(text: &str) -> Vec<(String, String)> {
    dependency_list_lines(text.lines())
}

/// One module's report from the model run, which writes `dependency:tree`
/// and then appends `dependency:list` to the same file. The tree needs no
/// resolution, so it is there for a module whose list is not.
pub(super) struct ModuleReport {
    pub(super) tree: Option<Vec<TreeArtifact>>,
    pub(super) list: Option<Vec<(String, String)>>,
}

/// Split a module's report into its tree and its list.
pub(super) fn module_report(text: &str) -> ModuleReport {
    let lines: Vec<&str> = text.lines().collect();
    // A tree starts at its root, `group:artifact:packaging:version`, the one
    // line of the report with no whitespace.
    let root = lines.iter().position(|l| {
        !l.is_empty()
            && !l.contains(char::is_whitespace)
            && (3..=4).contains(&l.matches(':').count())
    });
    let Some(root) = root else {
        return ModuleReport {
            tree: None,
            list: Some(dependency_list(text)),
        };
    };
    let end = lines[root..]
        .iter()
        .position(|l| l.trim().is_empty() || l.starts_with("The following"))
        .map_or(lines.len(), |at| root + at);
    let tree = tree_artifacts(&lines[root..end].join("\n"))
        .into_iter()
        .filter(|a| is_classpath_artifact_type(&a.kind))
        .collect();
    let list = lines[end..]
        .iter()
        .any(|l| l.starts_with("The following"))
        .then(|| dependency_list_lines(lines[end..].iter().copied()));
    ModuleReport {
        tree: Some(tree),
        list,
    }
}

/// The external dependencies a module's tree names, each at the exact version
/// and classifier the tree resolved and with its transitives excluded, so
/// resolving them fetches precisely the archives the tree lists.
pub(super) fn tree_dependencies(artifacts: &[TreeArtifact]) -> Vec<PomDependency> {
    artifacts
        .iter()
        .map(|a| PomDependency {
            group: a.group.clone(),
            artifact: a.artifact.clone(),
            version: a.version.clone(),
            kind: a.kind.clone(),
            classifier: a.classifier.clone(),
            scope: a.scope.clone(),
            optional: false,
            system_path: None,
            exclusions: vec![("*".to_string(), "*".to_string())],
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct TreeArtifact {
    pub(super) group: String,
    pub(super) artifact: String,
    pub(super) kind: String,
    pub(super) classifier: Option<String>,
    pub(super) version: String,
    pub(super) scope: String,
}

pub(super) fn tree_artifacts(text: &str) -> Vec<TreeArtifact> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let coordinates = line
                .trim_start_matches(['+', '-', '|', '\\', ' '])
                .split_whitespace()
                .next()?;
            let parts: Vec<&str> = coordinates.split(':').collect();
            let (classifier, version, scope) = match parts.as_slice() {
                [_, _, _, version, scope] => (None, *version, *scope),
                [_, _, _, classifier, version, scope] => {
                    (Some(classifier.to_string()), *version, *scope)
                }
                _ => return None,
            };
            Some(TreeArtifact {
                group: parts[0].to_string(),
                artifact: parts[1].to_string(),
                kind: parts[2].to_string(),
                classifier,
                version: version.to_string(),
                scope: scope.to_string(),
            })
        })
        .collect()
}

/// The versioned `<dependencyManagement>` entries a module's own effective
/// POM carries, each coordinate once. They pin the versions its transitive
/// dependencies resolve to, which differ from one module of a reactor to the
/// next.
pub(super) fn managed_dependencies_of(project: &ReactorProject) -> Vec<&PomDependency> {
    let mut out: Vec<&PomDependency> = Vec::new();
    let mut seen: FxHashSet<(&str, &str, &str, Option<&str>)> = FxHashSet::default();
    for dep in &project.managed_dependencies {
        if dep.version.is_empty() || dep.version.contains("${") {
            continue;
        }
        let key = (
            dep.group.as_str(),
            dep.artifact.as_str(),
            dep.kind.as_str(),
            dep.classifier.as_deref(),
        );
        if seen.insert(key) {
            out.push(dep);
        }
    }
    out
}

pub(super) fn write_dependency_xml(xml: &mut String, d: &PomDependency) {
    let _ = writeln!(
        xml,
        "  <dependency>\n    <groupId>{}</groupId>\
            \n    <artifactId>{}</artifactId>\n    <version>{}</version>",
        xml_escape(&d.group),
        xml_escape(&d.artifact),
        xml_escape(&d.version),
    );
    if d.kind != "jar" {
        let _ = writeln!(xml, "    <type>{}</type>", xml_escape(&d.kind));
    }
    if let Some(classifier) = &d.classifier {
        let _ = writeln!(
            xml,
            "    <classifier>{}</classifier>",
            xml_escape(classifier)
        );
    }
    if !d.exclusions.is_empty() {
        xml.push_str("    <exclusions>\n");
        for (eg, ea) in &d.exclusions {
            let _ = writeln!(
                xml,
                "      <exclusion><groupId>{}</groupId><artifactId>{}</artifactId></exclusion>",
                xml_escape(eg),
                xml_escape(ea),
            );
        }
        xml.push_str("    </exclusions>\n");
    }
    xml.push_str("  </dependency>\n");
}

pub(super) fn write_synthetic_root_pom(
    fallback_dir: &Path,
    child_count: usize,
    repos: &[MavenRepository],
) -> bool {
    let mut xml = String::from(
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n\
         <modelVersion>4.0.0</modelVersion>\n\
         <groupId>vlie.synthetic</groupId>\n\
         <artifactId>fallback-reactor</artifactId>\n\
         <version>0</version>\n\
         <packaging>pom</packaging>\n",
    );
    write_repositories_xml(&mut xml, repos);
    xml.push_str("<modules>\n");
    for j in 0..child_count {
        let _ = writeln!(xml, "  <module>m{j}</module>");
    }
    xml.push_str("</modules>\n</project>\n");
    std::fs::write(fallback_dir.join("pom.xml"), xml).is_ok()
}

pub(super) fn write_synthetic_child_pom(
    fallback_dir: &Path,
    j: usize,
    dep: &PomDependency,
    managed: &[&PomDependency],
) -> bool {
    let dir = fallback_dir.join(format!("m{j}"));
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let mut xml = format!(
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\n\
         <modelVersion>4.0.0</modelVersion>\n\
         <parent>\n\
           <groupId>vlie.synthetic</groupId>\n\
           <artifactId>fallback-reactor</artifactId>\n\
           <version>0</version>\n\
         </parent>\n\
         <artifactId>m{j}</artifactId>\n"
    );
    if !managed.is_empty() {
        xml.push_str("<dependencyManagement><dependencies>\n");
        for managed_dep in managed {
            write_dependency_xml(&mut xml, managed_dep);
        }
        xml.push_str("</dependencies></dependencyManagement>\n");
    }
    xml.push_str("<dependencies>\n");
    write_dependency_xml(&mut xml, dep);
    xml.push_str("</dependencies>\n</project>\n");
    std::fs::write(dir.join("pom.xml"), xml).is_ok()
}

/// Keep resolver diagnostics local to the synthetic child Maven identifies.
/// An unscoped message cannot reject a coordinate from another project.
pub(super) fn extract_unresolvable_full_coordinates(
    output: &str,
) -> FxHashMap<usize, FxHashSet<FullCoordKey>> {
    static PROJECT_RE: std::sync::OnceLock<Option<regex_lite::Regex>> = std::sync::OnceLock::new();
    static COORD_RE: std::sync::OnceLock<Option<regex_lite::Regex>> = std::sync::OnceLock::new();
    let mut bad = FxHashMap::default();
    let Some(project) = PROJECT_RE
        .get_or_init(|| {
            regex_lite::Regex::new(r"(?:vlie\.synthetic:m|on project m)([0-9]+)\b").ok()
        })
        .as_ref()
    else {
        return bad;
    };
    let Some(coord) = COORD_RE
        .get_or_init(|| {
            regex_lite::Regex::new(concat!(
                r"([A-Za-z0-9_.-]+):([A-Za-z0-9_.-]+):",
                r"(jar|test-jar|bundle|pom|war|zip|aar|ejb|ejb-client|maven-plugin|",
                r"hk2-jar|eclipse-plugin|osgi-bundle|hpi|jpi|orbit|takari-jar):",
                r"(?:([A-Za-z0-9_.-]+):)?([A-Za-z0-9_.+-]+)",
            ))
            .ok()
        })
        .as_ref()
    else {
        return bad;
    };
    let mut current = None;
    for line in output.lines() {
        let lower = line.trim_start().to_ascii_lowercase();
        if lower.starts_with("[info]") {
            current = None;
            continue;
        }
        if lower.contains("on project ") || lower.contains("for project ") {
            current = project.captures(line).and_then(|caps| caps[1].parse().ok());
        }
        let Some(child) = current else { continue };
        if lower.contains("was not found in")
            || lower.contains("could not be resolved")
            || lower.contains("could not find artifact")
            || lower.contains("failure to find")
            || lower.contains("could not resolve dependencies")
            || lower.contains("could not transfer artifact")
            || lower.contains("absent")
            || lower.contains("dependency:")
        {
            for caps in coord.captures_iter(line) {
                let group = &caps[1];
                if group == "vlie.synthetic" {
                    continue;
                }
                let artifact = &caps[2];
                let kind = &caps[3];
                let classifier = caps.get(4).map(|m| m.as_str());
                let version = &caps[5];
                bad.entry(child)
                    .or_insert_with(FxHashSet::default)
                    .insert(FullCoordKey {
                        kind: kind.to_string(),
                        group: group.to_string(),
                        artifact: artifact.to_string(),
                        classifier: normalized_classifier(kind, classifier).map(str::to_string),
                        version: version.to_string(),
                    });
            }
        }
    }
    bad
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::maven::pom::parse_reactor;

    #[test]
    fn a_dependency_list_gives_each_entry_its_scope_and_file() {
        let text = "\nThe following files have been resolved:\n\
             \x20  org.a:a:jar:1.0:compile:/m2/org/a/a/1.0/a-1.0.jar -- module org.a\n\
             \x20  org.b:b:jar:tests:2.0:test:/r/b/target/test-classes\n\
             \x20  org.c:c:jar:3.0:provided:/m2/c-3.0.jar (optional)\n\
             \x20  none\n";
        assert_eq!(
            dependency_list(text),
            [
                ("compile", "/m2/org/a/a/1.0/a-1.0.jar"),
                ("test", "/r/b/target/test-classes"),
                ("provided", "/m2/c-3.0.jar"),
            ]
            .map(|(s, f)| (s.to_string(), f.to_string()))
            .to_vec()
        );
    }

    #[test]
    fn a_dependency_list_leaves_out_a_pom_type_descriptor() {
        let text = "\nThe following files have been resolved:\n\
             \x20  com.kohlschutter.junixsocket:junixsocket-core:pom:2.11.1:test:\
             /m2/junixsocket-core/2.11.1/junixsocket-core-2.11.1.pom\n\
             \x20  com.kohlschutter.junixsocket:junixsocket-common:jar:2.11.1:test:\
             /m2/junixsocket-common/2.11.1/junixsocket-common-2.11.1.jar\n";
        assert_eq!(
            dependency_list(text),
            [(
                "test".to_string(),
                "/m2/junixsocket-common/2.11.1/junixsocket-common-2.11.1.jar".to_string()
            )]
        );
    }

    #[test]
    fn a_model_run_report_holds_the_tree_then_the_list() {
        let both = "x:app:jar:1\n+- g:a:jar:1:compile\n\\- g:b:pom:1:compile\n\
                    \nThe following files have been resolved:\n   g:a:jar:1:compile:/m2/a-1.jar\n";
        let report = module_report(both);
        let tree = report.tree.unwrap();
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].artifact, "a");
        assert_eq!(
            report.list.unwrap(),
            [("compile".to_string(), "/m2/a-1.jar".to_string())]
        );

        // `dependency:list` failed after the tree was written.
        let tree_only = module_report("x:app:jar:1\n\\- g:a:jar:1:compile\n");
        assert_eq!(tree_only.tree.unwrap().len(), 1);
        assert!(tree_only.list.is_none());

        // No tree at all: the whole report is a list.
        let list_only = module_report(
            "\nThe following files have been resolved:\n   g:a:jar:1:compile:/m2/a-1.jar\n",
        );
        assert!(list_only.tree.is_none());
        assert_eq!(list_only.list.unwrap().len(), 1);
    }

    #[test]
    fn tree_dependencies_pin_exact_versions_without_transitives() {
        let artifacts = tree_artifacts("x:app:jar:1\n\\- g:a:test-jar:tests:2:test\n");
        let deps = tree_dependencies(&artifacts);
        assert_eq!(deps.len(), 1);
        assert_eq!(
            (
                deps[0].version.as_str(),
                deps[0].classifier.as_deref(),
                deps[0].scope.as_str()
            ),
            ("2", Some("tests"), "test")
        );
        assert_eq!(deps[0].exclusions, [("*".to_string(), "*".to_string())]);
    }

    #[test]
    fn declared_repository_release_and_snapshot_flags_are_preserved_in_synthetic_xml() {
        let xml = r#"<projects>
          <project>
            <groupId>x</groupId><artifactId>a</artifactId><version>1</version>
            <build><directory>/r/a/target</directory></build>
            <repositories>
              <repository>
                <id>sonatype-snapshots</id>
                <url>https://oss.sonatype.org/content/repositories/snapshots</url>
                <releases><enabled>false</enabled></releases>
                <snapshots><enabled>true</enabled></snapshots>
              </repository>
            </repositories>
          </project>
        </projects>"#;
        let reactor = parse_reactor(xml);
        let repos = collect_reactor_repositories(&reactor);
        let mut out = String::new();
        write_repositories_xml(&mut out, &repos);
        assert!(out.contains(
            "<releases><enabled>false</enabled></releases><snapshots><enabled>true</enabled>\
              </snapshots>"
        ));
    }
}
