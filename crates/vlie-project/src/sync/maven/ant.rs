// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Maven POM interpolation and pre-compile unpacked archive modeling.
//!
//! Models archives extracted into `${project.build.outputDirectory}` before
//! `compile` by `maven-dependency-plugin` (`unpack` / `unpack-dependencies`) or
//! `maven-dependency-plugin:copy` paired with `maven-antrun-plugin` `<unzip>` /
//! `<unjar>`, honoring Ant `<patternset>` and `<fileset>` includes/excludes as
//! well as `process-classes` cleanup rules before `test-compile`.

use std::path::{Path, PathBuf};

use super::super::config::{SourceRootConfig, excluded_by};
use super::toolchain::JarArtifact;
use super::tree::artifact_extension;

/// Ant include/exclude pattern filter applied either to archive filenames in a
/// `<fileset>` or to entries extracted from an unpacked archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct AntPatternSet {
    pub(super) includes: Vec<String>,
    pub(super) excludes: Vec<String>,
}

impl AntPatternSet {
    pub(super) fn is_unfiltered(&self) -> bool {
        self.includes.is_empty() && self.excludes.is_empty()
    }

    pub(super) fn matches(&self, relative: &Path) -> bool {
        let included = self.includes.is_empty() || excluded_by(&self.includes, relative);
        included && !excluded_by(&self.excludes, relative)
    }

    fn from_ant_node(node: roxmltree::Node) -> Self {
        let mut set = Self::default();
        set.extend_from_ant_node(node);
        set
    }

    fn extend_from_ant_node(&mut self, node: roxmltree::Node) {
        if let Some(inc) = node.attribute("includes") {
            extend_split_patterns(&mut self.includes, inc);
        }
        if let Some(exc) = node.attribute("excludes") {
            extend_split_patterns(&mut self.excludes, exc);
        }
        for child in node.children().filter(roxmltree::Node::is_element) {
            if child.has_tag_name("include") {
                if let Some(name) = child.attribute("name").map(str::trim)
                    && !name.is_empty()
                {
                    self.includes.push(name.to_string());
                }
            } else if child.has_tag_name("exclude") {
                if let Some(name) = child.attribute("name").map(str::trim)
                    && !name.is_empty()
                {
                    self.excludes.push(name.to_string());
                }
            } else if child.has_tag_name("patternset") {
                self.extend_from_ant_node(child);
            }
        }
    }

    fn from_maven_unpack(cfg: roxmltree::Node, item: roxmltree::Node) -> Self {
        let mut set = Self::default();
        if let Some(inc) =
            xml_child_text(item, "includes").or_else(|| xml_child_text(cfg, "includes"))
        {
            extend_split_patterns(&mut set.includes, &inc);
        }
        if let Some(exc) =
            xml_child_text(item, "excludes").or_else(|| xml_child_text(cfg, "excludes"))
        {
            extend_split_patterns(&mut set.excludes, &exc);
        }
        set
    }
}

fn extend_split_patterns(out: &mut Vec<String>, raw: &str) {
    for part in raw.split([',', ' ', '\n', '\r', '\t']) {
        let trimmed = part.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
}

/// An archive unpacked into `main_output` before `compile`, together with the
/// entry filters selecting which classes enter `main` and any `process-classes`
/// cleanup patterns removing unpacked classes before `test-compile`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct UnpackedArchive {
    pub(super) jar: JarArtifact,
    pub(super) copied_path: Option<PathBuf>,
    pub(super) filters: Vec<AntPatternSet>,
    pub(super) cleaned_before_test: Vec<AntPatternSet>,
}

impl UnpackedArchive {
    pub(super) fn is_unfiltered_for_compile(&self) -> bool {
        self.filters.iter().any(AntPatternSet::is_unfiltered)
    }

    pub(super) fn matches_compile(&self, relative: &Path) -> bool {
        self.filters.iter().any(|f| f.matches(relative))
    }

    pub(super) fn matches_test(&self, relative: &Path) -> bool {
        self.matches_compile(relative)
            && !self.cleaned_before_test.iter().any(|c| c.matches(relative))
    }
}

pub(super) fn xml_child_text(parent: roxmltree::Node, name: &str) -> Option<String> {
    parent
        .children()
        .find(|n| n.has_tag_name(name))
        .and_then(|n| n.text())
        .map(|t| t.trim().to_string())
}

/// Whether a Maven dependency packaging type can contribute bytecode classes
/// to a Java/Kotlin compilation classpath.
pub(super) fn is_classpath_artifact_type(kind: &str) -> bool {
    !matches!(
        kind,
        "pom"
            | "war"
            | "executable-war"
            | "zip"
            | "ear"
            | "tar.gz"
            | "tgz"
            | "mdo"
            | "xml"
            | "so"
            | "dll"
            | "dylib"
            | "jnilib"
            | "aar"
    )
}

fn is_pre_compile_phase(phase: &str) -> bool {
    phase.is_empty()
        || matches!(
            phase,
            "validate"
                | "initialize"
                | "generate-sources"
                | "process-sources"
                | "generate-resources"
                | "process-resources"
        )
}

fn normalize_pom_path(raw: &str) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in Path::new(&raw.replace('\\', "/")).components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn interpolate_build_path(
    raw: &str,
    project: roxmltree::Node,
    build_dir: &Path,
    main_output: &Path,
) -> String {
    let substituted = raw
        .replace(
            "${project.build.outputDirectory}",
            &main_output.to_string_lossy(),
        )
        .replace("${project.build.directory}", &build_dir.to_string_lossy());
    interpolate(&substituted, project)
}

fn targets_main_output(dest: &str, main_output: &Path) -> bool {
    let norm_dest = normalize_pom_path(dest);
    let norm_out = normalize_pom_path(&main_output.to_string_lossy());
    norm_dest == norm_out || norm_dest.to_string_lossy().ends_with("/target/classes")
}

enum AntUnzipSource {
    File(PathBuf),
    Fileset { dir: PathBuf, files: AntPatternSet },
}

struct AntUnzipRule {
    source: AntUnzipSource,
    entries: AntPatternSet,
}

impl AntUnzipRule {
    fn matches_archive(&self, dir: &Path, file_name: &str) -> bool {
        match &self.source {
            AntUnzipSource::File(path) => {
                *path == normalize_pom_path(&dir.join(file_name).to_string_lossy())
            }
            AntUnzipSource::Fileset {
                dir: set_dir,
                files,
            } => {
                *set_dir == normalize_pom_path(&dir.to_string_lossy())
                    && files.matches(Path::new(file_name))
            }
        }
    }
}

fn pre_compile_ant<'a, 'input>(
    build: roxmltree::Node<'a, 'input>,
) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> {
    build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|p| p.has_tag_name("plugin"))
        .filter(|p| xml_child_text(*p, "artifactId").as_deref() == Some("maven-antrun-plugin"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("executions"))
        .flat_map(|e| e.children())
        .filter(|e| e.has_tag_name("execution"))
        .filter(|e| is_pre_compile_phase(&xml_child_text(*e, "phase").unwrap_or_default()))
        .filter_map(|e| e.children().find(|n| n.has_tag_name("configuration")))
}

/// An untransformed directory copy reported in Maven's effective model.
pub(super) struct SourceCopy {
    output: PathBuf,
    input: PathBuf,
    excludes: Vec<String>,
}

pub(super) fn source_copies(
    project: roxmltree::Node,
    build: roxmltree::Node,
    build_dir: &Path,
    main_output: &Path,
) -> Vec<SourceCopy> {
    let path = |value: &str| {
        let path = interpolate_build_path(value, project, build_dir, main_output);
        if path.is_empty() || path.contains("${") {
            return None;
        }
        Some(build_dir.parent()?.join(path))
    };
    pre_compile_ant(build)
        .flat_map(|cfg| cfg.children())
        .filter(|t| t.has_tag_name("target") && t.attributes().len() == 0)
        .flat_map(|t| t.children())
        .filter(|c| c.has_tag_name("copy") && c.attributes().len() == 1)
        .filter_map(|copy| {
            let output = path(copy.attribute("todir")?)?;
            let mut children = copy.children().filter(roxmltree::Node::is_element);
            let files = children.next()?;
            if children.next().is_some()
                || !files.has_tag_name("fileset")
                || files
                    .attributes()
                    .any(|a| !matches!(a.name(), "dir" | "excludes"))
                || files
                    .children()
                    .filter(roxmltree::Node::is_element)
                    .any(|n| {
                        !n.has_tag_name("exclude")
                            || n.attributes().len() != 1
                            || !n.has_attribute("name")
                    })
            {
                return None;
            }
            Some(SourceCopy {
                output,
                input: path(files.attribute("dir")?)?,
                excludes: AntPatternSet::from_ant_node(files).excludes,
            })
        })
        .collect()
}

/// Preserve each compilation's view of shared sources if a reactor dependency
/// prevented the copy. A populated output remains authoritative.
pub(super) fn recover_copies(root: &Path, copies: &[SourceCopy], roots: &mut [SourceRootConfig]) {
    for source in roots.iter_mut().filter(|s| s.generated) {
        let output = Path::new(&source.path);
        let mut matches = copies.iter().filter(|c| c.output == output);
        let Some(copy) = matches.next() else { continue };
        if matches.next().is_none()
            && !output.exists()
            && let Ok(input) = copy.input.canonicalize()
            && input.starts_with(root)
            && input.is_dir()
        {
            source.path = input.to_string_lossy().into_owned();
            source.excludes.extend_from_slice(&copy.excludes);
        }
    }
}

fn collect_pre_compile_ant_unzips(
    project: roxmltree::Node,
    build: roxmltree::Node,
    build_dir: &Path,
    main_output: &Path,
) -> Vec<AntUnzipRule> {
    let mut rules = Vec::new();
    for cfg in pre_compile_ant(build) {
        for node in cfg
            .descendants()
            .filter(|n| n.has_tag_name("unzip") || n.has_tag_name("unjar"))
        {
            let Some(dest_raw) = node.attribute("dest") else {
                continue;
            };
            let dest = interpolate_build_path(dest_raw, project, build_dir, main_output);
            if !targets_main_output(&dest, main_output) {
                continue;
            }
            let entries = AntPatternSet::from_ant_node(node);
            if let Some(src_raw) = node.attribute("src") {
                let src = interpolate_build_path(src_raw, project, build_dir, main_output);
                if !src.is_empty() && !src.contains("${") {
                    rules.push(AntUnzipRule {
                        source: AntUnzipSource::File(normalize_pom_path(&src)),
                        entries: entries.clone(),
                    });
                }
            }
            for fs in node.children().filter(|n| n.has_tag_name("fileset")) {
                let Some(dir_raw) = fs.attribute("dir") else {
                    continue;
                };
                let dir = interpolate_build_path(dir_raw, project, build_dir, main_output);
                if dir.is_empty() || dir.contains("${") {
                    continue;
                }
                rules.push(AntUnzipRule {
                    source: AntUnzipSource::Fileset {
                        dir: normalize_pom_path(&dir),
                        files: AntPatternSet::from_ant_node(fs),
                    },
                    entries: entries.clone(),
                });
            }
        }
    }
    rules
}

fn prefix_clean_pattern(prefix: &str, pattern: &str) -> String {
    let trimmed = pattern.trim().trim_start_matches('/');
    if prefix.is_empty() {
        trimmed.to_string()
    } else if trimmed.is_empty() {
        format!("{prefix}/**")
    } else {
        format!("{prefix}/{trimmed}")
    }
}

fn collect_process_classes_cleans(
    project: roxmltree::Node,
    build: roxmltree::Node,
    build_dir: &Path,
    main_output: &Path,
) -> Vec<AntPatternSet> {
    let norm_out = normalize_pom_path(&main_output.to_string_lossy());
    let mut cleans = Vec::new();
    for plugin in build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
    {
        let Some(artifact) = xml_child_text(plugin, "artifactId") else {
            continue;
        };
        if artifact != "maven-clean-plugin" && artifact != "maven-antrun-plugin" {
            continue;
        }
        for exec in plugin
            .children()
            .filter(|n| n.has_tag_name("executions"))
            .flat_map(|e| e.children())
            .filter(|n| n.has_tag_name("execution"))
            .filter(|e| xml_child_text(*e, "phase").as_deref() == Some("process-classes"))
        {
            let Some(cfg) = exec.children().find(|n| n.has_tag_name("configuration")) else {
                continue;
            };
            if artifact == "maven-clean-plugin" {
                for fs in cfg.descendants().filter(|n| n.has_tag_name("fileset")) {
                    let Some(dir_raw) = xml_child_text(fs, "directory") else {
                        continue;
                    };
                    let dir = normalize_pom_path(&interpolate_build_path(
                        &dir_raw,
                        project,
                        build_dir,
                        main_output,
                    ));
                    let Ok(rel) = dir.strip_prefix(&norm_out) else {
                        continue;
                    };
                    let prefix = rel.to_string_lossy().replace('\\', "/");
                    let mut includes: Vec<String> = fs
                        .children()
                        .filter(|n| n.has_tag_name("includes"))
                        .flat_map(|n| n.children())
                        .filter(|n| n.has_tag_name("include"))
                        .filter_map(|n| n.text())
                        .map(|p| prefix_clean_pattern(&prefix, p))
                        .collect();
                    if includes.is_empty() {
                        includes.push(prefix_clean_pattern(&prefix, "**"));
                    }
                    let excludes: Vec<String> = fs
                        .children()
                        .filter(|n| n.has_tag_name("excludes"))
                        .flat_map(|n| n.children())
                        .filter(|n| n.has_tag_name("exclude"))
                        .filter_map(|n| n.text())
                        .map(|p| prefix_clean_pattern(&prefix, p))
                        .collect();
                    cleans.push(AntPatternSet { includes, excludes });
                }
            } else {
                for del in cfg.descendants().filter(|n| n.has_tag_name("delete")) {
                    if let Some(dir_raw) = del.attribute("dir") {
                        let dir = normalize_pom_path(&interpolate_build_path(
                            dir_raw,
                            project,
                            build_dir,
                            main_output,
                        ));
                        if let Ok(rel) = dir.strip_prefix(&norm_out) {
                            let prefix = rel.to_string_lossy().replace('\\', "/");
                            cleans.push(AntPatternSet {
                                includes: vec![prefix_clean_pattern(&prefix, "**")],
                                excludes: Vec::new(),
                            });
                        }
                    }
                }
            }
        }
    }
    cleans
}

/// Artifacts unpacked into `main_output` (`${project.build.outputDirectory}`)
/// before `compile`, preserving any entry filter and `process-classes` cleanup.
pub(super) fn parse_unpacked_archives(
    project: roxmltree::Node,
    build: roxmltree::Node,
    build_dir: &Path,
    main_output: &Path,
) -> Vec<UnpackedArchive> {
    let mut out: Vec<UnpackedArchive> = Vec::new();
    let norm_build_dir = normalize_pom_path(&build_dir.to_string_lossy());
    let ant_unzips = collect_pre_compile_ant_unzips(project, build, build_dir, main_output);
    let cleaned_before_test =
        collect_process_classes_cleans(project, build, build_dir, main_output);
    for plugin in build
        .children()
        .filter(|n| n.has_tag_name("plugins"))
        .flat_map(|p| p.children())
        .filter(|n| n.has_tag_name("plugin"))
        .filter(|p| xml_child_text(*p, "artifactId").as_deref() == Some("maven-dependency-plugin"))
    {
        for exec in plugin
            .children()
            .filter(|n| n.has_tag_name("executions"))
            .flat_map(|e| e.children())
            .filter(|n| n.has_tag_name("execution"))
        {
            let goals: Vec<String> = exec
                .children()
                .filter(|n| n.has_tag_name("goals"))
                .flat_map(|g| g.children())
                .filter(|n| n.has_tag_name("goal"))
                .filter_map(|g| g.text().map(|t| t.trim().to_string()))
                .collect();
            let is_unpack = goals
                .iter()
                .any(|g| g == "unpack" || g == "unpack-dependencies");
            let is_copy = goals.iter().any(|g| g == "copy");
            if !is_unpack && !(is_copy && !ant_unzips.is_empty()) {
                continue;
            }
            let phase = xml_child_text(exec, "phase").unwrap_or_default();
            if !is_pre_compile_phase(&phase) {
                continue;
            }
            let Some(cfg) = exec.children().find(|n| n.has_tag_name("configuration")) else {
                continue;
            };
            let exec_out = xml_child_text(cfg, "outputDirectory");
            let exec_strip_version = xml_child_text(cfg, "stripVersion").as_deref() == Some("true");
            for item in cfg
                .children()
                .filter(|n| n.has_tag_name("artifactItems"))
                .flat_map(|a| a.children())
                .filter(|n| n.has_tag_name("artifactItem"))
            {
                let item_type = xml_child_text(item, "type").unwrap_or_else(|| "jar".to_string());
                if !is_classpath_artifact_type(&item_type) {
                    continue;
                }
                let Some(group) = xml_child_text(item, "groupId") else {
                    continue;
                };
                let Some(artifact) = xml_child_text(item, "artifactId") else {
                    continue;
                };
                let Some(version) = xml_child_text(item, "version")
                    .or_else(|| declared_version(project, &group, &artifact))
                    .map(|v| interpolate(&v, project))
                    .filter(|v| !v.is_empty() && !v.contains("${"))
                else {
                    continue;
                };
                let classifier = xml_child_text(item, "classifier").filter(|c| !c.is_empty());
                let raw_out = xml_child_text(item, "outputDirectory").or_else(|| exec_out.clone());
                let mut matched_filters: Vec<AntPatternSet> = Vec::new();
                let mut copied_path: Option<PathBuf> = None;
                if is_unpack {
                    let targets_out = raw_out.as_deref().is_some_and(|d| {
                        let d = interpolate_build_path(d, project, build_dir, main_output);
                        targets_main_output(&d, main_output)
                    });
                    if targets_out {
                        matched_filters.push(AntPatternSet::from_maven_unpack(cfg, item));
                    }
                } else {
                    let copy_dir = match raw_out {
                        Some(d) => normalize_pom_path(&interpolate_build_path(
                            &d,
                            project,
                            build_dir,
                            main_output,
                        )),
                        None => norm_build_dir.join("dependency"),
                    };
                    if copy_dir.starts_with(&norm_build_dir) {
                        let strip_version = xml_child_text(item, "stripVersion")
                            .map(|v| v == "true")
                            .unwrap_or(exec_strip_version);
                        let ext = artifact_extension(&item_type);
                        let file_name = xml_child_text(item, "destFileName")
                            .map(|n| interpolate(&n, project))
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| match (strip_version, &classifier) {
                                (true, Some(c)) => format!("{artifact}-{c}.{ext}"),
                                (true, None) => format!("{artifact}.{ext}"),
                                (false, Some(c)) => format!("{artifact}-{version}-{c}.{ext}"),
                                (false, None) => format!("{artifact}-{version}.{ext}"),
                            });
                        for rule in &ant_unzips {
                            if rule.matches_archive(&copy_dir, &file_name)
                                && !matched_filters.contains(&rule.entries)
                            {
                                matched_filters.push(rule.entries.clone());
                            }
                        }
                        if !matched_filters.is_empty() {
                            copied_path = Some(copy_dir.join(file_name));
                        }
                    }
                }
                if matched_filters.is_empty() {
                    continue;
                }
                let jar = JarArtifact {
                    group,
                    artifact,
                    version,
                    classifier,
                };
                if let Some(existing) = out.iter_mut().find(|e| e.jar == jar) {
                    for f in matched_filters {
                        if !existing.filters.contains(&f) {
                            existing.filters.push(f);
                        }
                    }
                    if existing.copied_path.is_none() {
                        existing.copied_path = copied_path;
                    }
                } else {
                    out.push(UnpackedArchive {
                        jar,
                        copied_path,
                        filters: matched_filters,
                        cleaned_before_test: cleaned_before_test.clone(),
                    });
                }
            }
        }
    }
    out
}

pub(super) fn declared_version(
    project: roxmltree::Node,
    group: &str,
    artifact: &str,
) -> Option<String> {
    listed_version(project, group, artifact).or_else(|| managed_version(project, group, artifact))
}

pub(super) fn managed_version(
    project: roxmltree::Node,
    group: &str,
    artifact: &str,
) -> Option<String> {
    project
        .children()
        .find(|n| n.has_tag_name("dependencyManagement"))
        .and_then(|management| listed_version(management, group, artifact))
}

fn listed_version(list: roxmltree::Node, group: &str, artifact: &str) -> Option<String> {
    list.children()
        .filter(|n| n.has_tag_name("dependencies"))
        .flat_map(|n| n.children())
        .filter(|n| n.has_tag_name("dependency"))
        .find(|d| {
            xml_child_text(*d, "groupId").as_deref() == Some(group)
                && xml_child_text(*d, "artifactId").as_deref() == Some(artifact)
        })
        .and_then(|d| xml_child_text(d, "version"))
}

/// `text` with each `${name}` the effective POM left in it read from `project`.
pub(super) fn interpolate(text: &str, project: roxmltree::Node) -> String {
    let property = |name: &str| -> Option<String> {
        match name {
            "project.version" | "version" | "pom.version" => xml_child_text(project, "version"),
            "project.groupId" => xml_child_text(project, "groupId"),
            "project.artifactId" => xml_child_text(project, "artifactId"),
            name => project
                .children()
                .find(|n| n.has_tag_name("properties"))
                .and_then(|p| xml_child_text(p, name)),
        }
    };
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        let Some(end) = rest[start..].find('}').map(|e| start + e) else {
            break;
        };
        out.push_str(&rest[..start]);
        match property(&rest[start + 2..end]) {
            Some(value) => out.push_str(&value),
            None => out.push_str(&rest[start..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_reads_properties_and_the_project_version() {
        let doc = roxmltree::Document::parse(
            "<project><version>7</version><properties><a>x</a></properties></project>",
        )
        .unwrap();
        let project = doc.root_element();
        assert_eq!(interpolate("${a}-${project.version}", project), "x-7");
        assert_eq!(interpolate("${missing}.1", project), "${missing}.1");
        assert_eq!(interpolate("1.0", project), "1.0");
        assert_eq!(interpolate("${open", project), "${open");
    }

    #[test]
    fn unpacked_archives_take_the_version_the_build_resolves() {
        let xml = r#"<project>
          <version>3.1</version>
          <properties><lib.version>2.0</lib.version></properties>
          <dependencyManagement><dependencies>
            <dependency><groupId>g</groupId><artifactId>managed</artifactId>
              <version>${lib.version}</version></dependency>
          </dependencies></dependencyManagement>
          <dependencies>
            <dependency><groupId>g</groupId><artifactId>direct</artifactId>
              <version>1.5</version></dependency>
          </dependencies>
          <build><plugins>
            <plugin><artifactId>maven-dependency-plugin</artifactId><executions>
              <execution><phase>generate-sources</phase><goals><goal>unpack</goal></goals>
                <configuration><outputDirectory>/m/target/classes</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>pinned</artifactId>
                    <version>${project.version}</version><classifier>native</classifier>
                    </artifactItem>
                  <artifactItem><groupId>g</groupId><artifactId>managed</artifactId></artifactItem>
                  <artifactItem><groupId>g</groupId><artifactId>direct</artifactId></artifactItem>
                  <artifactItem><groupId>g</groupId><artifactId>unknown</artifactId>
                    <version>${nowhere}</version></artifactItem>
                </artifactItems></configuration></execution>
              <execution><phase>package</phase><goals><goal>unpack</goal></goals>
                <configuration><outputDirectory>/m/target/classes</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>late</artifactId>
                    <version>1</version></artifactItem>
                </artifactItems></configuration></execution>
              <execution><goals><goal>copy</goal></goals>
                <configuration><outputDirectory>/m/target/classes</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>copied</artifactId>
                    <version>1</version></artifactItem>
                </artifactItems></configuration></execution>
              <execution><goals><goal>unpack</goal></goals>
                <configuration><outputDirectory>/m/target/elsewhere</outputDirectory><artifactItems>
                  <artifactItem><groupId>g</groupId><artifactId>aside</artifactId>
                    <version>1</version></artifactItem>
                </artifactItems></configuration></execution>
            </executions></plugin>
          </plugins></build>
        </project>"#;
        let doc = roxmltree::Document::parse(xml).unwrap();
        let project = doc.root_element();
        let build = project
            .children()
            .find(|n| n.has_tag_name("build"))
            .unwrap();
        let found: Vec<JarArtifact> = parse_unpacked_archives(
            project,
            build,
            Path::new("/m/target"),
            Path::new("/m/target/classes"),
        )
        .into_iter()
        .map(|u| u.jar)
        .collect();
        let entry = |a: &str, v: &str, c: Option<&str>| JarArtifact {
            group: "g".to_string(),
            artifact: a.to_string(),
            version: v.to_string(),
            classifier: c.map(str::to_string),
        };
        assert_eq!(
            found,
            [
                entry("pinned", "3.1", Some("native")),
                entry("managed", "2.0", None),
                entry("direct", "1.5", None),
            ]
        );
    }
}
