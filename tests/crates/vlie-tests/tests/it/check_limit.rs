// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie check --limit`: which diagnostics a report keeps, and what stderr
//! says about the rest.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::smoke::Watch;

/// An empty project that reports no workspace warning, which would add to the
/// counts of a project without a model.
fn silent_workspace() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        dir.path().join(".vlie.toml"),
        "[lint.rules]\nJ33061 = \"off\"\nJ33062 = \"off\"\n",
    )
    .expect("write config");
    dir
}

/// Sixty Java errors in one file, and `extra` as one more member.
fn sixty_errors(extra: &str) -> String {
    let fields: String = (0..60)
        .map(|field| format!("    boolean e{field} = 1;\n"))
        .collect();
    format!("class A {{\n{fields}{extra}}}\n")
}

/// The next stderr line that counts what a watch's report left out.
fn watch_summary(watch: &Watch) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let line = watch
            .stderr_line(deadline.saturating_duration_since(Instant::now()))
            .expect("a summary line");
        if line.contains("not shown") {
            return line;
        }
    }
}

/// REQ-0727, REQ-0730: a watch cuts the initial report and each batch's, and
/// says so on stderr for each, `--quiet` or not.
#[test]
fn a_watch_cuts_and_counts_every_report() {
    const TEN_MORE: &str =
        "vlie: 10 more diagnostics in 1 file not shown; pass --limit 0 or narrow the paths";
    for quiet in [&[][..], &["--quiet"]] {
        let dir = silent_workspace();
        let a = dir.path().join("A.java");
        std::fs::write(&a, sixty_errors("")).expect("write");
        let watch = Watch::spawn(dir.path(), &[&["--format", "json"], quiet].concat());

        assert_eq!(watch_summary(&watch), TEN_MORE, "{quiet:?}");
        assert_eq!(watch.drain().len(), 50, "{quiet:?}");

        std::fs::write(&a, sixty_errors("    int more;\n")).expect("write");
        assert_eq!(watch_summary(&watch), TEN_MORE, "{quiet:?}");
        assert!(watch.next().is_some(), "the batch reports errors");
        assert_eq!(watch.drain().len(), 49, "{quiet:?}");
    }
}

/// REQ-0727: a SARIF watch writes whole reports, unless `--limit` cuts them.
#[test]
fn a_sarif_watch_is_cut_only_by_an_explicit_limit() {
    for (limit, listed) in [(None, 60), (Some("7"), 7)] {
        let dir = silent_workspace();
        let a = dir.path().join("A.java");
        std::fs::write(&a, sixty_errors("")).expect("write");
        let out = tempfile::tempdir().expect("tempdir");
        let report = out.path().join("report.sarif");
        let path = report.to_str().expect("UTF-8");
        let mut args = vec!["--format", "sarif", "--output", path];
        if let Some(limit) = limit {
            args.extend(["--limit", limit]);
        }
        let watch = Watch::spawn(dir.path(), &args);
        let results = |uri_of_b: bool| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                if let Ok(text) = std::fs::read_to_string(&report)
                    && let Ok(log) = serde_json::from_str::<Value>(&text)
                    && (!uri_of_b || text.contains("B.java"))
                {
                    return log["runs"][0]["results"].as_array().expect("results").len();
                }
                assert!(Instant::now() < deadline, "no report");
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        assert_eq!(results(false), listed, "{limit:?}");

        // A second file with one error joins the next report, which stays whole.
        if limit.is_none() {
            std::fs::write(dir.path().join("B.java"), "class B { boolean b = 1; }\n")
                .expect("write");
            assert_eq!(results(true), 61);
        }
        drop(watch);
    }
}

/// REQ-0727, REQ-0730 and REQ-9501: explicit limits cut each document
/// batch before publication, leaving one complete JSON line on stdout and
/// the omission count on stderr.
#[test]
fn document_watch_limits_preserve_batch_framing() {
    const OMITTED: &str =
        "vlie: 53 more diagnostics in 1 file not shown; pass --limit 0 or narrow the paths";
    for format in ["sarif", "gitlab"] {
        let dir = silent_workspace();
        let source = dir.path().join("A.java");
        std::fs::write(&source, sixty_errors("")).expect("write");
        let watch = Watch::spawn(dir.path(), &["--format", format, "--limit", "7", "--quiet"]);
        let count = |report: Value| {
            let results = if format == "sarif" {
                &report["runs"][0]["results"]
            } else {
                &report
            };
            results.as_array().expect("results array").len()
        };

        assert_eq!(watch_summary(&watch), OMITTED, "{format}");
        assert_eq!(count(watch.next().expect("initial report")), 7, "{format}");
        assert!(watch.drain().is_empty(), "one document per batch: {format}");

        std::fs::write(&source, sixty_errors("    int more;\n")).expect("write");
        assert_eq!(watch_summary(&watch), OMITTED, "{format}");
        assert_eq!(count(watch.next().expect("edit report")), 7, "{format}");
        assert!(watch.drain().is_empty(), "one document per batch: {format}");
    }
}
