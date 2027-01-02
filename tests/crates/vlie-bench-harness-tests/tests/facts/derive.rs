// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deriving facts: what is run, what is cached and what is refused, with the
//! processes behind the port.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use serde_json::{Value, json};
use vlie_bench_harness::facts::{Facts, derive_with};
use vlie_core::{ProcessOutput, ProcessRequest, ProcessRunner};

use super::support::{file, summary, with};

/// A `java` whose `-version` and oracle runs end as scripted; an oracle run
/// that succeeds writes `facts` where it is asked to.
struct Java {
    version: Option<ProcessOutput>,
    oracle: ProcessOutput,
    facts: String,
    requests: Mutex<Vec<ProcessRequest>>,
}

fn ended(code: Option<i32>, stderr: &str) -> ProcessOutput {
    ProcessOutput {
        success: code == Some(0),
        code,
        stdout: Vec::new(),
        stderr: stderr.into(),
    }
}

impl Java {
    fn writing(facts: &[Value]) -> Self {
        Java {
            version: Some(ended(Some(0), "openjdk 25\n")),
            oracle: ended(Some(0), ""),
            facts: facts.iter().map(|line| format!("{line}\n")).collect(),
            requests: Mutex::default(),
        }
    }

    fn oracle_runs(&self) -> usize {
        self.requests
            .lock()
            .iter()
            .filter(|r| r.args.len() > 1)
            .count()
    }
}

impl ProcessRunner for Java {
    fn output(&self, request: &ProcessRequest) -> io::Result<ProcessOutput> {
        self.requests.lock().push(request.clone());
        if request.args == [OsString::from("-version")] {
            return self
                .version
                .clone()
                .ok_or_else(|| io::ErrorKind::NotFound.into());
        }
        if self.oracle.success {
            std::fs::write(&request.args[request.args.len() - 3], &self.facts)?;
        }
        Ok(self.oracle.clone())
    }
}

/// One compiled file, as its summary counts it.
fn one_file() -> Vec<Value> {
    vec![file("A.java", 1, 10), with(summary(), json!({"file": 1}))]
}

struct Project {
    dir: tempfile::TempDir,
}

impl Project {
    fn synced() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("demo/.vlie")).unwrap();
        std::fs::write(
            dir.path().join("demo/.vlie/project.json"),
            r#"{"version": 2, "modules": []}"#,
        )
        .unwrap();
        Project { dir }
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("demo")
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn derive(&self, java: &Java, max_unresolved: usize) -> anyhow::Result<Facts> {
        derive_with(
            java,
            &self.root(),
            Path::new("/jdk"),
            max_unresolved,
            &self.cache(),
        )
    }

    /// The one facts file in the cache.
    fn cached(&self) -> PathBuf {
        let files: Vec<PathBuf> = std::fs::read_dir(self.cache())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        files[0].clone()
    }
}

#[test]
fn the_oracle_runs_once_with_the_jdk_the_project_and_the_threshold() {
    let project = Project::synced();
    let java = Java::writing(&one_file());
    let first = project.derive(&java, 7).unwrap();
    let cached = project.cached();
    let name = cached.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("demo-") && name.ends_with(".jsonl"),
        "{name}"
    );
    assert_eq!(name.len(), "demo-".len() + 32 + ".jsonl".len(), "{name}");
    assert_eq!(first.root(), project.root());

    let requests = java.requests.lock().clone();
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert_eq!(request.program, Path::new("/jdk/bin/java"));
    }
    let args = &requests[1].args;
    assert_eq!(args[0], "--add-exports");
    assert_eq!(args[1], "jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED");
    assert!(Path::new(&args[2]).ends_with("tools/javac-oracle/JavacOracle.java"));
    assert_eq!(args[3], project.root().as_os_str());
    assert_eq!(args[4], cached.as_os_str());
    assert_eq!(args[5], "--max-unresolved");
    assert_eq!(args[6], "7");

    assert_eq!(project.derive(&java, 7).unwrap(), first);
    assert_eq!(java.oracle_runs(), 1);
}

#[test]
fn a_cache_file_that_is_damaged_or_miscounted_is_derived_again() {
    let project = Project::synced();
    let java = Java::writing(&one_file());
    let first = project.derive(&java, 0).unwrap();
    let cached = project.cached();
    let counted = with(summary(), json!({"file": 2}));
    let uncounted = format!("{}\n{}\n", file("A.java", 1, 10), summary());
    let damaged = [
        "{\"k\":\"fi".to_string(),
        String::new(),
        format!("{counted}\n"),
        uncounted,
    ];
    for (runs, text) in damaged.iter().enumerate() {
        std::fs::write(&cached, text).unwrap();
        assert_eq!(project.derive(&java, 0).unwrap(), first, "{text:?}");
        assert_eq!(java.oracle_runs(), runs + 2, "{text:?}");
    }
}

/// A fresh derivation is held to its own counts for every kind.
#[test]
fn an_oracle_output_its_summary_miscounts_is_refused() {
    for kind in [
        "file", "decl", "block", "comment", "ref", "select", "scope", "super", "call", "import",
        "lit", "tag", "label", "diag",
    ] {
        let project = Project::synced();
        let lines = [
            file("A.java", 1, 10),
            with(with(summary(), json!({"file": 1})), json!({kind: 9})),
        ];
        let error = project.derive(&Java::writing(&lines), 0).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("`{kind}` facts and its summary counts 9")),
            "{kind}: {error}"
        );
    }
}

#[test]
fn facts_that_would_grade_against_too_little_are_refused() {
    let no_file = vec![summary()];
    let stopped = vec![
        file("A.java", 1, 10),
        with(summary(), json!({"file": 1, "scan_failures": 2})),
    ];
    let unresolved = vec![
        file("A.java", 1, 10),
        with(summary(), json!({"file": 1, "unresolved": 3})),
    ];
    for (lines, max, refusal) in [
        (&no_file, 0, Some("compiled no Java source")),
        (&stopped, 0, Some("the scan of 2 file(s) stopped")),
        (&unresolved, 2, Some("3 unresolved-symbol errors")),
        (&unresolved, 3, None),
    ] {
        let project = Project::synced();
        let java = Java::writing(lines);
        // A refusal holds for the cached file as for the fresh one.
        for _ in 0..2 {
            match (project.derive(&java, max), refusal) {
                (Ok(_), None) => {}
                (Err(error), Some(refusal)) => {
                    let error = error.to_string();
                    assert!(error.contains(refusal), "{max}: {error}");
                    assert!(error.contains("project demo"), "{error}");
                }
                (result, _) => panic!("{max} {refusal:?}: {result:?}"),
            }
        }
        assert_eq!(java.oracle_runs(), 1, "{refusal:?}");
    }
}

#[test]
fn a_java_that_does_not_report_its_version_is_not_run_further() {
    for (version, refusal) in [
        (None, "is a JDK installed?"),
        (Some(ended(Some(3), "")), "-version exited with status 3"),
        (Some(ended(None, "")), "-version was terminated by a signal"),
    ] {
        let project = Project::synced();
        let java = Java {
            version,
            ..Java::writing(&one_file())
        };
        let error = project.derive(&java, 0).unwrap_err();
        assert!(error.to_string().contains(refusal), "{error}");
        assert_eq!(java.oracle_runs(), 0, "{refusal}");
    }
}

#[test]
fn a_failed_oracle_run_reports_the_last_twenty_five_lines() {
    let project = Project::synced();
    let stderr: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    let java = Java {
        oracle: ended(Some(2), &stderr),
        ..Java::writing(&one_file())
    };
    let error = project.derive(&java, 0).unwrap_err().to_string();
    assert!(error.contains("project demo:"), "{error}");
    assert!(error.contains("exited with status 2"), "{error}");
    let tail: Vec<&str> = error.lines().skip(1).collect();
    assert_eq!(tail.len(), 25, "{error}");
    assert_eq!((tail[0], tail[24]), ("line 6", "line 30"));
}

#[test]
fn another_jdk_version_has_its_own_cache_file() {
    let project = Project::synced();
    let mut java = Java::writing(&one_file());
    project.derive(&java, 0).unwrap();
    java.version = Some(ended(Some(0), "openjdk 26\n"));
    project.derive(&java, 0).unwrap();
    assert_eq!(java.oracle_runs(), 2);
    assert_eq!(std::fs::read_dir(project.cache()).unwrap().count(), 2);
}

#[test]
fn a_missing_facts_file_is_named() {
    let error = Facts::load(Path::new("/p"), Path::new("/no/facts.jsonl")).unwrap_err();
    assert!(error.to_string().contains("/no/facts.jsonl"), "{error}");
}
