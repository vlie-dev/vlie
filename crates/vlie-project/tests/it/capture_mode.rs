// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a sync that is asked to capture nothing leaves in
//! `.vlie/captured.json`, and that the choice changes no trust rule
//! (REQ-6951, REQ-0756).

use vlie_project::sync::capture::{CAPTURED_FILE, load_captured};
use vlie_project::{CaptureMode, sync};

use crate::support::{EMPTY_GRADLE_MODEL, Workspace, gradle_wrapper, line_count};

/// A record an earlier capturing sync left: one processor error.
const STALE_CAPTURE: &str = r#"{
  "version": 1,
  "synced_at": "2020-01-01T00:00:00Z",
  "compilations": [{
    "module": ":",
    "diagnostics": [{"key": "compiler.err.proc.messager", "kind": "ERROR", "message": "old"}]
  }]
}"#;

/// REQ-6951: a sync with capture off publishes its model and replaces the
/// earlier capture with a record that says capture was turned off, so an old
/// diagnostic isn't shown as current and the absence isn't a failure.
#[test]
fn a_sync_with_capture_off_replaces_the_old_capture_with_a_disabled_record() {
    let workspace = Workspace::trusted();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    workspace.write(&format!(".vlie/{CAPTURED_FILE}"), STALE_CAPTURE);
    gradle_wrapper(root, &runs, "", EMPTY_GRADLE_MODEL);
    assert!(load_captured(root).is_some_and(|c| !c.compilations.is_empty()));

    let options = workspace.options().capture_mode(CaptureMode::Disabled);
    let config = sync(root, &options).expect("the model is published");

    assert_eq!(line_count(&runs), 1, "the model run still happens");
    assert!(options.capture.is_none(), "no capture kit is made");
    let captured = load_captured(root).expect("a capture record is written");
    assert!(captured.disabled);
    assert!(captured.compilations.is_empty(), "{captured:?}");
    assert!(
        captured.off.is_empty(),
        "turning capture off isn't a failure"
    );
    assert_eq!(captured.report(), None);
    assert_eq!(captured.synced_at, config.synced_at);
}

/// REQ-0756: turning capture off doesn't authorize the build, so an
/// untrusted workspace is refused and its wrapper never starts.
#[test]
fn a_sync_with_capture_off_still_needs_trust() {
    let workspace = Workspace::new();
    let root = &workspace.root;
    let runs = root.join("runs.txt");
    workspace.write("build.gradle.kts", "plugins { java }\n");
    gradle_wrapper(root, &runs, "", EMPTY_GRADLE_MODEL);

    let options = workspace.options().capture_mode(CaptureMode::Disabled);
    let err = sync(root, &options).unwrap_err();

    assert!(err.is_untrusted(), "{err:?}");
    assert_eq!(line_count(&runs), 0, "an untrusted build must not run");
    assert!(!root.join(".vlie").exists());
}
