// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a build file's text says about the other files the build reads. No
//! build tool runs, so a name that a script computes is not found.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex_lite::Regex;

/// The document of the POM or settings file `xml`, `None` when it doesn't
/// parse. The parser bounds how far entities expand, and reads no external
/// one.
pub fn parse_xml(xml: &str) -> Option<roxmltree::Document<'_>> {
    let options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    roxmltree::Document::parse_with_options(xml, options).ok()
}

/// Parse a Maven project descriptor with one project root.
pub fn parse_project_xml(xml: &str) -> Option<roxmltree::Document<'_>> {
    parse_xml(xml).filter(|document| document.root_element().has_tag_name("project"))
}

/// The trimmed text of `element`, which a comment may split, `None` when it
/// is blank.
pub fn element_text(element: roxmltree::Node<'_, '_>) -> Option<String> {
    let text: String = element
        .children()
        .filter(|child| child.is_text())
        .filter_map(|child| child.text())
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether `path`, given by a Maven file, has no expression in it, whose value
/// isn't known here.
pub(super) fn is_known_path(path: &str) -> bool {
    !path.contains("${")
}

/// The other POMs a POM names, as the paths it gives, relative to its
/// directory. Each names a POM or the directory of a `pom.xml`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct NamedPoms {
    /// The local parent, `None` where the POM has none, turns the lookup off
    /// or names it by an expression, which Maven doesn't expand there.
    pub(super) parent: Option<String>,
    /// The modules, those of every profile included.
    pub(super) modules: Vec<String>,
}

impl NamedPoms {
    /// The POMs that the POM `xml` names, none when it doesn't parse.
    pub(super) fn of(xml: &str) -> Self {
        let Some(doc) = parse_project_xml(xml) else {
            return Self::default();
        };
        let project = doc.root_element();
        let path_in = |node: roxmltree::Node<'_, '_>| {
            element_text(node)
                .filter(|path| is_known_path(path))
                .map(|path| path.replace('\\', "/"))
        };
        let parent = project
            .children()
            .find(|node| node.has_tag_name("parent"))
            .and_then(|parent| {
                let path = parent
                    .children()
                    .find(|node| node.has_tag_name("relativePath"));
                match path {
                    Some(path) => path_in(path),
                    None => Some("../pom.xml".to_owned()),
                }
            });
        let profiles = project
            .children()
            .filter(|node| node.has_tag_name("profiles"))
            .flat_map(|profiles| profiles.children())
            .filter(|node| node.has_tag_name("profile"));
        let modules = std::iter::once(project)
            .chain(profiles)
            .flat_map(|owner| owner.children())
            .filter(|node| node.has_tag_name("modules") || node.has_tag_name("subprojects"))
            .flat_map(|list| list.children())
            .filter(|node| node.has_tag_name("module") || node.has_tag_name("subproject"))
            .filter_map(path_in)
            .collect();
        Self { parent, modules }
    }
}

/// The POM that `path`, given by a POM in `dir`, names.
pub(super) fn pom_at(dir: &Path, path: &str, is_directory: impl Fn(&Path) -> bool) -> PathBuf {
    let named = resolve_against(dir, path);
    if is_directory(&named) {
        named.join("pom.xml")
    } else {
        named
    }
}

/// Find the Maven options base using the given build discovery observations.
pub fn maven_base_from<'a>(
    source: &dyn super::BuildDiscoverySource,
    dir: &'a Path,
) -> Option<&'a Path> {
    maven_base_with(dir, |path| source.is_directory(path))
}

pub(super) fn maven_base_with(dir: &Path, is_directory: impl Fn(&Path) -> bool) -> Option<&Path> {
    dir.ancestors().find(|dir| is_directory(&dir.join(".mvn")))
}

/// The options in the text of a `.mvn/maven.config` or `jvm.config`. Releases
/// before Maven 3.9 split its lines at spaces and reject a comment. Later ones
/// skip a line that starts with `#`.
fn maven_words(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .flat_map(str::split_whitespace)
}

/// The settings and toolchains files that the options in the text of a
/// `.mvn/maven.config` name, each after its option.
pub(super) fn maven_option_files(text: &str) -> Vec<(&str, &str)> {
    const FILE_OPTIONS: [&str; 8] = [
        "-s",
        "--settings",
        "-gs",
        "--global-settings",
        "-t",
        "--toolchains",
        "-gt",
        "--global-toolchains",
    ];
    let mut files = Vec::new();
    let mut words = maven_words(text);
    while let Some(word) = words.next() {
        let named = if FILE_OPTIONS.contains(&word) {
            words.next().map(|file| (word, file))
        } else {
            word.split_once('=')
                .filter(|(option, _)| FILE_OPTIONS.contains(option))
        };
        files.extend(named.filter(|(_, file)| !file.is_empty()));
    }
    files
}

/// The files that the text of a `.bazelrc` imports, relative to the
/// workspace root unless they are absolute.
pub(super) fn bazelrc_imports(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            if !matches!(words.next(), Some("import" | "try-import")) {
                return None;
            }
            let file = words.next()?;
            Some(file.strip_prefix("%workspace%/").unwrap_or(file).to_owned())
        })
        .collect()
}

/// The builds a Gradle settings script includes.
pub(super) fn included_builds(text: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"\bincludeBuild\s*\(?\s*['"]([^'"]+)['"]"#)
            .expect("invariant: includeBuild regex is valid")
    });
    re.captures_iter(text)
        .filter_map(|cap| cap.get(1).map(|m| m.as_str().to_owned()))
        .collect()
}

/// The version catalog files a Gradle settings script declares.
pub(super) fn version_catalogs(text: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"\bfrom\s*\(\s*files\s*\(\s*['"]([^'"]+)['"]"#)
            .expect("invariant: version catalog regex is valid")
    });
    re.captures_iter(text)
        .filter_map(|cap| cap.get(1).map(|m| m.as_str().to_owned()))
        .collect()
}

/// The scripts a Gradle script applies with `apply from:`,
/// `apply(from = ...)` or `apply { from(...) }`, each with whether the path
/// is relative to the root project.
pub(super) fn applied_scripts(text: &str) -> Vec<(String, bool)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(
            r#"(?x)
            \bapply \s* (?: \( \s* from \s* [:=] | from \s* : | \{ \s* from\b \s* \(? ) \s*
            ( rootProject \s* \. \s* file \s* \( \s* | file \s* \( \s* )?
            ['"] ([^'"]+) ['"]"#,
        )
        .expect("invariant: apply-from regex is valid")
    });
    re.captures_iter(text)
        .filter_map(|cap| {
            let helper = cap.get(1).map(|m| m.as_str()).unwrap_or_default();
            let from_root = helper.starts_with("rootProject");
            let path = cap.get(2)?.as_str().to_owned();
            Some((path, from_root))
        })
        .collect()
}

/// Whether a Gradle script applies a plugin that makes its project one that
/// builds Gradle plugins, so other builds run what the project compiles.
pub(super) fn builds_plugins(text: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Gradle's own plugins have an id with and without `org.gradle.`.
        // `kotlin-dsl` is short for one of another namespace, and is made of
        // two that a script can apply alone.
        Regex::new(
            r#"(?x)
            [`'"] (?:
                (?: org\.gradle\. )? (?: java | groovy )-gradle-plugin
                | kotlin-dsl (?: -base | -precompiled-script-plugins )?
                | org\.gradle\.kotlin\.kotlin-dsl (?: \.base | \.precompiled-script-plugins )?
            ) [`'"]"#,
        )
        .expect("invariant: plugin project regex is valid")
    })
    .is_match(text)
}

/// The file that `raw`, a path in a Gradle script in `script_dir`, names,
/// `None` for a remote script and for a path with a variable that isn't
/// known here.
pub(super) fn resolve_gradle_path(
    raw: &str,
    script_dir: &Path,
    build_root: &Path,
    from_root_project: bool,
) -> Option<PathBuf> {
    const ROOT_DIRS: [&str; 4] = [
        "rootDir",
        "project.rootDir",
        "rootProject.rootDir",
        "rootProject.projectDir",
    ];
    const PROJECT_DIRS: [&str; 2] = ["projectDir", "project.projectDir"];
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return None;
    }
    let (base, remainder) = if let Some(rest) = after_variable(trimmed, &ROOT_DIRS) {
        (build_root, rest)
    } else if let Some(rest) = after_variable(trimmed, &PROJECT_DIRS) {
        (script_dir, rest)
    } else if from_root_project {
        (build_root, trimmed)
    } else {
        (script_dir, trimmed)
    };
    if remainder.contains('$') {
        return None;
    }
    Some(resolve_against(base, remainder))
}

/// What follows `$name/` or `${name}/` at the start of `text`, for the first
/// of `names` that is there.
fn after_variable<'a>(text: &'a str, names: &[&str]) -> Option<&'a str> {
    let text = text.strip_prefix('$')?;
    let (text, end) = match text.strip_prefix('{') {
        Some(braced) => (braced, "}/"),
        None => (text, "/"),
    };
    names
        .iter()
        .find_map(|name| text.strip_prefix(*name)?.strip_prefix(end))
}

pub(super) fn resolve_against(base: &Path, target: &str) -> PathBuf {
    // The filesystem resolves `..` relative to a link's destination. Leave
    // the path intact until the collector canonicalizes the input.
    base.join(Path::new(target))
}
