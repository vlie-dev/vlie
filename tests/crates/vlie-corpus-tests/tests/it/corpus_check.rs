// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use crate::support::{copy_javac_manifest, vlie_corpus_bin};

#[test]
fn absolute_directory_checks_only_the_requested_sources() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let sources = root.join("sources");
    fs::create_dir_all(sources.join("sub")).unwrap();
    fs::write(sources.join("A.java"), "class A {}").unwrap();
    fs::write(sources.join("sub/B.kt"), "fun b() {}").unwrap();
    fs::write(sources.join("ignored.txt"), "").unwrap();
    fs::create_dir(root.join("tests")).unwrap();
    copy_javac_manifest(&root);
    fs::write(
        root.join("tests/corpus-allowlist.json"),
        r#"{"schema_version":1,"entries":[]}"#,
    )
    .unwrap();

    let run = || {
        Command::new(vlie_corpus_bin())
            .current_dir(&root)
            .args(["corpus", "check"])
            .arg(&sources)
            .args(["--json-out", "report.json"])
            .output()
            .unwrap()
    };
    for cached in [false, true] {
        if cached {
            fs::create_dir_all(root.join("tests/.cache/java")).unwrap();
            fs::write(root.join("tests/.cache/java/Other.java"), "class Other {}").unwrap();
        }
        let output = run();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join("report.json")).unwrap()).unwrap();
        assert_eq!(report["schema_version"], 4);
        let projects = report["projects"].as_array().unwrap();
        assert_eq!(projects.len(), 2);
        for (project, name) in projects.iter().zip(["A.java", "sub/B.kt"]) {
            assert_eq!(
                project["path"],
                sources.join(name).to_string_lossy().replace('\\', "/")
            );
        }
    }
}
