// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Check the tables of the guide's supported platforms page against the files
//! their values come from.
//!
//! `xtask` depends on no analysis crate, so Rust and Lua sources are read as
//! text; the workflow and the manifests are parsed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use regex::Regex;
use serde::Deserialize;
use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem};

const PAGE: &str = "guide/src/supported-platforms.md";

/// The value of a minimum that no source states.
const NONE: &str = "No stated minimum";

type Table = Vec<Vec<String>>;

/// Fails when an editor client has no guide page, a guide page is missing from
/// `SUMMARY.md`, or a table of the supported platforms page differs from what
/// its sources give.
///
/// # Errors
/// Reports a missing, unreadable, malformed, or inconsistent guide source.
pub fn check(root: &Path, fs: &dyn FileSystem) -> Result<()> {
    editor_pages(root, fs)?;
    summary_pages(root, fs)?;
    let page = read(root, fs, PAGE)?;
    let expected = [
        ("Operating systems and architectures", platforms(root, fs)?),
        ("Languages", languages(root, fs)?),
        ("JDKs and build tools", tools(root, fs)?),
        ("Editors", editors(root, fs)?),
        ("How long a release gets fixes", support_window(root, fs)?),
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

fn read(root: &Path, fs: &dyn FileSystem, file: &str) -> Result<String> {
    fs.read_text(&root.join(file))
        .with_context(|| format!("reading {file}"))
}

/// The groups of the first match of `pattern` in `text`, which `file` holds.
fn capture(text: &str, file: &str, pattern: &str) -> Result<Vec<String>> {
    let captures = Regex::new(pattern)?
        .captures(text)
        .with_context(|| format!("{file}: nothing matches `{pattern}`"))?;
    Ok(captures
        .iter()
        .skip(1)
        .flatten()
        .map(|group| group.as_str().to_owned())
        .collect())
}

/// The first group of the first match of `pattern` in `file`.
fn value(root: &Path, fs: &dyn FileSystem, file: &str, pattern: &str) -> Result<String> {
    capture(&read(root, fs, file)?, file, pattern)?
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
fn platforms(root: &Path, fs: &dyn FileSystem) -> Result<Table> {
    const FILE: &str = ".github/workflows/release-build.yml";
    let workflow: Workflow =
        oneyaml::from_str(&read(root, fs, FILE)?).with_context(|| format!("parsing {FILE}"))?;
    let job = workflow.jobs.build;
    let mut rows = Vec::new();
    let mut platforms = BTreeSet::new();
    for leg in &job.strategy.matrix.include {
        let platform = leg.platform.as_str();
        ensure!(
            platforms.insert(platform),
            "{FILE}: duplicate platform `{platform}`"
        );
        let mut parts = platform.split('-');
        let os = parts.next().unwrap_or_default();
        let arch = parts.next().unwrap_or_default();
        let libc = parts.next();
        ensure!(
            parts.next().is_none(),
            "{FILE}: unknown platform `{platform}`"
        );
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

fn languages(root: &Path, fs: &dyn FileSystem) -> Result<Table> {
    const FILE: &str = "crates/base/vlie-core/src/version.rs";
    let source = read(root, fs, FILE)?;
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

/// The toolchain `mise.toml` pins, and the oldest one that the sync tests
/// run on.
fn tools(root: &Path, fs: &dyn FileSystem) -> Result<Table> {
    const OLDEST: &str = "tests/toolchains/sync/mise.toml";
    let jdk = value(root, fs, OLDEST, r#"(?m)^java = "temurin-(\d+)"#)?;
    let gradle = value(root, fs, OLDEST, r#"(?m)^gradle = "([\d.]+)""#)?;
    let pinned = |pattern: &str| value(root, fs, "mise.toml", pattern);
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
fn minimum(root: &Path, fs: &dyn FileSystem, file: &str, pointer: &str) -> Result<String> {
    let manifest: serde_json::Value =
        serde_json::from_str(&read(root, fs, file)?).with_context(|| format!("parsing {file}"))?;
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
fn editors(root: &Path, fs: &dyn FileSystem) -> Result<Table> {
    let vscode = minimum(root, fs, "editors/vscode/package.json", "/engines/vscode")?;
    let neovim = value(
        root,
        fs,
        "editors/neovim/plugin/vlie.lua",
        r"has\('nvim-([\d.]+)'\)",
    )?;
    let coc = minimum(
        root,
        fs,
        "editors/vim/coc-vlie/package.json",
        "/engines/coc",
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
    let mut shipped = BTreeSet::new();
    for entry in fs
        .children(&root.join("editors"))
        .context("reading editors/")?
    {
        if fs.file_len(&entry.join("README.md")).is_some() {
            let name = entry
                .file_name()
                .context("an editor directory has a name")?;
            shipped.insert(name.to_string_lossy().into_owned());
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
fn editor_pages(root: &Path, fs: &dyn FileSystem) -> Result<()> {
    let summary = links(&read(root, fs, "guide/src/SUMMARY.md")?);
    let mut missing = BTreeSet::new();
    for entry in fs
        .children(&root.join("editors"))
        .context("reading editors/")?
    {
        if fs.entry_kind(&entry)? != EntryKind::Directory {
            continue;
        }
        let name = entry
            .file_name()
            .context("an editor directory has a name")?
            .to_string_lossy();
        if fs
            .file_len(&root.join(format!("guide/src/editors/{name}.md")))
            .is_none()
        {
            missing.insert(format!("no page `guide/src/editors/{name}.md`"));
        }
        let page = format!("editors/{name}.md");
        if !summary.contains(&page) {
            missing.insert(format!("`SUMMARY.md` does not list `{page}`"));
        }
        let link = format!("https://vlie.dev/editors/{name}");
        let readme = fs.read_text(&entry.join("README.md")).unwrap_or_default();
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
fn summary_pages(root: &Path, fs: &dyn FileSystem) -> Result<()> {
    let src = root.join("guide/src");
    let summary = links(&read(root, fs, "guide/src/SUMMARY.md")?);
    let mut unlisted = BTreeSet::new();
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for path in fs
            .children(&dir)
            .with_context(|| format!("reading {}", dir.display()))?
        {
            if fs.entry_kind(&path)? == EntryKind::Directory {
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
fn support_window(root: &Path, fs: &dyn FileSystem) -> Result<Table> {
    let table = section_table(&read(root, fs, "SECURITY.md")?, "Supported versions");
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
