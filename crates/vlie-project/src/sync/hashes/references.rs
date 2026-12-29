// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a build file's text says about the other files the build reads. No
//! build tool runs, so a name that a script computes is not found.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex_lite::Regex;

/// The text of the build file at `path`. The names in it matter, not its
/// prose, so a file in another encoding than UTF-8 is read too, with a
/// replacement character for each byte that isn't UTF-8.
pub(super) fn read_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The other POMs a POM names, as the paths it gives, relative to its
/// directory. Each names a POM or the directory of a `pom.xml`.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct NamedPoms {
    /// The local parent, `None` where the POM has none or turns the lookup
    /// off.
    pub(super) parent: Option<String>,
    /// The modules, those of every profile included.
    pub(super) modules: Vec<String>,
}

impl NamedPoms {
    /// The POMs that the POM `xml` names, none when it doesn't parse.
    pub(super) fn of(xml: &str) -> Self {
        // The parser bounds how far entities expand, and reads no external
        // one.
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        };
        let Ok(doc) = roxmltree::Document::parse_with_options(xml, options) else {
            return Self::default();
        };
        let project = doc.root_element();
        let text = |node: roxmltree::Node<'_, '_>| {
            let text = node.text().unwrap_or_default().trim();
            (!text.is_empty()).then(|| text.replace('\\', "/"))
        };
        let parent = project
            .children()
            .find(|node| node.has_tag_name("parent"))
            .and_then(|parent| {
                let path = parent
                    .children()
                    .find(|node| node.has_tag_name("relativePath"));
                match path {
                    Some(path) => text(path),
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
            .filter_map(text)
            .filter(|path| !path.contains('$'))
            .collect();
        Self { parent, modules }
    }
}

/// The POM that `path`, given by a POM in `dir`, names.
pub(super) fn pom_at(dir: &Path, path: &str) -> PathBuf {
    let named = resolve_against(dir, path);
    if named.is_dir() {
        named.join("pom.xml")
    } else {
        named
    }
}

/// The settings and toolchains files that the options in the text of a
/// `.mvn/maven.config` name.
pub(super) fn maven_option_files(text: &str) -> Vec<String> {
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
    let mut words = text.split_whitespace();
    while let Some(word) = words.next() {
        let file = if FILE_OPTIONS.contains(&word) {
            words.next()
        } else {
            word.split_once('=')
                .filter(|(option, _)| FILE_OPTIONS.contains(option))
                .map(|(_, file)| file)
        };
        files.extend(
            file.filter(|file| !file.contains('$'))
                .map(ToOwned::to_owned),
        );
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
            r#"\bapply\s*(?:\(\s*from\s*[:=]|from\s*:|\{\s*from\b\s*\(?)\s*(rootProject\s*\.\s*file\s*\(\s*|file\s*\(\s*)?['"]([^'"]+)['"]"#,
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
        Regex::new(r#"[`'"](?:kotlin-dsl|java-gradle-plugin|groovy-gradle-plugin)[`'"]"#)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// REQ-0678: an applied script decides the model, however it is applied.
    #[test]
    fn applied_scripts_are_found_in_every_form_a_script_writes_them() {
        let (script_dir, build_root) = (Path::new("/w/app"), Path::new("/w"));
        for (script, expected) in [
            ("apply from: 'a.txt'", Some("/w/app/a.txt")),
            ("apply(from: \"a.txt\")", Some("/w/app/a.txt")),
            ("apply(from = \"$rootDir/a.txt\")", Some("/w/a.txt")),
            ("apply from: \"${project.rootDir}/a.txt\"", Some("/w/a.txt")),
            (
                "apply from: \"${rootProject.rootDir}/a.txt\"",
                Some("/w/a.txt"),
            ),
            (
                "apply from: \"$project.projectDir/a.txt\"",
                Some("/w/app/a.txt"),
            ),
            ("apply { from(\"a.txt\") }", Some("/w/app/a.txt")),
            (
                "apply { from(rootProject.file(\"a.txt\")) }",
                Some("/w/a.txt"),
            ),
            ("apply from: rootProject.file('a.txt')", Some("/w/a.txt")),
            ("apply from: \"$shared/a.txt\"", None),
            ("apply from: 'https://example.com/a.gradle'", None),
        ] {
            let found = applied_scripts(script);
            assert_eq!(found.len(), 1, "{script}");
            let (path, from_root) = &found[0];
            assert_eq!(
                resolve_gradle_path(path, script_dir, build_root, *from_root),
                expected.map(PathBuf::from),
                "{script}"
            );
        }
        assert!(applied_scripts("apply plugin: 'java'").is_empty());
    }

    /// REQ-0678: the POMs a POM names are found through its document type,
    /// and an empty `relativePath` turns the lookup of the parent off.
    #[test]
    fn a_pom_names_its_parent_and_the_modules_of_every_profile() {
        let named = NamedPoms::of(
            "<!DOCTYPE project [<!ENTITY v \"1\">]>\
             <project xmlns=\"http://maven.apache.org/POM/4.0.0\"><version>&v;</version>\
             <parent><artifactId>p</artifactId></parent>\
             <modules><module>core\\pom-17.xml</module><module>${extra}</module></modules>\
             <profiles><profile><modules><module>docs</module></modules></profile></profiles>\
             </project>",
        );
        assert_eq!(
            named,
            NamedPoms {
                parent: Some("../pom.xml".into()),
                modules: vec!["core/pom-17.xml".into(), "docs".into()],
            }
        );
        let detached = "<project><parent><relativePath/></parent></project>";
        assert_eq!(NamedPoms::of(detached), NamedPoms::default());
    }
}
