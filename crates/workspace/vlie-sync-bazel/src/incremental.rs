// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reuse resolved target metadata across compatible Bazel syncs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::model::AspectTarget;
use super::{BazelInfo, write_if_changed};
use vlie_sync_core::model_file::load_project_config;
use vlie_sync_core::options::{BuildTool, SyncError, SyncOptions};
use vlie_sync_core::tool;

const CACHE_PATH: &str = ".vlie/bazel-targets.json";

/// Whether a sync may reuse an earlier extraction.
#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum Mode {
    Incremental,
    Full,
}

/// Identity of the inputs a resolved target cache describes.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Snapshot {
    version: String,
    root: PathBuf,
    execution_root: PathBuf,
    major_version: Option<u32>,
    settings: Option<String>,
    offline: bool,
    environment_digest: String,
    hashes: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct Cache {
    snapshot: Snapshot,
    targets: Vec<AspectTarget>,
}

/// Affected rules and the previously resolved targets they replace.
pub(super) struct Delta {
    /// Explicit Bazel labels to pass to the non-propagating aspect.
    pub(super) labels: Vec<String>,
    packages: BTreeSet<String>,
    previous: Vec<AspectTarget>,
}

impl Delta {
    /// Retain the unaffected metadata and discard obsolete affected targets.
    pub(super) fn merge(self, mut targets: Vec<AspectTarget>) -> Vec<AspectTarget> {
        let labels: BTreeSet<&str> = self.labels.iter().map(String::as_str).collect();
        targets.extend(self.previous.into_iter().filter(|target| {
            !labels.contains(target.label.as_str()) && !self.packages.contains(&target.package)
        }));
        targets
    }
}

impl Snapshot {
    /// Identify the current extraction inputs.
    pub(super) fn new(
        root: &Path,
        options: &SyncOptions,
        info: &BazelInfo,
        hashes: &BTreeMap<String, String>,
    ) -> Self {
        Self {
            version: format!(
                "1-{}-{}-{}",
                vlie_sync_core::MODEL_FEATURES,
                env!("CARGO_PKG_VERSION"),
                blake3::hash(super::BUNDLED_ASPECT_BODY.as_bytes())
            ),
            root: root.to_path_buf(),
            // The snapshot owns the execution root after the info query ends.
            execution_root: info.execution_root.clone(),
            major_version: info.major_version,
            settings: options.settings_digest(),
            offline: options.offline,
            environment_digest: options.sync_environment().digest(),
            // Persist the pre-extraction digests alongside the resolved targets.
            hashes: hashes.clone(),
        }
    }

    /// Query the affected rule set when the published snapshot can be reused.
    pub(super) fn plan(
        &self,
        bazel: &Path,
        root: &Path,
        options: &SyncOptions,
        patterns: &[&str],
    ) -> Result<Option<Delta>, SyncError> {
        let Some(cache) = self.compatible_cache(root, options) else {
            return Ok(None);
        };
        let Some(changed_files) = self.changed_files(&cache.snapshot) else {
            return Ok(None);
        };
        let Some(scope) = scope_expression(patterns) else {
            return Ok(None);
        };
        let query = ImpactQuery {
            bazel,
            root,
            options,
        };
        let Some(packages) = query.packages(&changed_files)? else {
            return Ok(None);
        };
        let Some(impact) = impact_expression(&packages) else {
            return Ok(None);
        };
        // Loading-phase reverse dependencies cannot establish the consumers
        // of a changed registered toolchain or runtime.
        if !query.empty(&format!("kind(\"toolchain|java_runtime\", {impact})"))? {
            return Ok(None);
        }
        let cached_labels: BTreeSet<&str> = cache
            .targets
            .iter()
            .map(|target| target.label.as_str())
            .collect();
        if !options.settings.bazel.targets.is_empty()
            && !query.direct_scope(&scope, &impact, &cached_labels)?
        {
            return Ok(None);
        }
        let expression = format!("kind(\"rule\", {impact} intersect ({scope}))");
        let Some(labels) = query.run(&expression)? else {
            return Ok(None);
        };
        if labels
            .iter()
            .any(|label| !label.starts_with("//") || !valid_word(label) || !label.contains(':'))
            || !query.manual_membership_known(&cached_labels, &labels)?
        {
            return Ok(None);
        }
        Ok(Some(Delta {
            labels,
            packages,
            previous: cache.targets,
        }))
    }

    fn compatible_cache(&self, root: &Path, options: &SyncOptions) -> Option<Cache> {
        if options.resync {
            return None;
        }
        let published = load_project_config(root).ok().flatten()?;
        if !published.is_complete()
            || published.model_features < vlie_sync_core::MODEL_FEATURES
            || published.build_system.as_deref() != Some("bazel")
        {
            return None;
        }
        let cache: Cache = serde_json::from_slice(&fs::read(root.join(CACHE_PATH)).ok()?).ok()?;
        let cached_labels: BTreeSet<&str> = cache
            .targets
            .iter()
            .map(|target| target.label.as_str())
            .collect();
        let published_labels: BTreeSet<&str> = published
            .modules
            .iter()
            .map(|module| module.id.as_str())
            .collect();
        let old = &cache.snapshot;
        if cached_labels != published_labels
            || published.build_files.as_ref() != Some(&old.hashes)
            || self.version != old.version
            || self.root != old.root
            || self.execution_root != old.execution_root
            || self.major_version != old.major_version
            || self.settings != old.settings
            || self.offline != old.offline
            || self.environment_digest != old.environment_digest
        {
            return None;
        }
        Some(cache)
    }

    fn changed_files<'a>(&'a self, old: &Self) -> Option<Vec<&'a str>> {
        // Missing files can change package boundaries or remove load edges.
        if old
            .hashes
            .keys()
            .any(|path| !self.hashes.contains_key(path))
        {
            return None;
        }
        let mut changed_files = Vec::new();
        for (path, hash) in &self.hashes {
            if old.hashes.get(path) == Some(hash) {
                continue;
            }
            if Path::new(path).is_absolute()
                || path.contains([':', '"', '\\'])
                || path.chars().any(char::is_whitespace)
            {
                return None;
            }
            let (_, name) = path.rsplit_once('/').unwrap_or(("", path));
            match name {
                "BUILD" | "BUILD.bazel" if old.hashes.contains_key(path) => {}
                name if name.ends_with(".bzl") => {}
                _ => return None,
            }
            changed_files.push(path.as_str());
        }
        (!changed_files.is_empty()).then_some(changed_files)
    }

    /// Write the resolved inputs for a complete extraction atomically.
    pub(super) fn store(self, root: &Path, targets: Vec<AspectTarget>, options: &SyncOptions) {
        let cache = Cache {
            snapshot: self,
            targets,
        };
        if let Err(error) = serde_json::to_string(&cache)
            .map_err(std::io::Error::other)
            .and_then(|json| {
                fs::create_dir_all(root.join(".vlie"))?;
                write_if_changed(&root.join(CACHE_PATH), &json)
            })
        {
            options.report_warn(&format!("Could not cache Bazel target metadata: {error}"));
        }
    }
}

fn valid_word(word: &str) -> bool {
    !word.contains(['"', '\\']) && vlie_config::sync::validate_bazel_target_pattern(word).is_ok()
}

fn scope_expression(patterns: &[&str]) -> Option<String> {
    let mut expression = String::new();
    for pattern in patterns {
        let (operator, word) = if let Some(excluded) = pattern.strip_prefix('-') {
            ("except", excluded)
        } else {
            ("union", *pattern)
        };
        if word.starts_with('@') || !valid_word(word) {
            return None;
        }
        let word = if word.starts_with("//") {
            word.to_owned()
        } else {
            format!("//{word}")
        };
        if expression.is_empty() {
            if operator == "except" {
                return None;
            }
            expression = format!("\"{word}\"");
        } else {
            expression = format!("({expression} {operator} \"{word}\")");
        }
    }
    Some(expression)
}

fn impact_expression(packages: &BTreeSet<String>) -> Option<String> {
    let mut seeds = Vec::new();
    for package in packages {
        let pattern = format!("//{package}:*");
        if !valid_word(&pattern) {
            return None;
        }
        seeds.push(format!("\"{pattern}\""));
    }
    Some(format!("rdeps(//..., set({}))", seeds.join(" ")))
}

struct ImpactQuery<'a> {
    bazel: &'a Path,
    root: &'a Path,
    options: &'a SyncOptions,
}

impl ImpactQuery<'_> {
    fn packages(&self, changed_files: &[&str]) -> Result<Option<BTreeSet<String>>, SyncError> {
        if changed_files.is_empty() {
            return Ok(Some(BTreeSet::new()));
        }
        let mut packages = BTreeSet::new();
        // Batch all changed files into one `rbuildfiles("a", "b", ...)` query
        // when more than one changed; fall back per-file only if needed.
        if changed_files.len() == 1 {
            let Some(buildfiles) = self.run(&format!("rbuildfiles(\"{}\")", changed_files[0]))?
            else {
                return Ok(None);
            };
            if buildfiles.is_empty() {
                return Ok(None);
            }
            for label in buildfiles {
                let Some((package, "BUILD" | "BUILD.bazel")) = label
                    .strip_prefix("//")
                    .and_then(|label| label.split_once(':'))
                else {
                    return Ok(None);
                };
                packages.insert(package.to_owned());
            }
            return Ok(Some(packages));
        }
        // `rbuildfiles` returns the union of affected BUILD files across its
        // arguments. When every changed path is itself a BUILD file, each path
        // must map to at least one BUILD label, so batching is exact as long
        // as the returned label count is at least `changed_files.len()`.
        // Otherwise (e.g. `.bzl` files) query each path individually so an
        // unrecognized file cannot be hidden by another file's non-empty match.
        let all_build_files = changed_files.iter().all(|path| {
            Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| matches!(n, "BUILD" | "BUILD.bazel"))
        });
        if all_build_files {
            let args = changed_files
                .iter()
                .map(|p| format!("\"{p}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let Some(buildfiles) = self.run(&format!("rbuildfiles({args})"))? else {
                return Ok(None);
            };
            if buildfiles.len() < changed_files.len() {
                return Ok(None);
            }
            for label in buildfiles {
                let Some((package, "BUILD" | "BUILD.bazel")) = label
                    .strip_prefix("//")
                    .and_then(|label| label.split_once(':'))
                else {
                    return Ok(None);
                };
                packages.insert(package.to_owned());
            }
            return Ok(Some(packages));
        }
        for path in changed_files {
            let Some(buildfiles) = self.run(&format!("rbuildfiles(\"{path}\")"))? else {
                return Ok(None);
            };
            if buildfiles.is_empty() {
                return Ok(None);
            }
            for label in buildfiles {
                let Some((package, "BUILD" | "BUILD.bazel")) = label
                    .strip_prefix("//")
                    .and_then(|label| label.split_once(':'))
                else {
                    return Ok(None);
                };
                packages.insert(package.to_owned());
            }
        }
        Ok(Some(packages))
    }

    fn empty(&self, expression: &str) -> Result<bool, SyncError> {
        Ok(self
            .run(expression)?
            .is_some_and(|labels| labels.is_empty()))
    }

    fn direct_scope(
        &self,
        scope: &str,
        impact: &str,
        cached: &BTreeSet<&str>,
    ) -> Result<bool, SyncError> {
        // A build can expand aliases and test suites to targets outside the
        // patterns. A removed indirection may only be visible in the cache.
        let Some(direct) = self.run(&format!("kind(\"rule\", ({scope}))"))? else {
            return Ok(false);
        };
        let direct: BTreeSet<&str> = direct.iter().map(String::as_str).collect();
        if !cached.is_subset(&direct) {
            return Ok(false);
        }
        self.empty(&format!(
            "kind(\"^(alias|test_suite) rule$\", ({scope}) union {impact})"
        ))
    }

    fn manual_membership_known(
        &self,
        cached: &BTreeSet<&str>,
        labels: &[String],
    ) -> Result<bool, SyncError> {
        // Query and build wildcard expansion differ for manual rules.
        let Some(manual) = self.run("attr(tags, \"manual\", //...)")? else {
            return Ok(false);
        };
        if manual
            .iter()
            .any(|label| cached.contains(label.as_str()) || labels.binary_search(label).is_ok())
        {
            return Ok(false);
        }
        if !manual.is_empty() && !labels.is_empty() {
            let affected = labels
                .iter()
                .map(|label| format!("\"{label}\""))
                .collect::<Vec<_>>()
                .join(" ");
            return self.empty(&format!("attr(tags, \"manual\", deps(set({affected})))"));
        }
        Ok(true)
    }

    fn run(&self, expression: &str) -> Result<Option<Vec<String>>, SyncError> {
        let mut command = Command::new(self.bazel);
        command.current_dir(self.root).arg("query");
        let query_file_guard = if expression.len() > 16 * 1024 {
            let Ok(tmp) = super::TempDirGuard::new("vlie-bazel-query") else {
                self.options.report_warn(
                    "Bazel impact query could not stage query file; running full sync",
                );
                return Ok(None);
            };
            let qfile = tmp.path().join("query.txt");
            if std::fs::write(&qfile, expression).is_err() {
                self.options.report_warn(
                    "Bazel impact query could not write query file; running full sync",
                );
                return Ok(None);
            }
            command.arg(format!("--query_file={}", qfile.display()));
            Some(tmp)
        } else {
            command.arg(expression);
            None
        };
        command.args([
            "--output=label",
            "--universe_scope=//...",
            "--order_output=no",
        ]);
        if self.options.offline {
            command.arg("--nofetch");
        }
        let output = match tool::run(&mut command, BuildTool::Bazel, self.options) {
            Ok(out) => out,
            Err(SyncError::IoError(_)) => {
                self.options
                    .report_warn("Bazel impact query could not run; running full sync");
                return Ok(None);
            }
            Err(err) => return Err(err),
        };
        drop(query_file_guard);
        if !output.status.success() {
            self.options
                .report_warn("Bazel impact query failed; running full sync");
            return Ok(None);
        }
        let Ok(text) = String::from_utf8(output.stdout) else {
            return Ok(None);
        };
        let mut labels: Vec<String> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        labels.sort();
        labels.dedup();
        Ok(Some(labels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_bazel_scope_expression_and_external_paths() {
        assert_eq!(
            scope_expression(&["//app/...", "-//app/test/...", "lib:lib"]).as_deref(),
            Some("((\"//app/...\" except \"//app/test/...\") union \"//lib:lib\")")
        );
        assert_eq!(scope_expression(&[":root"]).as_deref(), Some("\"//:root\""));
        assert!(scope_expression(&["@external//pkg:lib"]).is_none());
        assert!(scope_expression(&["-//app/..."]).is_none());
        let options = SyncOptions::new(PathBuf::from("workspace"));
        let info = BazelInfo {
            execution_root: PathBuf::from("exec"),
            major_version: Some(8),
        };
        for path in [
            "C:/outside/BUILD",
            "/outside/defs.bzl",
            "lib/with space/BUILD",
            "lib/\"defs.bzl",
        ] {
            let old = Snapshot::new(
                Path::new("workspace"),
                &options,
                &info,
                &BTreeMap::from([(path.to_owned(), "old".to_owned())]),
            );
            let new = Snapshot::new(
                Path::new("workspace"),
                &options,
                &info,
                &BTreeMap::from([(path.to_owned(), "new".to_owned())]),
            );
            assert!(new.changed_files(&old).is_none(), "{path}");
        }
    }
    #[cfg(unix)]
    #[test]
    fn impact_query_retains_long_expression_file_until_command_exits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let bazel = root.join("bazel");
        let expression = format!("set({})", "//app:app ".repeat(1700));
        fs::write(root.join("expected"), &expression).unwrap();
        vlie_test_support::write_executable(
            &bazel,
            r#"#!/bin/sh
set -eu
test "$1" = query
case "$2" in
  --query_file=*)
    query_file=${2#--query_file=}
    cmp "$query_file" expected
    printf '%s' "$query_file" > query-path
    ;;
  //app:app) ;;
  *) exit 1 ;;
esac
printf '//app:app\n'
"#,
        )
        .unwrap();
        let options = SyncOptions::new(root.to_path_buf())
            .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
        let query = ImpactQuery {
            bazel: &bazel,
            root,
            options: &options,
        };
        let expected = vec!["//app:app".to_owned()];
        assert_eq!(query.run("//app:app").unwrap().as_ref(), Some(&expected));
        assert!(!root.join("query-path").exists());
        assert_eq!(query.run(&expression).unwrap().as_ref(), Some(&expected));
        let query_file = PathBuf::from(fs::read_to_string(root.join("query-path")).unwrap());
        assert!(!query_file.exists());
    }
}
