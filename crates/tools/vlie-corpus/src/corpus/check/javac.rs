// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `javac` parse-only manifest and the comparison of Vlie's Java parse
//! verdicts against it (`REQ-8078`, `REQ-8080`).
//!
//! `corpus dump` writes the manifest offline with a JVM tool. `corpus check`
//! only reads it and never starts a JVM (`REQ-7080`).

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};

use crate::corpus::{UpstreamSource, upstream_sources};

/// A Vlie error position this many bytes (or fewer) from `javac`'s counts as
/// the same position.
pub(crate) const POSITION_TOLERANCE: u32 = 50;

/// Path prefix of every project the manifest judges.
pub(crate) const JAVA_ROOT: &str = "java/";

const MANIFEST_SCHEMA_VERSION: u32 = 1;

/// One upstream source the manifest was generated from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ManifestSource {
    pub(crate) repo: String,
    pub(crate) git_ref: String,
}

/// A file `javac` rejects while parsing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rejection {
    /// Project path relative to `tests/.cache/`, such as `java/test/.../A.java`.
    pub(crate) path: String,
    /// UTF-8 byte offset of the earliest syntax error, when `javac` gives one.
    pub(crate) position: Option<u32>,
    /// The `javac` diagnostic key of that error.
    pub(crate) key: String,
}

/// The `javac` parse-only verdict for every Java file of the pinned sources:
/// a file is accepted unless it is listed in `rejected`.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct JavacManifest {
    pub(crate) schema_version: u32,
    /// Feature release of the JDK that produced the verdicts.
    pub(crate) java_release: u32,
    /// Number of Java files the generator parsed.
    pub(crate) files: usize,
    pub(crate) sources: Vec<ManifestSource>,
    pub(crate) rejected: Vec<Rejection>,
}

/// Where Vlie and `javac` differ on a file, or that they do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum JavacOutcome {
    /// Both accept, or both reject with error positions within the tolerance.
    Agree,
    /// Vlie reports a parse error on a file `javac` accepts.
    FalsePositive,
    /// Vlie reports a parse error on a file `javac` accepts, and the file is
    /// allowlisted as intentionally invalid (`REQ-7852`).
    AllowlistedFalsePositive,
    /// Vlie reports no parse error on a file `javac` rejects.
    FalseNegative,
    /// Both reject, with first error positions more than
    /// [`POSITION_TOLERANCE`] bytes apart.
    PositionMismatch,
}

/// The comparison of one project's Vlie parse verdict with `javac`'s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct JavacComparison {
    pub(crate) outcome: JavacOutcome,
    /// First Vlie lexer or parser error offset.
    pub(crate) vlie_position: Option<u32>,
    /// First `javac` syntax error offset.
    pub(crate) javac_position: Option<u32>,
    /// The `javac` diagnostic key when `javac` rejects the file.
    pub(crate) javac_key: Option<String>,
    /// The allowlist `match` that lists the file, for an
    /// [`JavacOutcome::AllowlistedFalsePositive`].
    pub(crate) allowlist_entry: Option<String>,
}

/// What Vlie's parser concluded about one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VlieVerdict {
    /// Offset of the earliest lexer or parser error, when there is one.
    pub(crate) first_error: Option<u32>,
    /// Every such error is withheld by an allowlist entry.
    pub(crate) allowlisted: bool,
}

/// A loaded manifest, indexed by path.
#[derive(Debug, Default)]
pub(crate) struct JavacVerdicts {
    /// Number of Java files `javac` judged.
    files: usize,
    rejected: FxHashMap<String, Rejection>,
}

impl JavacManifest {
    /// Reads the manifest at `path` and validates it against `current`, the
    /// pinned upstream sources, so a manifest left behind by a moved pin fails
    /// instead of silently judging the wrong files.
    pub(crate) fn load(path: &Path) -> Result<JavacVerdicts> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read javac manifest {}", path.display()))?;
        let sources = upstream_sources("java")?;
        Self::parse(&raw, &sources)
            .map(|manifest| manifest.into_verdicts())
            .with_context(|| format!("invalid javac manifest {}", path.display()))
    }

    pub(crate) fn parse(raw: &str, current: &[UpstreamSource]) -> Result<Self> {
        let manifest: Self = serde_json::from_str(raw).context("malformed manifest JSON")?;
        if manifest.schema_version != MANIFEST_SCHEMA_VERSION {
            anyhow::bail!(
                "unsupported manifest schema_version {} (expected {MANIFEST_SCHEMA_VERSION})",
                manifest.schema_version
            );
        }
        if manifest.sources != manifest_sources(current) {
            anyhow::bail!(
                "the manifest was generated from different upstream sources than the pinned \
                 ones; run `cargo xtask corpus dump` to regenerate it"
            );
        }
        if let Some(bad) = manifest
            .rejected
            .iter()
            .find(|r| !r.path.starts_with(JAVA_ROOT) || r.key.is_empty())
        {
            anyhow::bail!("invalid manifest entry for {}", bad.path);
        }
        Ok(manifest)
    }

    pub(crate) fn new(
        java_release: u32,
        files: usize,
        current: &[UpstreamSource],
        mut rejected: Vec<Rejection>,
    ) -> Self {
        rejected.sort_by(|a, b| a.path.cmp(&b.path));
        Self {
            schema_version: MANIFEST_SCHEMA_VERSION,
            java_release,
            files,
            sources: manifest_sources(current),
            rejected,
        }
    }

    fn into_verdicts(self) -> JavacVerdicts {
        JavacVerdicts {
            files: self.files,
            rejected: self
                .rejected
                .into_iter()
                .map(|rejection| (rejection.path.clone(), rejection))
                .collect(),
        }
    }
}

fn manifest_sources(current: &[UpstreamSource]) -> Vec<ManifestSource> {
    current
        .iter()
        .map(|source| ManifestSource {
            repo: source.repo.to_string(),
            git_ref: source.git_ref.to_string(),
        })
        .collect()
}

impl JavacVerdicts {
    /// What to tell the user when a scan of the whole Java cache found
    /// another number of files than `javac` judged. A file the manifest never
    /// saw counts as accepted, so its rejection by `javac` goes unnoticed.
    pub(crate) fn coverage_warning(&self, scanned: usize) -> Option<String> {
        (scanned != self.files).then(|| {
            format!(
                "the javac manifest judges {} Java file(s), but the cache holds {scanned}; \
                 a file it does not judge counts as accepted. Run `cargo xtask corpus dump` \
                 to regenerate it",
                self.files
            )
        })
    }

    /// Compares `vlie` with the manifest for the project at `path`, or `None`
    /// for a project the manifest does not judge.
    pub(crate) fn compare(&self, path: &str, vlie: VlieVerdict) -> Option<JavacComparison> {
        if !path.starts_with(JAVA_ROOT) {
            return None;
        }
        let javac = self.rejected.get(path);
        let outcome = match (vlie.first_error, javac) {
            (None, None) => JavacOutcome::Agree,
            (None, Some(_)) => JavacOutcome::FalseNegative,
            (Some(_), None) if vlie.allowlisted => JavacOutcome::AllowlistedFalsePositive,
            (Some(_), None) => JavacOutcome::FalsePositive,
            (Some(ours), Some(theirs)) => match theirs.position {
                Some(theirs) if ours.abs_diff(theirs) > POSITION_TOLERANCE => {
                    JavacOutcome::PositionMismatch
                }
                _ => JavacOutcome::Agree,
            },
        };
        Some(JavacComparison {
            outcome,
            vlie_position: vlie.first_error,
            javac_position: javac.and_then(|r| r.position),
            javac_key: javac.map(|r| r.key.clone()),
            allowlist_entry: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn verdicts(rejected: &[(&str, Option<u32>)]) -> JavacVerdicts {
        JavacVerdicts {
            files: 0,
            rejected: rejected
                .iter()
                .map(|(path, position)| {
                    (
                        (*path).to_string(),
                        Rejection {
                            path: (*path).to_string(),
                            position: *position,
                            key: "compiler.err.expected".to_string(),
                        },
                    )
                })
                .collect(),
        }
    }

    fn vlie(first_error: Option<u32>) -> VlieVerdict {
        VlieVerdict {
            first_error,
            allowlisted: false,
        }
    }

    fn outcome(v: &JavacVerdicts, path: &str, verdict: VlieVerdict) -> JavacOutcome {
        v.compare(path, verdict).unwrap().outcome
    }

    #[test]
    fn both_accepting_agree() {
        let v = verdicts(&[]);
        assert_eq!(outcome(&v, "java/A.java", vlie(None)), JavacOutcome::Agree);
    }

    #[test]
    fn a_parse_error_on_an_accepted_file_is_a_false_positive() {
        let v = verdicts(&[]);
        assert_eq!(
            outcome(&v, "java/A.java", vlie(Some(3))),
            JavacOutcome::FalsePositive
        );
    }

    #[test]
    fn an_allowlisted_false_positive_is_never_a_false_positive() {
        let v = verdicts(&[]);
        let listed = VlieVerdict {
            first_error: Some(3),
            allowlisted: true,
        };
        assert_eq!(
            outcome(&v, "java/A.java", listed),
            JavacOutcome::AllowlistedFalsePositive
        );
    }

    #[test]
    fn no_parse_error_on_a_rejected_file_is_a_false_negative() {
        let v = verdicts(&[("java/A.java", Some(10))]);
        assert_eq!(
            outcome(&v, "java/A.java", vlie(None)),
            JavacOutcome::FalseNegative
        );
    }

    #[test]
    fn positions_within_fifty_bytes_agree_and_beyond_do_not() {
        let v = verdicts(&[("java/A.java", Some(100))]);
        for near in [50, 100, 150] {
            assert_eq!(
                outcome(&v, "java/A.java", vlie(Some(near))),
                JavacOutcome::Agree,
                "{near}"
            );
        }
        for far in [49, 151, 400] {
            assert_eq!(
                outcome(&v, "java/A.java", vlie(Some(far))),
                JavacOutcome::PositionMismatch,
                "{far}"
            );
        }
    }

    #[test]
    fn a_rejection_without_a_position_agrees_with_any_error() {
        let v = verdicts(&[("java/A.java", None)]);
        assert_eq!(
            outcome(&v, "java/A.java", vlie(Some(900))),
            JavacOutcome::Agree
        );
    }

    #[test]
    fn a_project_outside_the_java_cache_is_not_judged() {
        let v = verdicts(&[]);
        assert!(v.compare("/tmp/A.java", vlie(Some(1))).is_none());
        assert!(v.compare("kotlin/a.kt", vlie(None)).is_none());
    }

    #[test]
    fn a_manifest_of_another_number_of_files_is_reported() {
        let current = upstream_sources("java").unwrap();
        let verdicts = JavacManifest::new(25, 3, &current, vec![]).into_verdicts();
        assert_eq!(verdicts.coverage_warning(3), None);
        let warning = verdicts.coverage_warning(5).unwrap();
        assert!(warning.contains("judges 3 Java file(s)"), "{warning}");
        assert!(warning.contains("holds 5"), "{warning}");
    }

    #[test]
    fn parse_rejects_a_manifest_from_other_sources() {
        let current = upstream_sources("java").unwrap();
        let ok = JavacManifest::new(25, 3, &current, vec![]);
        let raw = serde_json::to_string(&ok).unwrap();
        assert!(JavacManifest::parse(&raw, &current).is_ok());

        let stale = raw.replace(current[0].git_ref, "0000000");
        let err = JavacManifest::parse(&stale, &current).unwrap_err();
        assert!(
            err.to_string().contains("different upstream sources"),
            "{err}"
        );
    }

    #[test]
    fn parse_rejects_malformed_and_foreign_manifests() {
        let current = upstream_sources("java").unwrap();
        assert!(JavacManifest::parse("{}", &current).is_err());
        assert!(JavacManifest::parse("[]", &current).is_err());

        let bad_path = JavacManifest::new(
            25,
            1,
            &current,
            vec![Rejection {
                path: "kotlin/a.kt".to_string(),
                position: None,
                key: "k".to_string(),
            }],
        );
        let raw = serde_json::to_string(&bad_path).unwrap();
        assert!(JavacManifest::parse(&raw, &current).is_err());
    }
}
