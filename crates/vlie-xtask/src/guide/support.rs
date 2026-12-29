// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Check the tables of the guide's supported platforms page against the files
//! their values come from.
//!
//! `xtask` depends on no analysis crate, so Rust and Lua sources are read as
//! text; the workflow and the manifests are parsed.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use regex::Regex;
use serde::Deserialize;

const PAGE: &str = "guide/src/supported-platforms.md";

/// The value of a minimum that no source states.
const NONE: &str = "No stated minimum";

type Table = Vec<Vec<String>>;

/// Fails when an editor client has no guide page, a guide page is missing from
/// `SUMMARY.md`, or a table of the supported platforms page differs from what
/// its sources give.
pub(super) fn check(root: &Path) -> Result<()> {
    editor_pages(root)?;
    summary_pages(root)?;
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

/// The parts of the release build workflow the platforms come from.
#[derive(Deserialize)]
struct Workflow {
    jobs: Jobs,
}

#[derive(Deserialize)]
struct Jobs {
    build: BuildJob,
}

#[derive(Deserialize)]
struct BuildJob {
    strategy: Strategy,
    env: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Strategy {
    matrix: Matrix,
}

/// Another axis or an `exclude` would change what is built, so it is an error.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Matrix {
    include: Vec<Leg>,
}

#[derive(Deserialize)]
struct Leg {
    platform: String,
    target: String,
    runner: String,
}

/// One row for each platform the release workflow builds.
fn platforms(root: &Path) -> Result<Table> {
    const FILE: &str = ".github/workflows/release-build.yml";
    let workflow: Workflow =
        oneyaml::from_str(&read(root, FILE)?).with_context(|| format!("parsing {FILE}"))?;
    let job = workflow.jobs.build;
    let mut rows = Vec::new();
    for leg in &job.strategy.matrix.include {
        let platform = leg.platform.as_str();
        let mut parts = platform.split('-');
        let os = parts.next().unwrap_or_default();
        let arch = parts.next().unwrap_or_default();
        let libc = parts.next();
        let cpu = match arch {
            "x64" => "x86_64",
            "arm64" => "aarch64",
            _ => bail!("{FILE}: unknown platform `{platform}`"),
        };
        let (system, vendor, requires) = match (os, libc) {
            ("linux", Some("glibc")) => {
                // The binary needs the glibc of the runner that links it.
                let glibc = match leg.runner.as_str() {
                    "ubuntu-22.04" | "ubuntu-22.04-arm" => "2.35",
                    runner => bail!("{FILE}: the glibc of runner `{runner}` is not known"),
                };
                (
                    "Linux, glibc",
                    "unknown-linux-gnu",
                    format!("glibc {glibc} or later"),
                )
            }
            ("linux", Some("musl")) => (
                "Linux, musl",
                "unknown-linux-musl",
                "Statically linked".to_owned(),
            ),
            ("darwin", None) => {
                let version = job
                    .env
                    .get("MACOSX_DEPLOYMENT_TARGET")
                    .with_context(|| format!("{FILE}: no `MACOSX_DEPLOYMENT_TARGET`"))?;
                let version = version.strip_suffix(".0").unwrap_or(version);
                ("macOS", "apple-darwin", format!("macOS {version} or later"))
            }
            ("win32", None) => ("Windows", "pc-windows-msvc", NONE.to_owned()),
            _ => bail!("{FILE}: unknown platform `{platform}`"),
        };
        let target = format!("{cpu}-{vendor}");
        ensure!(
            leg.target == target,
            "{FILE}: platform `{platform}` builds `{}`, not `{target}`",
            leg.target
        );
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
        r"mise install java@temurin-(\d+)[\s\S]*?mise install gradle@([\d.]+)",
    )?;
    let [jdk, gradle] = legacy.as_slice() else {
        bail!("{CI}: the legacy toolchain is incomplete");
    };
    let pinned = |pattern: &str| value(root, "mise.toml", pattern);
    let pinned_jdk = pinned(r#"(?m)^java = "temurin-(\d+)"#)?;
    let pinned_gradle = pinned(r#"(?m)^gradle = "([\d.]+)""#)?;
    let maven = pinned(r#"(?m)^maven = "([\d.]+)""#)?;
    Ok(table(
        &["Tool", "Tested versions"],
        [
            row([
                "JDK for sync and analysis",
                &format!("{jdk} (with Gradle {gradle}), {pinned_jdk}"),
            ]),
            row(["Gradle", &format!("{gradle}, {pinned_gradle}")]),
            row(["Maven", &maven]),
        ],
    ))
}

/// The string at `pointer` in the JSON manifest `file`, without its `^`.
fn minimum(root: &Path, file: &str, pointer: &str) -> Result<String> {
    let manifest: serde_json::Value =
        serde_json::from_str(&read(root, file)?).with_context(|| format!("parsing {file}"))?;
    let range = manifest
        .pointer(pointer)
        .and_then(serde_json::Value::as_str)
        .with_context(|| format!("{file}: no `{pointer}`"))?;
    let version = range
        .strip_prefix('^')
        .with_context(|| format!("{file}: `{range}` is not a `^` range"))?;
    Ok(version.to_owned())
}

/// One row for each editor client under `editors/`, where a shipped client has
/// a README.
fn editors(root: &Path) -> Result<Table> {
    let vscode = minimum(root, "editors/vscode/package.json", "/engines/vscode")?;
    let neovim = value(
        root,
        "editors/neovim/plugin/vlie.lua",
        r"has\('nvim-([\d.]+)'\)",
    )?;
    let coc = minimum(root, "editors/vim/coc-vlie/package.json", "/engines/coc")?;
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
    let mut shipped = BTreeSet::new();
    for entry in fs::read_dir(root.join("editors")).context("reading editors/")? {
        let entry = entry?;
        if entry.path().join("README.md").is_file() {
            shipped.insert(entry.file_name().to_string_lossy().into_owned());
        }
    }
    let listed: BTreeSet<String> = clients
        .iter()
        .map(|(directory, ..)| (*directory).to_owned())
        .collect();
    ensure!(
        shipped == listed,
        "the clients under editors/ differ from the supported platforms check: \
         not listed {:?}, not shipped {:?}",
        shipped.difference(&listed).collect::<Vec<_>>(),
        listed.difference(&shipped).collect::<Vec<_>>()
    );
    Ok(table(
        &["Editor", "Minimum version"],
        clients
            .iter()
            .map(|(_, editor, minimum)| row([editor, minimum])),
    ))
}

/// Every directory under `editors/` has the guide page
/// `editors/<name>.md`, listed in `SUMMARY.md` and linked from its README.
fn editor_pages(root: &Path) -> Result<()> {
    let summary = links(&read(root, "guide/src/SUMMARY.md")?);
    let mut missing = BTreeSet::new();
    for entry in fs::read_dir(root.join("editors")).context("reading editors/")? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !root.join(format!("guide/src/editors/{name}.md")).is_file() {
            missing.insert(format!("no page `guide/src/editors/{name}.md`"));
        }
        let page = format!("editors/{name}.md");
        if !summary.contains(&page) {
            missing.insert(format!("`SUMMARY.md` does not list `{page}`"));
        }
        let link = format!("https://vlie.dev/editors/{name}");
        let readme = fs::read_to_string(entry.path().join("README.md")).unwrap_or_default();
        let linked = links(&readme)
            .iter()
            .any(|to| to.split('#').next() == Some(link.as_str()));
        if !linked {
            missing.insert(format!(
                "`editors/{name}/README.md` does not link to {link}"
            ));
        }
    }
    ensure!(
        missing.is_empty(),
        "editor guide pages: {}",
        missing.into_iter().collect::<Vec<_>>().join("; ")
    );
    Ok(())
}

/// Every Markdown page under `guide/src/` other than `SUMMARY.md` is listed in
/// `guide/src/SUMMARY.md`.
fn summary_pages(root: &Path) -> Result<()> {
    let src = root.join("guide/src");
    let summary = links(&read(root, "guide/src/SUMMARY.md")?);
    let mut unlisted = BTreeSet::new();
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
                continue;
            }
            if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                continue;
            }
            let rel = path
                .strip_prefix(&src)
                .with_context(|| format!("stripping prefix from {}", path.display()))?
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if rel == "SUMMARY.md" {
                continue;
            }
            if !summary.contains(&rel) {
                unlisted.insert(rel);
            }
        }
    }
    ensure!(
        unlisted.is_empty(),
        "guide pages not listed in `guide/src/SUMMARY.md`: {}",
        unlisted.into_iter().collect::<Vec<_>>().join(", ")
    );
    Ok(())
}

/// The destinations of the links of a page, so none in a comment or in code.
fn links(markdown: &str) -> BTreeSet<String> {
    Parser::new(markdown)
        .filter_map(|event| match event {
            Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url.into_string()),
            _ => None,
        })
        .collect()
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

    const WORKFLOW: &str = ".github/workflows/release-build.yml";
    const CI: &str = ".github/workflows/build-and-test.yml";
    const VERSIONS: &str = "crates/vlie-common/src/version.rs";
    const CLIENTS: &[&str] = &[
        "emacs", "helix", "neovim", "sublime", "vim", "vscode", "zed",
    ];
    const SOURCES: &[&str] = &[
        PAGE,
        "SECURITY.md",
        "guide/src/SUMMARY.md",
        "mise.toml",
        WORKFLOW,
        CI,
        VERSIONS,
        "editors/vscode/package.json",
        "editors/neovim/plugin/vlie.lua",
        "editors/vim/coc-vlie/package.json",
    ];

    #[test]
    fn the_support_page_matches_its_sources() -> Result<()> {
        check(&workspace_root()?)
    }

    /// A directory holding a copy of every source, on which the check passes.
    fn copy_sources() -> Result<tempfile::TempDir> {
        let root = workspace_root()?;
        let copy = tempfile::tempdir()?;
        let pages = CLIENTS.iter().flat_map(|client| {
            [
                format!("editors/{client}/README.md"),
                format!("guide/src/editors/{client}.md"),
            ]
        });
        for file in SOURCES.iter().map(|file| (*file).to_owned()).chain(pages) {
            let target = copy.path().join(&file);
            fs::create_dir_all(target.parent().context("a source has a directory")?)?;
            fs::copy(root.join(&file), target)?;
        }
        check(copy.path())?;
        Ok(copy)
    }

    fn replace(root: &Path, file: &str, from: &str, to: &str) -> Result<()> {
        let text = read(root, file)?;
        ensure!(text.contains(from), "{file} lacks `{from}`");
        fs::write(root.join(file), text.replacen(from, to, 1))?;
        Ok(())
    }

    #[test]
    fn a_changed_source_fails_the_check() -> Result<()> {
        let flow_entry = "include:\n          - { platform: linux-x64-glibc, \
                          target: x86_64-unknown-linux-gnu, runner: ubuntu-22.04 }\n";
        for (file, from, to) in [
            (WORKFLOW, "platform: win32-arm64", "platform: win32-x86"),
            (
                WORKFLOW,
                "target: aarch64-apple-darwin",
                "target: x86_64-apple-darwin",
            ),
            (WORKFLOW, "include:\n", flow_entry),
            (WORKFLOW, "runner: ubuntu-22.04\n", "runner: ubuntu-24.04\n"),
            (WORKFLOW, r#"TARGET: "11.0""#, r#"TARGET: "12.0""#),
            (VERSIONS, "JavaVersion(8)", "JavaVersion(7)"),
            (
                VERSIONS,
                "LATEST: JavaVersion = JavaVersion(27)",
                "LATEST: JavaVersion = JavaVersion(28)",
            ),
            (
                VERSIONS,
                "MIN: KotlinVersion = KotlinVersion::new(2, 0)",
                "MIN: KotlinVersion = KotlinVersion::new(2, 1)",
            ),
            (
                VERSIONS,
                "V2_5: KotlinVersion = KotlinVersion::new(2, 5)",
                "V2_5: KotlinVersion = KotlinVersion::new(2, 6)",
            ),
            ("mise.toml", "temurin-27.", "temurin-28."),
            ("mise.toml", "gradle = \"", "gradle = \"1"),
            ("mise.toml", "maven = \"", "maven = \"1"),
            (CI, "gradle@5.5.1", "gradle@5.6"),
            (CI, "java@temurin-11.", "java@temurin-17."),
            (
                "editors/vscode/package.json",
                r#""vscode": "^"#,
                r#""vscode": "^9"#,
            ),
            ("editors/neovim/plugin/vlie.lua", "nvim-0.11", "nvim-0.12"),
            (
                "editors/vim/coc-vlie/package.json",
                r#""coc": "^"#,
                r#""coc": "^9"#,
            ),
            (
                "SECURITY.md",
                "including pre-releases",
                "except pre-releases",
            ),
        ] {
            let copy = copy_sources()?;
            replace(copy.path(), file, from, to)?;
            assert!(check(copy.path()).is_err(), "{file}: `{to}` passed");
        }
        Ok(())
    }

    #[test]
    fn a_client_without_its_guide_page_fails_the_check() -> Result<()> {
        let added = copy_sources()?;
        fs::create_dir(added.path().join("editors/kate"))?;
        let error = editor_pages(added.path()).map_err(|error| error.to_string());
        assert!(error.is_err_and(|error| error.contains("guide/src/editors/kate.md")));

        let summary = "guide/src/SUMMARY.md";
        let readme = "editors/vim/README.md";
        let entry = "  - [Zed](editors/zed.md)";
        let link = "[setup page](https://vlie.dev/editors/vim)";
        for (file, from, to) in [
            (summary, "(editors/zed.md)", "(zed.md)"),
            (summary, entry, "<!-- - [Zed](editors/zed.md) -->"),
            (summary, entry, "\n```\n- [Zed](editors/zed.md)\n```\n"),
            (readme, "vlie.dev/editors/vim", "vlie.dev/vim"),
            (readme, "vlie.dev/editors/vim", "vlie.dev/editors/vimium"),
            (
                readme,
                "vlie.dev/editors/vim",
                "vlie.dev/editors/vim/unrelated",
            ),
            (
                readme,
                link,
                "<!-- [setup page](https://vlie.dev/editors/vim) -->",
            ),
            (readme, link, "`[setup page](https://vlie.dev/editors/vim)`"),
        ] {
            let copy = copy_sources()?;
            replace(copy.path(), file, from, to)?;
            assert!(editor_pages(copy.path()).is_err(), "{file}: `{to}` passed");
        }

        let removed = copy_sources()?;
        fs::remove_file(removed.path().join("guide/src/editors/helix.md"))?;
        assert!(
            editor_pages(removed.path()).is_err(),
            "a removed page passed"
        );
        Ok(())
    }

    #[test]
    fn an_added_or_removed_editor_client_fails_the_check() -> Result<()> {
        let added = copy_sources()?;
        fs::create_dir(added.path().join("editors/kate"))?;
        fs::write(added.path().join("editors/kate/README.md"), "# Kate\n")?;
        assert!(check(added.path()).is_err(), "an added client passed");

        for client in CLIENTS {
            let removed = copy_sources()?;
            fs::remove_file(removed.path().join(format!("editors/{client}/README.md")))?;
            assert!(check(removed.path()).is_err(), "removing {client} passed");
        }
        Ok(())
    }

    #[test]
    fn an_unlisted_guide_page_fails_the_check() -> Result<()> {
        let copy = copy_sources()?;
        fs::write(copy.path().join("guide/src/orphan.md"), "# Orphan\n")?;
        let error = check(copy.path()).map_err(|error| error.to_string());
        assert!(error.is_err_and(|error| error.contains("orphan.md")));
        Ok(())
    }
}
