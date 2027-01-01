// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_diagnostics::Baseline;

#[test]
fn baseline_counts_normalize_paths_and_stabilize_volatile_messages() {
    let root = Path::new("/workspace/project");
    let canonical = Path::new("/real/workspace/project");
    let mut baseline = Baseline::new(root, canonical);
    assert!(baseline.is_empty());

    baseline.record(
        Path::new("src/./sub/../A.java"),
        "J03001".to_string(),
        "unused import",
    );
    baseline.record(
        Path::new("/real/workspace/project/src/A.java"),
        "J03001".to_string(),
        "unused import",
    );
    baseline.record(
        Path::new("/workspace/project/pom.xml"),
        "J33061".to_string(),
        "Workspace root '/old/checkout' has unknown dependencies (affected file count 12). Run sync.",
    );
    baseline.record(
        Path::new("/workspace/project/pom.xml"),
        "J33062".to_string(),
        "Workspace '/old/checkout' has compilations missing a compiler JDK",
    );
    baseline.record(
        Path::new("/workspace/project/src/A.java"),
        "J33025".to_string(),
        "processor error (reported by the build's javac at sync 2026-01-01T00:00:00Z) [partial analysis]",
    );
    assert!(!baseline.is_empty());

    // Per-file matcher clones counts independently without mutating Baseline.
    let mut matcher = baseline
        .file_matcher(Path::new("/workspace/project/src/A.java"))
        .expect("entries recorded for src/A.java");
    assert!(matcher.suppress("J03001", "unused import"));
    assert!(matcher.suppress("J03001", "unused import"));
    assert!(!matcher.suppress("J03001", "unused import"));
    assert!(matcher.suppress(
        "J33025",
        "processor error (reported by the build's javac at sync 2026-12-29T18:00:00Z) [partial analysis]",
    ));
    assert!(
        baseline
            .file_matcher(Path::new("src/Missing.java"))
            .is_none()
    );

    // Direct suppress on Baseline normalizes canonical root and volatile templates.
    assert!(baseline.suppress(
        Path::new("/real/workspace/project/pom.xml"),
        "J33061",
        "Workspace root '/new/checkout' has unknown dependencies (affected file count 99). Run sync.",
    ));
    assert!(!baseline.suppress(
        Path::new("/real/workspace/project/pom.xml"),
        "J33061",
        "Workspace root '/new/checkout' has unknown dependencies (affected file count 99). Run sync.",
    ));
    assert!(baseline.suppress(
        Path::new("pom.xml"),
        "J33062",
        "Workspace '/new/checkout' has compilations missing a compiler JDK",
    ));
    assert!(!baseline.suppress(Path::new("src/Unknown.java"), "J03001", "unused import"));
}
