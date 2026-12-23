// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Manage upstream source corpora and run full corpus checks.
//!
//! Workflow:
//!   cargo xtask corpus download all
//!   cargo xtask corpus check
//!   cargo xtask corpus check kotlin/compiler/testData
//!   cargo xtask corpus check java/test/langtools/tools/javac/File.java

use anyhow::Result;
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};

use download::download;

pub(crate) mod check;
pub(crate) mod check_common;
pub(crate) mod compare;
pub(crate) mod download;
pub(crate) mod dump;
pub(crate) mod toolchains;

/// Arguments for the corpus command.
#[derive(Args)]
pub struct CorpusArgs {
    #[command(subcommand)]
    pub action: CorpusAction,
}

#[derive(Subcommand)]
pub enum CorpusAction {
    /// Download upstream source corpora to local cache.
    Download {
        /// Language: java, kotlin, all.
        #[arg(default_value = "all")]
        lang: String,
    },
    /// Run lexer/parser/syntax analysis/roundtrip/structural/HIR checks on all corpora.
    Check {
        /// Optional file or directory under `kotlin/` or `java/` (relative to `tests/.cache/`,
        /// `tests/.cache/`-prefixed, or an absolute path inside those cache roots). Checks both
        /// language caches when omitted.
        path: Option<PathBuf>,
        /// Detailed JSON report path.
        #[arg(long, default_value = "tests/.cache/corpus-report.json")]
        json_out: PathBuf,
        /// Directory that receives the source, reconstructed text, and failure
        /// messages of every unit whose tree fails a check.
        #[arg(long, default_value = "tests/.cache/corpus-failures")]
        failures_dir: PathBuf,
    },
    /// Write the offline `javac` parse-only manifest for the cached Java corpus.
    ///
    /// Runs `tools/javac-parse-manifest/JavacParseManifest.java` on the `java`
    /// on `PATH`, so it needs a JDK. `corpus check` reads the result and never
    /// starts a JVM. Regenerate it whenever a pinned Java source moves.
    Dump {
        /// Manifest path.
        #[arg(long, default_value = check::JAVAC_MANIFEST_PATH)]
        out: PathBuf,
    },
    /// Compare two `corpus-report.json` files.
    ///
    /// Fails when any unit fails in the candidate that did not fail in the
    /// baseline, when a unit that failed in the baseline is missing from the
    /// candidate, or when the mismatch count is not lower than the baseline's.
    /// Two reports without any mismatch pass.
    Compare {
        /// Report written before the change.
        baseline: PathBuf,
        /// Report written after the change.
        candidate: PathBuf,
    },
    /// Install corpus JDKs and Gradle 8 through mise, then merge JDKs into
    /// `~/.m2/toolchains.xml`.
    ///
    /// Try gradle@8.14.2 first and gradle@8 if installation fails. If neither
    /// installs or mise cannot locate the installed distribution, exit with
    /// an error before changing Maven toolchains.
    Toolchains,
}

/// An immutable revision of an upstream repository.
///
/// The kind picks the archive URL, so a tag is fetched only through
/// `refs/tags/` and a branch name of the same spelling fails to download.
#[derive(Clone, Copy)]
pub(crate) enum Pin {
    /// A release tag.
    Tag(&'static str),
    /// A full 40-digit commit SHA.
    Commit(&'static str),
}

impl Pin {
    /// The tag name or commit SHA.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Pin::Tag(name) | Pin::Commit(name) => name,
        }
    }

    /// The GitHub source archive of `repo` at this revision.
    pub(crate) fn archive_url(self, repo: &str) -> String {
        match self {
            Pin::Tag(tag) => format!("https://github.com/{repo}/archive/refs/tags/{tag}.tar.gz"),
            Pin::Commit(sha) => format!("https://github.com/{repo}/archive/{sha}.tar.gz"),
        }
    }
}

/// Upstream source definitions.
pub(crate) struct UpstreamSource {
    /// GitHub repo (owner/repo).
    pub(crate) repo: &'static str,
    /// Short name for namespacing under the cache dir. Empty = no prefix.
    pub(crate) name: &'static str,
    /// The release tag or commit the files are fetched at, never a branch.
    pub(crate) pin: Pin,
    /// Paths within the repo to fetch.
    pub(crate) paths: &'static [&'static str],
    /// File extension to match.
    pub(crate) extension: &'static str,
}

/// Return the list of upstream sources for a language.
pub(crate) fn upstream_sources(lang: &str) -> Result<Vec<UpstreamSource>> {
    match lang {
        "java" => Ok(vec![
            UpstreamSource {
                repo: "openjdk/jdk",
                name: "",
                // A commit of `master`, because the branch moves under the
                // allowlists that name its files.
                pin: Pin::Commit("db008b3396628199168463ea44de5402b936736e"),
                paths: &[
                    "test/langtools/tools/javac",
                    "test/langtools/jdk",
                    "test/jdk/java",
                    "test/jdk/sun",
                    "test/jdk/com",
                    "test/lib-test",
                ],
                extension: "java",
            },
            UpstreamSource {
                repo: "junit-team/junit5",
                name: "junit5",
                pin: Pin::Tag("r5.11.0"),
                paths: &["jupiter-tests/src/test/java", "documentation/src/test/java"],
                extension: "java",
            },
            UpstreamSource {
                repo: "google/guava",
                name: "guava",
                pin: Pin::Tag("v33.2.0"),
                paths: &["guava-tests/test"],
                extension: "java",
            },
            UpstreamSource {
                repo: "spring-projects/spring-boot",
                name: "spring-boot",
                pin: Pin::Tag("v3.3.0"),
                paths: &[
                    "spring-boot-project/spring-boot/src/test/java",
                    "spring-boot-project/spring-boot-autoconfigure/src/test/java",
                ],
                extension: "java",
            },
        ]),
        "kotlin" => Ok(vec![UpstreamSource {
            repo: "JetBrains/kotlin",
            name: "",
            pin: Pin::Tag("v2.4.0"),
            paths: &["compiler/testData"],
            extension: "kt",
        }]),
        other => anyhow::bail!("upstream source not configured for: {other}"),
    }
}

pub(crate) fn cache_dir(lang: &str) -> PathBuf {
    Path::new("tests").join(".cache").join(lang)
}

/// Run the corpus command.
pub fn run(args: CorpusArgs) -> Result<()> {
    match args.action {
        CorpusAction::Download { lang } => {
            if lang == "all" {
                download("java")?;
                download("kotlin")?;
                Ok(())
            } else {
                download(&lang)
            }
        }
        CorpusAction::Dump { out } => dump::dump(&out),
        CorpusAction::Check {
            path,
            json_out,
            failures_dir,
        } => check::check(path.as_deref(), &json_out, &failures_dir),
        CorpusAction::Compare {
            baseline,
            candidate,
        } => compare::run(&baseline, &candidate),
        CorpusAction::Toolchains => toolchains::run(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_sources() -> Vec<UpstreamSource> {
        ["java", "kotlin"]
            .into_iter()
            .flat_map(|lang| upstream_sources(lang).unwrap())
            .collect()
    }

    #[test]
    fn every_commit_pin_is_a_full_sha() {
        for source in all_sources() {
            if let Pin::Commit(sha) = source.pin {
                assert!(
                    sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
                    "{} pins {sha:?}, which is not a full commit SHA",
                    source.repo
                );
            }
        }
    }

    #[test]
    fn a_tag_downloads_only_through_the_tag_namespace() {
        assert_eq!(
            Pin::Tag("v2.4.0").archive_url("o/r"),
            "https://github.com/o/r/archive/refs/tags/v2.4.0.tar.gz"
        );
        assert_eq!(
            Pin::Commit("0123456789012345678901234567890123456789").archive_url("o/r"),
            "https://github.com/o/r/archive/0123456789012345678901234567890123456789.tar.gz"
        );
    }

    #[test]
    fn the_kotlin_corpus_is_pinned_to_a_release_tag() {
        let sources = upstream_sources("kotlin").unwrap();
        assert!(matches!(sources[0].pin, Pin::Tag("v2.4.0")));
    }
}
