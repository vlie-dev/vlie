// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Preview, apply, and refusal behavior for CLI transforms.

use super::*;

#[test]
fn transform_daemon_uses_the_callers_diff_path_and_apply_flags() {
    let home = crate::daemon::Home::new();
    let scripts = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let caller = tempfile::tempdir().unwrap();
    write(root.path(), "A.java", "class A {}\n");
    write(
        scripts.path(),
        "rename.star",
        "ctx.edits.rename(ctx.find('A').items[0], 'B')\nctx.edits",
    );
    let script_path = scripts.path().join("rename.star");
    let run = |extra: &[&str]| {
        home.vlie()
            .current_dir(caller.path())
            .args([
                "run",
                script_path.to_str().unwrap(),
                "--root",
                root.path().to_str().unwrap(),
                "--no-sync",
            ])
            .args(extra)
            .output()
            .unwrap()
    };
    let preview = run(&["--diff", "preview.patch"]);
    assert!(preview.status.success(), "{}", stderr(&preview));
    assert!(preview.stdout.is_empty());
    assert!(
        fs::read_to_string(caller.path().join("preview.patch"))
            .unwrap()
            .contains("class B")
    );
    assert!(!root.path().join("preview.patch").exists());
    assert_eq!(
        fs::read_to_string(root.path().join("A.java")).unwrap(),
        "class A {}\n"
    );
    let destination = root.path().join("B.java");
    let collision = run(&["--diff", destination.to_str().unwrap()]);
    assert_eq!(collision.status.code(), Some(2), "{}", stderr(&collision));
    assert!(
        stderr(&collision).contains("is a source file"),
        "{}",
        stderr(&collision)
    );
    assert!(!destination.exists());
    let applied = run(&["--apply", "--allow-dirty"]);
    assert!(applied.status.success(), "{}", stderr(&applied));
    assert_eq!(
        fs::read_to_string(root.path().join("B.java")).unwrap(),
        "class B {}\n"
    );
    assert!(!root.path().join("A.java").exists());
}
