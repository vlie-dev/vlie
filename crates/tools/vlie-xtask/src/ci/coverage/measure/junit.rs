// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nextest result documents and test identities for a measured subject.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use vlie_xtask_core::filesystem::ReadFileSystem;
use vlie_xtask_verify::verify::coverage_plan::Plan;

use super::PROFILE;

/// The aggregate test count and elapsed time recorded by nextest's JUnit report.
///
/// # Errors
/// Refuses malformed XML, counts and times.
pub fn times(junit: &str) -> Result<(u64, f64)> {
    let doc = roxmltree::Document::parse(junit)?;
    summary(doc.root_element())
}

fn summary(head: roxmltree::Node<'_, '_>) -> Result<(u64, f64)> {
    ensure!(
        head.has_tag_name("testsuites"),
        "the test results have no `testsuites`"
    );
    let tests = head
        .attribute("tests")
        .context("the test results have no `tests`")?
        .parse()?;
    let seconds = seconds(
        head.attribute("time")
            .context("the test results have no `time`")?,
    )?;
    Ok((tests, seconds))
}

fn seconds(text: &str) -> Result<f64> {
    let value = text.parse::<f64>()?;
    ensure!(
        value.is_finite() && value >= 0.0,
        "test elapsed time is not finite and nonnegative"
    );
    Ok(value)
}

/// Where nextest writes the results of the profile: its store directory is
/// relative to the workspace, whatever the target directory of the build.
///
/// # Errors
/// Returns an error when the nextest config or coverage profile is missing or invalid.
pub fn junit_path(root: &Path, fs: &impl ReadFileSystem) -> Result<PathBuf> {
    let path = root.join(".config/nextest.toml");
    let text = fs
        .read_text(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let config: toml::Table = toml::from_str(&text).context("parsing .config/nextest.toml")?;
    let value = |keys: &[&str]| {
        let mut found = config.get(keys[0])?;
        for key in &keys[1..] {
            found = found.get(key)?;
        }
        found.as_str()
    };
    let store = value(&["store", "dir"]).unwrap_or("target/nextest");
    let file = value(&["profile", PROFILE, "junit", "path"])
        .context("the nextest profile of coverage writes no results")?;
    Ok(root.join(store).join(PROFILE).join(file))
}

/// Reads the local test results and requires at least one test from
/// each unpartitioned package known to provide tests.
///
/// # Errors
/// Refuses invalid results and missing tests of required packages.
pub fn read_unit_times(
    fs: &impl ReadFileSystem,
    junit: &Path,
    plan: &Plan,
    crates: &[String],
    required: &BTreeSet<String>,
) -> Result<BTreeMap<String, (u64, f64, u64)>> {
    let counts = match fs.read_text(junit) {
        Ok(text) => unit_times(&text, plan, crates)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => crates
            .iter()
            .map(|name| (name.clone(), (0, 0.0, 0)))
            .collect(),
        Err(error) => return Err(error).context("reading the test results"),
    };
    for krate in required {
        ensure!(
            counts.get(krate).is_some_and(|(tests, _, _)| *tests > 0),
            "no test of {krate} ran"
        );
    }
    Ok(counts)
}

/// Results are grouped by nextest's binary ID (`package::target`), not
/// by the executable file name. Count integration test targets as well: the
/// relocated unit tests live in companion integration-test targets.
///
/// # Errors
/// Returns an error when the XML, package identities or test times are invalid.
pub fn unit_times(
    junit: &str,
    plan: &Plan,
    crates: &[String],
) -> Result<BTreeMap<String, (u64, f64, u64)>> {
    let doc = roxmltree::Document::parse(junit)?;
    summary(doc.root_element())?;
    for krate in crates {
        ensure!(
            plan.crates.contains_key(krate),
            "the plan lacks package {krate}"
        );
    }
    let mut results: BTreeMap<String, (u64, f64, u64)> = crates
        .iter()
        .map(|name| (name.clone(), (0, 0.0, 0)))
        .collect();
    for suite in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("testsuite"))
    {
        let id = suite.attribute("name").context("test suite has no name")?;
        let (package, target) = id.split_once("::").unwrap_or((id, ""));
        let entry = results
            .get_mut(package)
            .with_context(|| format!("unplanned suite {id}"))?;
        let integration = plan.crates[package]
            .integration_targets
            .iter()
            .any(|name| name == target);
        for case in suite.children().filter(|n| n.has_tag_name("testcase")) {
            if case.children().any(|n| n.has_tag_name("skipped")) {
                continue;
            }
            entry.0 += 1;
            entry.1 += seconds(case.attribute("time").context("test has no time")?)?;
            ensure!(entry.1.is_finite(), "total test elapsed time is not finite");
            entry.2 += u64::from(integration);
        }
    }
    Ok(results)
}

/// The exact names of all executed tests for each package, including target IDs.
///
/// # Errors
/// Refuses malformed reports and duplicate test identities.
pub fn unit_test_ids(junit: &str) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let doc = roxmltree::Document::parse(junit)?;
    summary(doc.root_element())?;
    let mut results: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for suite in doc
        .root_element()
        .children()
        .filter(|n| n.has_tag_name("testsuite"))
    {
        let id = suite.attribute("name").context("test suite has no name")?;
        let package = id.split_once("::").map_or(id, |(package, _)| package);
        let names = results.entry(package.to_owned()).or_default();
        for case in suite.children().filter(|n| n.has_tag_name("testcase")) {
            if case.children().any(|n| n.has_tag_name("skipped")) {
                continue;
            }
            let name = case.attribute("name").context("test case has no name")?;
            ensure!(
                names.insert(format!("{id}::{name}")),
                "test {id}::{name} ran twice"
            );
        }
    }
    Ok(results)
}
