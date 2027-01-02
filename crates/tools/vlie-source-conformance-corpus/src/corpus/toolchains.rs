// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask corpus toolchains`: install corpus JDKs and Gradle 8
//! through mise, then register the JDKs in Maven's
//! `~/.m2/toolchains.xml`.
//!
//! A Gradle build finds a toolchain among the JDKs `vlie sync` advertises
//! from mise's install directory; a Maven build that binds
//! `maven-toolchains-plugin` finds one only in `toolchains.xml`, and without
//! it fails before the model is read (error-prone read 13 archives without
//! it, 227 with it). The file belongs to the user, so an existing one is
//! merged, never replaced: an entry is added only for a version no existing
//! entry provides with a JDK that exists, and the original is kept beside it.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

/// The Java versions the corpus builds ask a toolchain for: Maven toolchains
/// (httpcomponents-client and httpcomponents-core 8 and 17, pcap4j
/// `[9,12)`, error-prone 25, guava 27), Maven compiler toolchains
/// (error-prone 21 and 24), Gradle toolchains (reactor-core 8,
/// concurrency-limits and testcontainers-java 11, junit-framework 17,
/// elasticsearch 21, junit-pioneer 24, nullaway 27) and Gradle daemon JVMs
/// (caffeine and rxjava 26).
pub const JDK_MAJORS: &[u32] = &[8, 11, 17, 21, 24, 25, 26, 27];

/// The distributions mise installs a JDK from, in order: Temurin, the vendor
/// guava's toolchain names, then Zulu for a major Temurin builds none of for
/// the platform, as it builds no 8 for macOS on Apple silicon.
const VENDORS: &[&str] = &["temurin", "zulu"];

/// Gradle 8 distributions tried in order for builds whose plugins depend
/// on APIs removed by Gradle 9, including versioned Gradle 9 wrappers.
pub(crate) const GRADLE_8_TOOLS: &[&str] = &["gradle@8.14.2", "gradle@8"];

/// A JDK installed for a toolchain entry.
#[derive(Clone, Debug)]
pub struct Jdk {
    pub major: u32,
    pub vendor: &'static str,
    pub home: PathBuf,
}

/// Install [`JDK_MAJORS`] and Gradle 8, then merge the JDKs into `~/.m2/toolchains.xml`.
pub(crate) fn run() -> Result<()> {
    let mut jdks = Vec::with_capacity(JDK_MAJORS.len());
    for &major in JDK_MAJORS {
        let vendor = first_installed(major, |tool| {
            let _ = writeln!(std::io::stdout(), "Installing {tool} through mise...");
            Command::new("mise")
                .args(["install", tool])
                .status()
                .is_ok_and(|status| status.success())
        })
        .with_context(|| {
            format!("mise installed Java {major} from none of {VENDORS:?}; is mise installed?")
        })?;
        let tool = format!("java@{vendor}-{major}");
        let home = mise_where(&tool)?;
        match vlie_runtime::jdk_feature_version(&home) {
            Some(found) if found == major => jdks.push(Jdk {
                major,
                vendor,
                home,
            }),
            found => bail!(
                "{} is Java {found:?}, not the {major} mise was asked for",
                home.display()
            ),
        }
    }

    let gradle_tool = first_installed_gradle(|tool| {
        let _ = writeln!(std::io::stdout(), "Installing {tool} through mise...");
        Command::new("mise")
            .args(["install", tool])
            .status()
            .is_ok_and(|status| status.success())
    })
    .with_context(|| {
        format!("mise installed Gradle 8 from none of {GRADLE_8_TOOLS:?}; is mise installed?")
    })?;
    let gradle_home = mise_where(gradle_tool)?;
    let _ = writeln!(
        std::io::stdout(),
        "Installed {gradle_tool} at {}",
        gradle_home.display()
    );

    let home = std::env::var_os("HOME").context("HOME is not set")?;
    let path = Path::new(&home).join(".m2").join("toolchains.xml");
    let existing = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let merged = merge(existing.as_deref(), &jdks, |p| p.join("bin").is_dir())
        .with_context(|| format!("merging into {}", path.display()))?;
    for stale in &merged.stale {
        let _ = writeln!(
            std::io::stdout(),
            "{} names a Java {} at {}, which doesn't exist; the new entry comes first",
            path.display(),
            stale.0,
            stale.1
        );
    }
    if merged.added.is_empty() {
        let _ = writeln!(
            std::io::stdout(),
            "{} already names a JDK for every version: {JDK_MAJORS:?}",
            path.display()
        );
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if existing.is_some() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let backup = path.with_extension(format!("xml.{stamp}.bak"));
        std::fs::copy(&path, &backup)
            .with_context(|| format!("keeping the original as {}", backup.display()))?;
        let _ = writeln!(
            std::io::stdout(),
            "Kept the original as {}",
            backup.display()
        );
    }
    std::fs::write(&path, merged.text).with_context(|| format!("writing {}", path.display()))?;
    let _ = writeln!(
        std::io::stdout(),
        "Added Java {:?} to {}",
        merged.added.iter().map(|j| j.major).collect::<Vec<_>>(),
        path.display()
    );
    Ok(())
}

/// The first of `VENDORS` whose JDK `major` `install` installs, given the
/// mise tool name, or `None` when none does.
pub fn first_installed(major: u32, mut install: impl FnMut(&str) -> bool) -> Option<&'static str> {
    VENDORS
        .iter()
        .copied()
        .find(|vendor| install(&format!("java@{vendor}-{major}")))
}

/// The first of `GRADLE_8_TOOLS` that `install` installs, or `None` when none
/// succeeds.
pub fn first_installed_gradle(mut install: impl FnMut(&str) -> bool) -> Option<&'static str> {
    GRADLE_8_TOOLS.iter().copied().find(|tool| install(tool))
}

/// The install directory mise reports for `tool`.
fn mise_where(tool: &str) -> Result<PathBuf> {
    let output = Command::new("mise")
        .args(["where", tool])
        .output()
        .context("running mise where")?;
    if !output.status.success() {
        bail!(
            "`mise where {tool}` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if path.is_empty() {
        bail!("`mise where {tool}` returned an empty path");
    }
    Ok(PathBuf::from(path))
}

/// The outcome of merging JDK entries into a `toolchains.xml`.
#[derive(Debug)]
pub struct Merged {
    /// The file's new text.
    pub text: String,
    /// The JDKs given an entry.
    pub added: Vec<Jdk>,
    /// Existing entries naming a JDK home that doesn't exist, by version and
    /// home. They're kept, because the file is the user's.
    pub stale: Vec<(String, String)>,
}

/// `existing` with an entry for each of `jdks` whose version no existing
/// `jdk` toolchain provides with a home that `exists`. New entries go first,
/// so Maven, which takes the first entry that matches, picks one over a stale
/// entry of the same version; every byte of `existing` is kept.
pub fn merge(
    existing: Option<&str>,
    jdks: &[Jdk],
    exists: impl Fn(&Path) -> bool,
) -> Result<Merged> {
    let mut provided: Vec<String> = Vec::new();
    let mut stale = Vec::new();
    if let Some(text) = existing {
        let doc = roxmltree::Document::parse(text).context("not well-formed XML")?;
        let root = doc.root_element();
        if root.tag_name().name() != "toolchains" {
            bail!(
                "the root element is <{}>, not <toolchains>",
                root.tag_name().name()
            );
        }
        for toolchain in root.children().filter(|n| n.has_tag_name("toolchain")) {
            let child_text = |parent: roxmltree::Node<'_, '_>, name: &str| {
                // Every text child, because a comment splits a value.
                let element = parent.children().find(|n| n.has_tag_name(name))?;
                let texts = element.children().filter(|n| n.is_text());
                let value: String = texts.filter_map(|n| n.text()).collect();
                let value = value.trim();
                (!value.is_empty()).then(|| value.to_string())
            };
            if child_text(toolchain, "type").as_deref() != Some("jdk") {
                continue;
            }
            let version = toolchain
                .children()
                .find(|n| n.has_tag_name("provides"))
                .and_then(|p| child_text(p, "version"));
            let home = toolchain
                .children()
                .find(|n| n.has_tag_name("configuration"))
                .and_then(|c| child_text(c, "jdkHome"));
            if let (Some(version), Some(home)) = (version, home) {
                if exists(Path::new(&home)) {
                    provided.push(version);
                } else {
                    stale.push((version, home));
                }
            }
        }
    }

    let mut added = Vec::new();
    for jdk in jdks {
        let version = jdk.major.to_string();
        if !provided.contains(&version) {
            provided.push(version);
            added.push(jdk.clone());
        }
    }
    let entries: String = added
        .iter()
        .map(|jdk| {
            format!(
                "  <toolchain>\n    <type>jdk</type>\n    <provides><version>{}</version><vendor>{}</vendor></provides>\n    <configuration><jdkHome>{}</jdkHome></configuration>\n  </toolchain>\n",
                jdk.major,
                jdk.vendor,
                escape(&jdk.home.display().to_string())
            )
        })
        .collect();

    let text = match existing {
        None => format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<toolchains>\n{entries}</toolchains>\n"
        ),
        Some(text) if added.is_empty() => text.to_string(),
        Some(text) => insert_first(text, &entries)?,
    };
    Ok(Merged { text, added, stale })
}

/// `text` with `entries` placed as the first children of its `<toolchains>`
/// element.
fn insert_first(text: &str, entries: &str) -> Result<String> {
    let doc = roxmltree::Document::parse(text)?;
    let root = doc.root_element();
    let range = root.range();
    let element = &text[range.clone()];
    let open_end = start_tag_end(element).context("the <toolchains> start tag never closes")?;
    let merged = if let Some(open) = element[..open_end].strip_suffix('/') {
        // `<toolchains/>`: no children to put the entries before.
        let name = open[1..]
            .split(char::is_whitespace)
            .next()
            .unwrap_or("toolchains");
        format!(
            "{}{}>\n{entries}</{name}>{}",
            &text[..range.start],
            open.trim_end(),
            &text[range.end..]
        )
    } else {
        let at = range.start + open_end + 1;
        format!("{}\n{entries}{}", &text[..at], &text[at..])
    };
    // The file is the user's, so nothing is written that isn't XML any more.
    roxmltree::Document::parse(&merged).context("adding the entries breaks the file")?;
    Ok(merged)
}

/// The offset of the `>` that ends the start tag `element` begins with. An
/// attribute's value can hold a `>` too.
fn start_tag_end(element: &str) -> Option<usize> {
    let mut quote = None;
    for (offset, c) in element.char_indices() {
        match (quote, c) {
            (None, '>') => return Some(offset),
            (None, '"' | '\'') => quote = Some(c),
            (Some(open), _) if open == c => quote = None,
            _ => {}
        }
    }
    None
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
