// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::Arc;
use vlied_check::{CheckRequest, CheckScope};
use vlied_engine::WorkspaceSession;
use vlied_script_commands::overlay::*;

#[test]
fn proposed_file_membership_is_checked_once_per_buffer() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join("java")).unwrap();
    std::fs::create_dir(root.join("kotlin")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), serde_json::json!({"version":2,"modules":[{"id":":app","path":".","dependencies":[],"source_roots":[{"path":"java","kind":"source","language":"java"},{"path":"kotlin","kind":"source","language":"kotlin"}]}]}).to_string()).unwrap();
    let mut buffers = Vec::new();
    for index in 0..16 {
        let (path, before, after) = if index % 2 == 0 {
            (
                root.join(format!("java/J{index}.java")),
                format!("class J{index} {{}}"),
                format!("class J{index} {{ int x = 1; }}"),
            )
        } else {
            (
                root.join(format!("kotlin/K{index}.kt")),
                format!("class K{index}"),
                format!("class K{index} {{ val x = 1 }}"),
            )
        };
        std::fs::write(&path, before).unwrap();
        buffers.push((path, Arc::from(after)));
    }
    buffers.push((root.join("New.java"), Arc::from("class New {}")));
    let request = CheckRequest {
        project_dir: root,
        config_path: None,
        jobs_flag: Some(1),
        scope: CheckScope::WorkingSet,
        min_severity: None,
        reporting: vlied_check::CheckReporting {
            strict: false,
            measure: vlied_check::Measure::default(),
            format: vlie::cli::OutputFormat::Json,
        },
    };
    let (result, lookups) =
        crate::count_trace_target("vlied_script_commands::overlay::membership_lookup", || {
            WorkspaceSession::default()
                .check_overlays(request, &buffers, |_| {})
                .unwrap()
        });
    assert_eq!(result.text_sources.len(), buffers.len());
    assert_eq!(result.files_indexed, buffers.len());
    assert!(!root.join("New.java").exists());
    assert!(lookups > 0 && lookups <= buffers.len());
}

#[test]
fn read_overlays_covers_empty_stdin_disk_duplicate_stdin_and_size_limit() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert!(
        read_overlays(root, root, &[], std::io::empty())
            .unwrap()
            .is_empty()
    );

    let disk_file = root.join("src.java");
    std::fs::write(&disk_file, "class FromDisk {}\n").unwrap();
    let args = [
        (PathBuf::from("A.java"), PathBuf::from("-")),
        (PathBuf::from("B.java"), PathBuf::from("src.java")),
    ];
    let loaded = read_overlays(root, root, &args, "class FromStdin {}\n".as_bytes()).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].1.as_ref(), "class FromStdin {}\n");
    assert_eq!(loaded[1].1.as_ref(), "class FromDisk {}\n");

    let dup_stdin = [
        (PathBuf::from("A.java"), PathBuf::from("-")),
        (PathBuf::from("B.java"), PathBuf::from("-")),
    ];
    assert!(read_overlays(root, root, &dup_stdin, std::io::empty()).is_err());

    let oversized = vec![b' '; MAX_TEXT + 1];
    assert!(
        read_overlays(
            root,
            root,
            &[(PathBuf::from("Big.java"), PathBuf::from("-"))],
            oversized.as_slice(),
        )
        .is_err()
    );
}

#[test]
fn overlay_limits_and_paths() {
    let root = tempfile::tempdir().unwrap();
    let max: Arc<str> = Arc::from(" ".repeat(MAX_TEXT));
    let mut entries: Vec<_> = (0..4)
        .map(|i| (PathBuf::from(format!("A{i}.kt")), Arc::clone(&max)))
        .collect();
    assert!(validate(root.path(), &entries).is_ok());
    entries.push((PathBuf::from("A4.java"), Arc::from(" ")));
    assert!(validate(root.path(), &entries).is_err());
    for path in ["../A.java", "A.txt", "A.kts"] {
        assert!(validate(root.path(), &[(PathBuf::from(path), Arc::from(""))]).is_err());
    }
    assert!(
        validate(
            root.path(),
            &[(PathBuf::from("A.java"), Arc::from(" ".repeat(MAX_TEXT + 1)))]
        )
        .is_err()
    );
}

#[test]
fn overlay_last_proposal_for_a_path_wins() {
    let root = tempfile::tempdir().unwrap();
    let path = PathBuf::from("New.java");
    let inputs = [
        (path.clone(), Arc::from("first")),
        (path, Arc::from("second")),
    ];
    let validated = validate(root.path(), &inputs).unwrap();
    assert_eq!(validated.len(), 1);
    assert_eq!(validated[0].1.as_ref(), "second");
}

#[cfg(unix)]
#[test]
fn overlay_symlinks_cannot_escape_root() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("link")).unwrap();
    assert!(
        validate(
            root.path(),
            &[(PathBuf::from("link/New.java"), Arc::from(""))]
        )
        .is_err()
    );
}
