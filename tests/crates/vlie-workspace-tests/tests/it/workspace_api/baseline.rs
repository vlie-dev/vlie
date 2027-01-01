// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_workspace::{Baseline, BaselineError, read_baseline};

fn read_report(bytes: &[u8], root: &Path) -> Result<Baseline, BaselineError> {
    let report = root.join("baseline.jsonl");
    std::fs::write(&report, bytes).unwrap();
    read_baseline(&report, root)
}

#[test]
fn baseline_counts_keys_and_normalizes_paths() {
    let root = tempfile::tempdir().unwrap();
    let absolute = vlie_vfs::Vfs::canonical_path(root.path()).join("src/A.java");
    let text = format!(
        "{}\n{}\n{}\n",
        serde_json::json!({"file": absolute, "code": "E", "message": "bad"}),
        serde_json::json!({"file": "./src/A.java", "code": "E", "message": "bad"}),
        serde_json::json!({"file": "./src/B.kt", "code": "E", "message": "bad"})
    );
    let mut baseline = read_report(text.as_bytes(), root.path()).unwrap();
    assert!(!baseline.suppress(Path::new("src/A.java"), "E", "other"));
    assert!(!baseline.suppress(Path::new("src/A.java"), "X", "bad"));
    assert!(baseline.suppress(Path::new("src/A.java"), "E", "bad"));
    assert!(baseline.suppress(Path::new("src/sub/../A.java"), "E", "bad"));
    assert!(!baseline.suppress(Path::new("src/A.java"), "E", "bad"));
    assert!(baseline.suppress(Path::new("src\\B.kt"), "E", "bad"));
}

/// A repository ships its baseline, so whatever the file holds is read or
/// refused, and what was read answers for every path.
#[test]
fn a_damaged_baseline_is_read_or_refused() {
    // A linear congruential generator, seeded so that a failure repeats.
    let mut state = 3221_u64;
    let mut random = |below: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % below
    };
    let root = tempfile::tempdir().unwrap();
    let text = concat!(
        r#"{"file": "src/A.java", "code": "J06004", "message": "Workspace '/old' (1)"}"#,
        "\n",
        r#"{"file": "/a/../b.kt", "code": "J33061", "message": "Workspace root '/é' has"}"#,
        "\n",
        r#"{"file": "B.kt", "text_source": "overlay"}"#,
        "\n",
    );
    let pieces = [
        "", "\"", "'", "{", "}", "(", "null", "\n", "\\", "..", "\\ud800",
    ];
    for _ in 0..3000 {
        let mut bytes = text.as_bytes().to_vec();
        for _ in 0..=random(3) {
            let from = random(bytes.len() + 1);
            let to = bytes.len().min(from + random(12));
            bytes.splice(from..to, pieces[random(pieces.len())].bytes());
        }
        if let Ok(mut baseline) = read_report(bytes.as_slice(), root.path()) {
            for file in ["src/A.java", "/b.kt", "..", ""] {
                baseline.suppress(Path::new(file), "J33061", "Workspace root '/é' has");
            }
        }
    }
}

#[test]
fn baseline_ignores_only_volatile_report_context() {
    let root = tempfile::tempdir().unwrap();
    let path = Path::new("pom.xml");
    let records = [
        serde_json::json!({"file": path, "code": "J33061", "message": "Workspace root '/old' has unknown dependencies (affected file count 1). Sync the build."}),
        serde_json::json!({"file": path, "code": "J33062", "message": "Workspace '/old' has compilations missing JDK. Configure the platform library."}),
        serde_json::json!({"file": path, "code": "J33025", "message": "bad (annotation processor P, reported by the build's javac at sync 2026-12-01T00:00:00Z) [only in main]"}),
    ];
    let text = records
        .iter()
        .map(|record| format!("{record}\n"))
        .collect::<String>();
    let mut baseline = read_report(text.as_bytes(), root.path()).unwrap();
    assert!(baseline.suppress(
        path,
        "J33061",
        "Workspace root '/new' has unknown dependencies (affected file count 7). Sync the build."
    ));
    assert!(!baseline.suppress(
        path,
        "J33062",
        "Workspace '/new' has compilations missing Kotlin stdlib. Configure the platform library."
    ));
    assert!(baseline.suppress(
        path,
        "J33062",
        "Workspace '/new' has compilations missing JDK. Configure the platform library."
    ));
    assert!(!baseline.suppress(path, "J33025", "bad (annotation processor Q, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in main]"));
    assert!(!baseline.suppress(path, "J33025", "bad (annotation processor P, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in test]"));
    assert!(!baseline.suppress(path, "J33025", "different (annotation processor P, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in main]"));
    assert!(baseline.suppress(path, "J33025", "bad (annotation processor P, reported by the build's javac at sync 2026-12-02T00:00:00Z) [only in main]"));
    assert!(!baseline.suppress(path, "J33025", "bad (annotation processor P, reported by the build's javac at sync 2026-12-03T00:00:00Z) [only in main]"));
}
