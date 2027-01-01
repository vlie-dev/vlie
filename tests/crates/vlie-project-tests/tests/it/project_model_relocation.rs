// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_project_model::cache_identity::*;

/// Two Windows checkouts, whose canonical directory has the verbatim
/// prefix and whose build tool writes neither it nor one separator, give
/// one model.
#[test]
fn a_model_of_a_windows_checkout_holds_no_directory_of_it() {
    let model = |root: &str| {
        let mut value = serde_json::json!({
            "source": format!(r"{root}\app\src"),
            "java_output": format!("{}/app/build", root.replace('\\', "/")),
            "args": ["-d", format!(r"{root}\out;C:\m2\a.jar")],
        });
        let canonical = format!(r"\\?\{root}");
        relocate(&mut value, &[(canonical, WORKTREE_MARKER.to_owned())]);
        value
    };
    let main = model(r"C:\w\main");
    assert_eq!(main, model(r"c:\w\main-sibling"));
    assert_eq!(main["source"], "\0\\app\\src");
    assert_eq!(main["args"][1], "\0\\out;C:\\m2\\a.jar");
}

#[cfg(unix)]
#[test]
fn symlink_inside_worktree_produces_same_fingerprint_as_canonical_root() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    let sub = repo.join("sub/deep");
    std::fs::create_dir_all(repo.join(".git/objects")).unwrap();
    std::fs::create_dir_all(repo.join(".git/refs")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    // A symlink inside `repo` whose target is `repo/sub/deep`: the shorter
    // spelling (`repo/link`) is not a prefix of `repo/sub/deep`, whereas
    // placing a symlink at `repo/sub/deep/alias` -> `repo` makes the
    // canonical spelling a strict prefix of the symlink spelling so
    // descending-length ordering is required when relocating model paths.
    let alias = sub.join("alias");
    std::os::unix::fs::symlink(&repo, &alias).unwrap();

    let spellings = worktree_spellings(&alias);
    let longest_first = spellings
        .windows(2)
        .all(|pair| pair[0].0.len() >= pair[1].0.len());
    assert!(
        longest_first,
        "spellings must be longest-first: {spellings:?}"
    );

    let model_via_canonical = serde_json::json!({
        "source": repo.canonicalize().unwrap().join("app/src").display().to_string(),
    });
    let model_via_alias = serde_json::json!({
        "source": alias.join("app/src").display().to_string(),
    });
    let mut a = model_via_canonical;
    let mut b = model_via_alias;
    relocate(&mut a, &spellings);
    relocate(&mut b, &spellings);
    assert_eq!(a, b);
    assert_eq!(a["source"], format!("{WORKTREE_MARKER}/app/src"));
}
