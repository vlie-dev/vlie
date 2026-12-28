// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Check the tables of the guide's supported platforms page against the files
//! their values come from.
//!
//! The sources are read as text: `xtask` depends on no analysis crate.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use regex::Regex;

const PAGE: &str = "guide/src/supported-platforms.md";

/// The value of a minimum that no source states.
const NONE: &str = "No stated minimum";

type Table = Vec<Vec<String>>;

/// Fails when a table of the page differs from what its sources give.
pub(super) fn check(root: &Path) -> Result<()> {
    let page = read(root, PAGE)?;
    let expected = [
        ("Operating systems and architectures", platforms(root)?),
        ("Languages", languages(root)?),
        ("JDKs and build tools", tools(root)?),
        ("Editors", editors(root)?),
        ("How long a release gets fixes", support_window(root)?),
    ];
    let mut differences = Vec::new();
    for (section, table) in expected {
        let found = section_table(&page, section);
        if found != table {
            differences.push(format!(
                "`## {section}` disagrees with its sources\n--- sources give\n{}\n--- page has\n{}",
                render(&table),
                render(&found)
            ));
        }
    }
    ensure!(
        differences.is_empty(),
        "{PAGE}: {}",
        differences.join("\n\n")
    );
    Ok(())
}

fn read(root: &Path, file: &str) -> Result<String> {
    fs::read_to_string(root.join(file)).with_context(|| format!("reading {file}"))
}

/// The groups of the first match of `pattern` in `text`, which `file` holds.
fn capture(text: &str, file: &str, pattern: &str) -> Result<Vec<String>> {
    let captures = Regex::new(pattern)?
        .captures(text)
        .with_context(|| format!("{file}: nothing matches `{pattern}`"))?;
    Ok(captures
        .iter()
        .skip(1)
        .map(|group| group.map_or_else(String::new, |group| group.as_str().to_owned()))
        .collect())
}

/// The first group of the first match of `pattern` in `file`.
fn value(root: &Path, file: &str, pattern: &str) -> Result<String> {
    capture(&read(root, file)?, file, pattern)?
        .into_iter()
        .next()
        .with_context(|| format!("{file}: `{pattern}` captures nothing"))
}

fn table(header: &[&str], rows: impl IntoIterator<Item = Vec<String>>) -> Table {
    let header = header.iter().map(|cell| (*cell).to_owned()).collect();
    std::iter::once(header).chain(rows).collect()
}

fn row<const N: usize>(cells: [&str; N]) -> Vec<String> {
    cells.map(str::to_owned).to_vec()
}

/// One row for each platform the release workflow builds.
fn platforms(root: &Path) -> Result<Table> {
    const FILE: &str = ".github/workflows/release-build.yml";
    let workflow = read(root, FILE)?;
    let entry = Regex::new(r"(?m)^ +- platform: (\S+)\n +target: \S+\n +runner: (\S+)$")?;
    let mut rows = Vec::new();
    for found in entry.captures_iter(&workflow) {
        let (_, [platform, runner]) = found.extract();
        let mut parts = platform.split('-');
        let os = parts.next().unwrap_or_default();
        let arch = parts.next().unwrap_or_default();
        let (system, requires) = match (os, parts.next()) {
            ("linux", Some("glibc")) => {
                // The binary needs the glibc of the runner that links it.
                let glibc = match runner {
                    "ubuntu-22.04" | "ubuntu-22.04-arm" => "2.35",
                    _ => bail!("{FILE}: the glibc of runner `{runner}` is not known"),
                };
                ("Linux, glibc", format!("glibc {glibc} or later"))
            }
            ("linux", Some("musl")) => ("Linux, musl", "Statically linked".to_owned()),
            ("darwin", None) => {
                let macos = capture(
                    &workflow,
                    FILE,
                    r#"MACOSX_DEPLOYMENT_TARGET: "(\d+)(?:\.0)?""#,
                )?;
                ("macOS", format!("macOS {} or later", macos.concat()))
            }
            ("win32", None) => ("Windows", NONE.to_owned()),
            _ => bail!("{FILE}: unknown platform `{platform}`"),
        };
        rows.push(row([platform, system, arch, &requires]));
    }
    ensure!(!rows.is_empty(), "{FILE}: no platform in the build matrix");
    Ok(table(
        &["Platform", "System", "Architecture", "Requires"],
        rows,
    ))
}

fn languages(root: &Path) -> Result<Table> {
    const FILE: &str = "crates/vlie-common/src/version.rs";
    let source = read(root, FILE)?;
    let group =
        |pattern: &str| -> Result<String> { Ok(capture(&source, FILE, pattern)?.join(".")) };
    let java_min = group(r"MIN: JavaVersion = JavaVersion\((\d+)\)")?;
    let java_latest = group(r"LATEST: JavaVersion = JavaVersion\((\d+)\)")?;
    let kotlin_min = group(r"MIN: KotlinVersion = KotlinVersion::new\((\d+), (\d+)\)")?;
    let latest = group(r"LATEST: KotlinVersion = Self::(V\d+_\d+);")?;
    let kotlin_latest = group(&format!(
        r"{latest}: KotlinVersion = KotlinVersion::new\((\d+), (\d+)\)"
    ))?;
    Ok(table(
        &["Language", "Versions"],
        [
            row([
                "Java language releases",
                &format!("{java_min} to {java_latest}"),
            ]),
            row([
                "Kotlin language versions",
                &format!("{kotlin_min} to {kotlin_latest}"),
            ]),
        ],
    ))
}

/// The toolchain `mise.toml` pins, and the legacy one CI installs for the
/// Gradle model test.
fn tools(root: &Path) -> Result<Table> {
    const CI: &str = ".github/workflows/build-and-test.yml";
    let legacy = capture(
        &read(root, CI)?,
        CI,
        r"mise install gradle@([\d.]+) java@temurin-(\d+)",
    )?;
    let [gradle, jdk] = legacy.as_slice() else {
        bail!("{CI}: the legacy toolchain is incomplete");
    };
    let pinned = |pattern: &str| value(root, "mise.toml", pattern);
    let pinned_jdk = pinned(r#"(?m)^java = "temurin-(\d+)"#)?;
    let pinned_gradle = pinned(r#"(?m)^gradle = "([\d.]+)""#)?;
    let maven = pinned(r#"(?m)^maven = "([\d.]+)""#)?;
    Ok(table(
        &["Tool", "Tested versions"],
        [
            row(["JDK for sync and analysis", &format!("{jdk}, {pinned_jdk}")]),
            row(["Gradle", &format!("{gradle}, {pinned_gradle}")]),
            row(["Maven", &maven]),
        ],
    ))
}

/// One row for each editor client under `editors/`.
fn editors(root: &Path) -> Result<Table> {
    let vscode = value(
        root,
        "editors/vscode/package.json",
        r#""vscode": "\^([\d.]+)""#,
    )?;
    let neovim = value(
        root,
        "editors/neovim/plugin/vlie.lua",
        r"has\('nvim-([\d.]+)'\)",
    )?;
    let coc = value(
        root,
        "editors/vim/coc-vlie/package.json",
        r#""coc": "\^([\d.]+)""#,
    )?;
    let vim = format!("coc.nvim {coc}; ALE: no stated minimum");
    let clients = [
        ("vscode", "VS Code", vscode.as_str()),
        ("neovim", "Neovim", &neovim),
        ("vim", "Vim", &vim),
        ("emacs", "Emacs", NONE),
        ("helix", "Helix", NONE),
        ("sublime", "Sublime Text", NONE),
        ("zed", "Zed", NONE),
    ];
    for entry in fs::read_dir(root.join("editors")).context("reading editors/")? {
        let entry = entry?;
        // A shipped client has a README.
        if entry.path().join("README.md").is_file() {
            let name = entry.file_name();
            ensure!(
                clients.iter().any(|(directory, ..)| name == *directory),
                "editors/{}: the client is not in the supported platforms check",
                name.display()
            );
        }
    }
    Ok(table(
        &["Editor", "Minimum version"],
        clients
            .iter()
            .map(|(_, editor, minimum)| row([editor, minimum])),
    ))
}

/// The supported versions table of the security policy.
fn support_window(root: &Path) -> Result<Table> {
    let table = section_table(&read(root, "SECURITY.md")?, "Supported versions");
    ensure!(
        !table.is_empty(),
        "SECURITY.md: no supported versions table"
    );
    Ok(table)
}

/// The rows of the tables under the `##` heading `section`, header included.
fn section_table(markdown: &str, section: &str) -> Table {
    let mut rows = Table::new();
    let mut heading = None;
    let mut inside = false;
    let mut cell = None;
    for event in Parser::new_ext(markdown, Options::ENABLE_TABLES) {
        match event {
            Event::Start(Tag::Heading {
                level: HeadingLevel::H2,
                ..
            }) => heading = Some(String::new()),
            Event::End(TagEnd::Heading(HeadingLevel::H2)) => {
                inside = heading.take().is_some_and(|text| text == section);
            }
            Event::Start(Tag::TableHead | Tag::TableRow) if inside => rows.push(Vec::new()),
            Event::Start(Tag::TableCell) if inside => cell = Some(String::new()),
            Event::End(TagEnd::TableCell) => {
                if let (Some(text), Some(row)) = (cell.take(), rows.last_mut()) {
                    row.push(text);
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(target) = cell.as_mut().or(heading.as_mut()) {
                    target.push_str(&text);
                }
            }
            _ => {}
        }
    }
    rows
}

fn render(table: &Table) -> String {
    table
        .iter()
        .map(|row| format!("| {} |", row.join(" | ")))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use anyhow::Result;

    use super::*;
    use crate::workspace::workspace_root;

    const SOURCES: &[&str] = &[
        PAGE,
        "SECURITY.md",
        "mise.toml",
        ".github/workflows/release-build.yml",
        ".github/workflows/build-and-test.yml",
        "crates/vlie-common/src/version.rs",
        "editors/vscode/package.json",
        "editors/neovim/plugin/vlie.lua",
        "editors/vim/coc-vlie/package.json",
    ];

    #[test]
    fn the_support_page_matches_its_sources() -> Result<()> {
        check(&workspace_root()?)
    }

    fn copy_sources(to: &Path) -> Result<()> {
        let root = workspace_root()?;
        for file in SOURCES {
            let target = to.join(file);
            fs::create_dir_all(target.parent().context("a source has a directory")?)?;
            fs::copy(root.join(file), target)?;
        }
        Ok(())
    }

    #[test]
    fn a_changed_source_fails_the_check() -> Result<()> {
        for (file, from, to) in [
            (
                "editors/vscode/package.json",
                r#""vscode": "^"#,
                r#""vscode": "^9"#,
            ),
            (
                ".github/workflows/release-build.yml",
                "- platform: win32-arm64",
                "- platform: win32-x86",
            ),
            (
                ".github/workflows/release-build.yml",
                r#"MACOSX_DEPLOYMENT_TARGET: "11.0""#,
                r#"MACOSX_DEPLOYMENT_TARGET: "12.0""#,
            ),
            (
                "SECURITY.md",
                "including pre-releases",
                "except pre-releases",
            ),
        ] {
            let copy = tempfile::tempdir()?;
            copy_sources(copy.path())?;
            check(copy.path())?;
            let text = read(copy.path(), file)?;
            ensure!(text.contains(from), "{file} lacks `{from}`");
            fs::write(copy.path().join(file), text.replacen(from, to, 1))?;
            assert!(check(copy.path()).is_err(), "{file}: `{to}` passed");
        }
        Ok(())
    }
}
