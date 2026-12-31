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
pub(crate) const JDK_MAJORS: &[u32] = &[8, 11, 17, 21, 24, 25, 26, 27];

/// The distributions mise installs a JDK from, in order: Temurin, the vendor
/// guava's toolchain names, then Zulu for a major Temurin builds none of for
/// the platform, as it builds no 8 for macOS on Apple silicon.
const VENDORS: &[&str] = &["temurin", "zulu"];

/// Gradle 8 distributions tried in order for builds whose plugins depend
/// on APIs removed by Gradle 9, including versioned Gradle 9 wrappers.
pub(crate) const GRADLE_8_TOOLS: &[&str] = &["gradle@8.14.2", "gradle@8"];

/// A JDK installed for a toolchain entry.
#[derive(Clone, Debug)]
struct Jdk {
    major: u32,
    vendor: &'static str,
    home: PathBuf,
}

/// Install [`JDK_MAJORS`] and Gradle 8, then merge the JDKs into `~/.m2/toolchains.xml`.
pub(crate) fn run() -> Result<()> {
    let mut jdks = Vec::with_capacity(JDK_MAJORS.len());
    for &major in JDK_MAJORS {
        let vendor = first_installed(major, |tool| {
            println!("Installing {tool} through mise...");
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
        match home_major(&home) {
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
        println!("Installing {tool} through mise...");
        Command::new("mise")
            .args(["install", tool])
            .status()
            .is_ok_and(|status| status.success())
    })
    .with_context(|| {
        format!("mise installed Gradle 8 from none of {GRADLE_8_TOOLS:?}; is mise installed?")
    })?;
    let gradle_home = mise_where(gradle_tool)?;
    println!("Installed {gradle_tool} at {}", gradle_home.display());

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
        println!(
            "{} names a Java {} at {}, which doesn't exist; the new entry comes first",
            path.display(),
            stale.0,
            stale.1
        );
    }
    if merged.added.is_empty() {
        println!(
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
        println!("Kept the original as {}", backup.display());
    }
    std::fs::write(&path, merged.text).with_context(|| format!("writing {}", path.display()))?;
    println!(
        "Added Java {:?} to {}",
        merged.added.iter().map(|j| j.major).collect::<Vec<_>>(),
        path.display()
    );
    Ok(())
}

/// The first of [`VENDORS`] whose JDK `major` `install` installs, given the
/// mise tool name, or `None` when none does.
fn first_installed(major: u32, mut install: impl FnMut(&str) -> bool) -> Option<&'static str> {
    VENDORS
        .iter()
        .copied()
        .find(|vendor| install(&format!("java@{vendor}-{major}")))
}

/// The first of [`GRADLE_8_TOOLS`] that `install` installs, or `None` when none
/// succeeds.
fn first_installed_gradle(mut install: impl FnMut(&str) -> bool) -> Option<&'static str> {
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
    Ok(PathBuf::from(
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
    ))
}

/// The major version of the JDK at `home`, from its `release` file.
fn home_major(home: &Path) -> Option<u32> {
    let release = std::fs::read_to_string(home.join("release")).ok()?;
    release_major(&release)
}

/// The major version a JDK `release` file's `JAVA_VERSION` names: `17` for
/// `"17.0.13"`, `8` for `"1.8.0_402"`.
fn release_major(release: &str) -> Option<u32> {
    let value = release
        .lines()
        .find_map(|l| l.strip_prefix("JAVA_VERSION="))?
        .trim()
        .trim_matches('"');
    let mut parts = value.split(['.', '_', '+', '-']);
    match parts.next()?.parse().ok()? {
        1 => parts.next()?.parse().ok(),
        major => Some(major),
    }
}

/// The outcome of merging JDK entries into a `toolchains.xml`.
#[derive(Debug)]
struct Merged {
    /// The file's new text.
    text: String,
    /// The JDKs given an entry.
    added: Vec<Jdk>,
    /// Existing entries naming a JDK home that doesn't exist, by version and
    /// home. They're kept, because the file is the user's.
    stale: Vec<(String, String)>,
}

/// `existing` with an entry for each of `jdks` whose version no existing
/// `jdk` toolchain provides with a home that `exists`. New entries go first,
/// so Maven, which takes the first entry that matches, picks one over a stale
/// entry of the same version; every byte of `existing` is kept.
fn merge(existing: Option<&str>, jdks: &[Jdk], exists: impl Fn(&Path) -> bool) -> Result<Merged> {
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

    let added: Vec<Jdk> = jdks
        .iter()
        .filter(|jdk| !provided.contains(&jdk.major.to_string()))
        .cloned()
        .collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn jdks() -> Vec<Jdk> {
        vec![
            Jdk {
                major: 17,
                vendor: "temurin",
                home: PathBuf::from("/m/17"),
            },
            Jdk {
                major: 21,
                vendor: "temurin",
                home: PathBuf::from("/m/21"),
            },
        ]
    }

    /// REQ-7053, BUG-0988: a major the first vendor can't install comes from
    /// the next, as JDK 8 comes from Zulu on macOS on Apple silicon, where
    /// Temurin builds none.
    #[test]
    fn a_major_the_first_vendor_lacks_comes_from_the_next() {
        let mut tried = Vec::new();
        let vendor = first_installed(8, |tool| {
            tried.push(tool.to_string());
            tool != "java@temurin-8"
        });
        assert_eq!(vendor, Some("zulu"));
        assert_eq!(tried, ["java@temurin-8", "java@zulu-8"]);
        assert_eq!(first_installed(17, |_| true), Some("temurin"));
        assert_eq!(first_installed(9, |_| false), None);
    }

    /// REQ-7053, BUG-0988: each entry names the vendor its JDK came from, so
    /// a build that asks for a vendor matches only the JDK that has it.
    #[test]
    fn an_entry_names_its_jdks_vendor() {
        let zulu = [Jdk {
            major: 8,
            vendor: "zulu",
            home: PathBuf::from("/m/8"),
        }];
        let merged = merge(None, &zulu, |_| true).unwrap();
        assert!(
            merged
                .text
                .contains("<provides><version>8</version><vendor>zulu</vendor></provides>"),
            "{}",
            merged.text
        );
    }

    /// REQ-7053, BUG-0988: the versions installed cover every version a
    /// corpus build's toolchain asks for, as measured on the corpus at the
    /// commits `projects.rs` pins: 8 (httpcomponents-client,
    /// httpcomponents-core, reactor-core), 11 (pcap4j's `[9,12)`,
    /// concurrency-limits, testcontainers-java), 24 (error-prone's compiler,
    /// junit-pioneer) and the rest.
    #[test]
    fn every_version_a_corpus_build_asks_for_is_installed() {
        for major in [8, 11, 17, 21, 24, 25, 26, 27] {
            assert!(JDK_MAJORS.contains(&major), "{major} is missing");
        }
    }

    fn versions(merged: &Merged) -> Vec<u32> {
        merged.added.iter().map(|j| j.major).collect()
    }

    #[test]
    fn a_missing_file_is_written_with_every_jdk() {
        let merged = merge(None, &jdks(), |_| true).unwrap();
        assert_eq!(versions(&merged), [17, 21]);
        let doc = roxmltree::Document::parse(&merged.text).unwrap();
        let homes: Vec<&str> = doc
            .descendants()
            .filter(|n| n.has_tag_name("jdkHome"))
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(homes, ["/m/17", "/m/21"]);
    }

    /// A version the user already names with a JDK that exists keeps the
    /// user's entry alone, and the user's other content stays byte for byte.
    #[test]
    fn a_users_entry_for_a_version_is_kept_and_not_duplicated() {
        let user = "<?xml version=\"1.0\"?>\n<!-- mine -->\n<toolchains xmlns=\"http://maven.apache.org/TOOLCHAINS/1.1.0\">\n  <toolchain>\n    <type>jdk</type>\n    <provides><version>17</version><vendor>zulu</vendor></provides>\n    <configuration><jdkHome>/opt/zulu17</jdkHome></configuration>\n  </toolchain>\n  <toolchain><type>netbeans</type></toolchain>\n</toolchains>\n";
        let merged = merge(Some(user), &jdks(), |_| true).unwrap();
        assert_eq!(versions(&merged), [21]);
        assert!(!merged.text.contains("/m/17"));
        let added = "\n  <toolchain>\n    <type>jdk</type>\n    <provides><version>21</version><vendor>temurin</vendor></provides>\n    <configuration><jdkHome>/m/21</jdkHome></configuration>\n  </toolchain>\n";
        assert_eq!(merged.text.replacen(added, "", 1), user);
    }

    /// An entry whose JDK is gone is kept, reported, and shadowed by a new
    /// entry placed before it, because Maven takes the first match.
    #[test]
    fn a_stale_entry_is_reported_and_shadowed() {
        let user = "<toolchains><toolchain><type>jdk</type><provides><version>21</version></provides><configuration><jdkHome>/gone/21</jdkHome></configuration></toolchain></toolchains>";
        let merged = merge(Some(user), &jdks(), |p| !p.starts_with("/gone")).unwrap();
        assert_eq!(versions(&merged), [17, 21]);
        assert_eq!(merged.stale, [("21".to_string(), "/gone/21".to_string())]);
        assert!(merged.text.contains("/gone/21"));
        assert!(merged.text.find("/m/21").unwrap() < merged.text.find("/gone/21").unwrap());
    }

    #[test]
    fn a_file_naming_every_version_is_left_unchanged() {
        let user = "<toolchains>\n<toolchain><type>jdk</type><provides><version>17</version></provides><configuration><jdkHome>/a</jdkHome></configuration></toolchain>\n<toolchain><type>jdk</type><provides><version>21</version></provides><configuration><jdkHome>/b</jdkHome></configuration></toolchain>\n</toolchains>\n";
        let merged = merge(Some(user), &jdks(), |_| true).unwrap();
        assert!(merged.added.is_empty());
        assert_eq!(merged.text, user);
    }

    #[test]
    fn an_empty_element_gets_children() {
        let merged = merge(Some("<toolchains/>\n"), &jdks(), |_| true).unwrap();
        let doc = roxmltree::Document::parse(&merged.text).unwrap();
        assert_eq!(
            doc.root_element()
                .children()
                .filter(|n| n.has_tag_name("toolchain"))
                .count(),
            2
        );
    }

    /// The start tag ends at its own `>`, not at one inside an attribute, and
    /// an empty element closes with the name it opened with.
    #[test]
    fn entries_go_after_the_whole_start_tag() {
        for user in [
            "<toolchains note=\"a>b\">\r\n</toolchains>\r\n",
            "<toolchains note='a>b'/>",
            "<t:toolchains xmlns:t=\"urn:t\"/>",
            "<!-- <toolchains> -->\n<toolchains\n  a=\"/\" ></toolchains>",
        ] {
            let merged = merge(Some(user), &jdks(), |_| true).unwrap();
            let doc = roxmltree::Document::parse(&merged.text)
                .unwrap_or_else(|e| panic!("{user}: {e}\n{}", merged.text));
            let root = doc.root_element();
            let added = root.children().filter(|n| n.has_tag_name("toolchain"));
            assert_eq!(added.count(), 2, "{}", merged.text);
            let before = roxmltree::Document::parse(user).unwrap();
            let attributes = |node: roxmltree::Node<'_, '_>| -> Vec<String> {
                node.attributes().map(|a| a.value().to_string()).collect()
            };
            assert_eq!(attributes(root), attributes(before.root_element()));
        }
    }

    /// A comment inside a value doesn't hide the entry that holds it.
    #[test]
    fn a_commented_entry_still_provides_its_version() {
        let user = "<toolchains><toolchain><type><!-- t -->jdk</type><provides><version><!-- LTS --> 17 </version></provides><configuration><jdkHome><!-- h -->/opt/17</jdkHome></configuration></toolchain></toolchains>";
        let merged = merge(Some(user), &jdks(), |_| true).unwrap();
        assert_eq!(versions(&merged), [21]);
    }

    #[test]
    fn a_file_that_is_no_toolchains_file_is_refused() {
        assert!(merge(Some("<settings/>"), &jdks(), |_| true).is_err());
        assert!(merge(Some("<toolchains>"), &jdks(), |_| true).is_err());
    }

    /// REQ-7053: Gradle 8.14.2 is tried first through mise and falls back to
    /// `gradle@8` when the pinned patch cannot be installed.
    #[test]
    fn gradle_8_toolchain_tries_pinned_version_then_major_fallback() {
        let mut tried = Vec::new();
        let chosen = first_installed_gradle(|tool| {
            tried.push(tool.to_string());
            tool != "gradle@8.14.2"
        });
        assert_eq!(chosen, Some("gradle@8"));
        assert_eq!(tried, ["gradle@8.14.2", "gradle@8"]);
        assert_eq!(first_installed_gradle(|_| true), Some("gradle@8.14.2"));
        assert_eq!(first_installed_gradle(|_| false), None);
    }

    #[test]
    fn a_release_file_gives_its_major_version() {
        assert_eq!(
            release_major("IMPLEMENTOR=\"x\"\nJAVA_VERSION=\"17.0.13\"\n"),
            Some(17)
        );
        assert_eq!(release_major("JAVA_VERSION=\"1.8.0_402\""), Some(8));
        assert_eq!(release_major("JAVA_VERSION=\"27\""), Some(27));
        assert_eq!(release_major("JAVA_VERSION=\"26-ea\""), Some(26));
        assert_eq!(release_major("OTHER=1"), None);
    }
}
