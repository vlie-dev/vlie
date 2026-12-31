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
        /// Optional file or directory: a path under `kotlin/` or `java/` (relative to
        /// `tests/.cache/` or `tests/.cache/`-prefixed), or any absolute path. Checks both
        /// language caches when omitted, and then fails unless they hold every pinned source.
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
    /// baseline, when a file or unit of the baseline is missing from the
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

/// An upstream repository and the files of one commit the corpus takes from it.
pub(crate) struct UpstreamSource {
    /// GitHub repo (owner/repo).
    pub(crate) repo: &'static str,
    /// Short name for namespacing under the cache dir. Empty = no prefix.
    pub(crate) name: &'static str,
    /// The release tag `commit` is known by, or `commit` itself. A label for
    /// messages and the `javac` manifest: nothing is fetched by it.
    pub(crate) git_ref: &'static str,
    /// The full hash of the pinned commit, the only revision ever fetched.
    pub(crate) commit: &'static str,
    /// Directories within the repo to fetch.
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
                git_ref: "db008b3396628199168463ea44de5402b936736e",
                commit: "db008b3396628199168463ea44de5402b936736e",
                paths: &[
                    "test/langtools/tools/javac",
                    "test/langtools/jdk",
                    "test/jdk/java",
                    "test/jdk/javax",
                    "test/jdk/sun",
                    "test/jdk/com",
                    "test/lib-test",
                ],
                extension: "java",
            },
            UpstreamSource {
                repo: "junit-team/junit5",
                name: "junit5",
                git_ref: "r5.11.0",
                commit: "6b8e42b7a7d1606962341a61941c60b045646278",
                paths: &[
                    "jupiter-tests/src/test/java",
                    "documentation/src/test/java",
                    "documentation/src/test/java21",
                ],
                extension: "java",
            },
            UpstreamSource {
                repo: "google/guava",
                name: "guava",
                git_ref: "v33.2.0",
                commit: "73856da06403d5d087007d3924c168c822dea23c",
                paths: &["guava-tests/test"],
                extension: "java",
            },
            UpstreamSource {
                repo: "spring-projects/spring-boot",
                name: "spring-boot",
                git_ref: "v3.3.0",
                commit: "a25e1ebe41bc02c5e7341ed1464d61c496cffe7c",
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
            git_ref: "v2.4.0",
            commit: "add726ca8c82922b6ab4cb2a27ae738d6a780817",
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

    /// REQ-8120: a source is fetched by a full commit hash, never by a tag or
    /// branch that can move.
    #[test]
    fn every_source_is_pinned_to_a_full_commit_hash() {
        for source in all_sources() {
            let commit = source.commit;
            assert!(
                commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
                "{} pins {commit:?}, which is not a full commit hash",
                source.repo
            );
        }
    }
}
