// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven `dependency:tree` classpath recovery and repository XML helpers.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::{SyncError, SyncOptions};
use super::NO_BUILD_CACHE;
use super::ant::is_classpath_artifact_type;
use super::pom::{MavenRepository, PomDependency, ReactorProject};
use super::toolchain::LocalRepository;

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

pub(super) fn dependency_list(text: &str) -> Vec<(String, String)> {
    let Ok(line) = regex_lite::Regex::new(concat!(
        r"^[^:\s]+:[^:\s]+:([^:\s]+):(?:[^:\s]+:)?[^:\s]+:",
        r"(compile|provided|runtime|test|system):(.+)$",
    )) else {
        return Vec::new();
    };
    text.lines()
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

/// Each requested module's classpath as a list of scope and path pairs.
type TreeClasspaths = Vec<Option<Vec<(String, String)>>>;

pub(super) fn tree_classpaths(
    root: &Path,
    reactor: &[ReactorProject],
    modules: &[usize],
    download: bool,
    repository: &LocalRepository,
    options: &SyncOptions,
) -> Result<TreeClasspaths, SyncError> {
    const FILE: &str = ".vlie/tree-test.txt";
    let clear = || {
        for project in reactor {
            std::fs::remove_file(project.dir.join(FILE)).ok();
        }
    };
    let dirs: Vec<String> = modules
        .iter()
        .map(|&i| {
            reactor[i]
                .dir
                .strip_prefix(root)
                .map_or_else(|_| ".".into(), |p| p.to_string_lossy().into_owned())
        })
        .collect();
    clear();
    let mut args = vec![
        "dependency:tree".to_string(),
        "-pl".to_string(),
        dirs.join(","),
        "-am".to_string(),
        "-Dscope=test".to_string(),
        "-DoutputType=text".to_string(),
        format!("-DoutputFile={FILE}"),
        NO_BUILD_CACHE.to_string(),
        "-fn".to_string(),
        "-q".to_string(),
    ];
    // The tree collects coordinates without downloading archives. Request
    // resolution in the same invocation, after the tree is safely on disk.
    if download && !options.offline {
        args.push("dependency:build-classpath".into());
    }
    let output = super::best_effort(repository.recover(args))?;
    if options.verbose
        && let Some(output) = &output
        && !output.status.success()
    {
        tracing::warn!(
            stderr = %String::from_utf8_lossy(&output.stderr),
            "Maven dependency:tree failed for some modules"
        );
    }
    let repository = repository.path();
    let parsed: Vec<Option<Vec<TreeArtifact>>> = modules
        .iter()
        .map(|&i| {
            let text = std::fs::read_to_string(reactor[i].dir.join(FILE)).ok()?;
            Some(
                tree_artifacts(&text)
                    .into_iter()
                    .filter(|a| is_classpath_artifact_type(&a.kind))
                    .collect(),
            )
        })
        .collect();
    clear();

    Ok(parsed
        .into_iter()
        .map(|tree| {
            tree.map(|artifacts| {
                artifacts
                    .into_iter()
                    .map(|a| {
                        let path = a.path_in(repository).to_string_lossy().into_owned();
                        (a.scope, path)
                    })
                    .collect()
            })
        })
        .collect())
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

impl TreeArtifact {
    pub(super) fn path_in(&self, repository: &Path) -> PathBuf {
        let extension = artifact_extension(&self.kind);
        let classifier = match (&self.classifier, self.kind.as_str()) {
            (Some(c), _) => format!("-{c}"),
            (None, "test-jar") => "-tests".to_string(),
            (None, _) => String::new(),
        };
        let mut path = repository.to_path_buf();
        path.extend(self.group.split('.'));
        path.push(&self.artifact);
        path.push(&self.version);
        path.push(format!(
            "{}-{}{classifier}.{extension}",
            self.artifact, self.version
        ));
        path
    }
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
    let mut bad = FxHashMap::default();
    let Ok(project) = regex_lite::Regex::new(r"(?:vlie\.synthetic:m|on project m)([0-9]+)\b")
    else {
        return bad;
    };
    let Ok(coord) = regex_lite::Regex::new(concat!(
        r"([A-Za-z0-9_.-]+):([A-Za-z0-9_.-]+):",
        r"(jar|test-jar|bundle|pom|war|zip|aar|ejb|ejb-client|maven-plugin|",
        r"hk2-jar|eclipse-plugin|osgi-bundle|hpi|jpi|orbit|takari-jar):",
        r"(?:([A-Za-z0-9_.-]+):)?([A-Za-z0-9_.-]+)",
    )) else {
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
    fn a_dependency_tree_lists_repository_paths_and_excludes_pom() {
        let text = "org.e:osgi:jar:1-SNAPSHOT\n\
                    +- org.example:bom:pom:1.0:compile\n\
                    +- junit:junit:jar:4.13.2:test\n\
                    +- org.e:core:test-jar:tests:1-SNAPSHOT:test (optional)\n\
                    \\- org.osgi:framework:bundle:1.8.0:compile\n";
        let repository = Path::new("/m2");
        let paths: Vec<String> = tree_artifacts(text)
            .into_iter()
            .filter(|a| is_classpath_artifact_type(&a.kind))
            .map(|a| a.path_in(repository).to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            paths,
            [
                "/m2/junit/junit/4.13.2/junit-4.13.2.jar",
                "/m2/org/e/core/1-SNAPSHOT/core-1-SNAPSHOT-tests.jar",
                "/m2/org/osgi/framework/1.8.0/framework-1.8.0.jar",
            ]
        );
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
