// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::process::Output;

use serde_json::Value;

const CONFIG: &str = r#"[lint.groups]
style = "off"
unused = "off"

[lint.categories]
unused-code = "hint"

[lint.rules]
"J50001" = "warning"
"#;

/// Returns the `level` and `setting` of `code` in the set `name` of `table`.
fn state<'v>(listing: &'v Value, table: &str, name: &str, code: &str) -> (&'v str, &'v str) {
    let set = listing[table]
        .as_array()
        .and_then(|sets| sets.iter().find(|set| set["name"] == name))
        .unwrap_or_else(|| panic!("no set {name}"));
    let member = set["members"]
        .as_array()
        .and_then(|members| members.iter().find(|member| member["code"] == code))
        .unwrap_or_else(|| panic!("no {code} in {name}"));
    (
        member["level"].as_str().expect("a level"),
        member["setting"].as_str().expect("a setting"),
    )
}

/// REQ-6227: the listing shows each group's codes, their state under the
/// project's `.vlie.toml` and the deciding setting, and checks no source.
#[test]
fn list_groups_shows_the_resolved_state_of_each_member() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join(".vlie.toml"), CONFIG).unwrap();
    std::fs::write(
        project.path().join("A.java"),
        "class A { int x = \"s\"; }\n",
    )
    .unwrap();
    let list = |format: &str| -> Output {
        crate::vlie_command()
            .current_dir(project.path())
            .args(["check", "--list-groups", "--format", format])
            .output()
            .unwrap()
    };

    let json = list("json");
    assert_eq!(json.status.code(), Some(0), "{json:?}");
    let listing: Value = serde_json::from_slice(&json.stdout).expect("one JSON document");
    // No code is in a style theme, so the group's own entry shows it off.
    let style = listing["groups"]
        .as_array()
        .and_then(|sets| sets.iter().find(|set| set["name"] == "style"))
        .expect("the style group");
    assert_eq!(style["configured"], "off");
    let on = "[lint.rules] \"J50001\" = \"warning\"";
    assert_eq!(
        state(&listing, "groups", "unused", "J50001"),
        ("warning", on)
    );
    // A theme entry outranks the group's, and shows on the theme.
    let by_theme = "[lint.categories] unused-code = \"hint\"";
    assert_eq!(
        state(&listing, "groups", "unused", "K50001"),
        ("hint", by_theme)
    );
    assert_eq!(
        state(&listing, "categories", "unused-code", "K50001"),
        ("hint", by_theme)
    );
    let configured = listing["categories"]
        .as_array()
        .and_then(|sets| sets.iter().find(|set| set["name"] == "unused-code"))
        .expect("the unused-code theme");
    assert_eq!(configured["configured"], "hint");
    let theme = state(&listing, "categories", "unused-code", "J50001");
    assert_eq!(theme, ("warning", on));

    let text = list("text");
    assert_eq!(text.status.code(), Some(0), "{text:?}");
    let text = String::from_utf8(text.stdout).unwrap();
    for line in [
        "[lint.groups]".to_owned(),
        "[lint.categories]".to_owned(),
        "style = \"off\"".to_owned(),
        format!("  J50001  warning      {on}"),
        "unused-code = \"hint\"".to_owned(),
        format!("  K50001  hint         {by_theme}"),
    ] {
        assert!(text.lines().any(|printed| printed == line), "{line}");
    }
}

/// The setting of `J50001` in the `unused` group of a successful run.
fn unused_import_setting(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let listing: Value = serde_json::from_slice(&output.stdout).expect("one JSON document");
    state(&listing, "groups", "unused", "J50001").1.to_owned()
}

/// REQ-6227: the listing reads `--config`, else the nearest `.vlie.toml` from
/// `--project` upward, else the defaults.
#[test]
fn list_groups_reads_the_selected_configuration() {
    let root = tempfile::tempdir().unwrap();
    let nested = root.path().join("project/nested");
    std::fs::create_dir_all(&nested).unwrap();
    let list = |args: &[&str]| -> Output {
        crate::vlie_command()
            .current_dir(root.path())
            .args(["check", "--list-groups", "--format", "json"])
            .args(args)
            .output()
            .unwrap()
    };
    let nested_project = ["--project", "project/nested"];

    assert_eq!(unused_import_setting(&list(&nested_project)), "default");

    std::fs::write(
        root.path().join("project/.vlie.toml"),
        "[lint]\nenabled = false\n",
    )
    .unwrap();
    assert_eq!(
        unused_import_setting(&list(&nested_project)),
        "[lint] enabled = false"
    );

    std::fs::write(
        root.path().join("other.toml"),
        "[lint]\nseverity = \"error\"\n[lint.groups]\nstlye = \"off\"\n",
    )
    .unwrap();
    let explicit = list(&["--project", "project/nested", "--config", "other.toml"]);
    assert_eq!(
        unused_import_setting(&explicit),
        "[lint] severity = \"error\""
    );
    let stderr = String::from_utf8_lossy(&explicit.stderr);
    assert!(
        stderr.contains("unknown diagnostic group `stlye`"),
        "{stderr}"
    );

    std::fs::write(root.path().join("broken.toml"), "[lint\n").unwrap();
    for config in ["broken.toml", "absent.toml"] {
        let failed = list(&["--config", config]);
        assert_eq!(failed.status.code(), Some(2), "{failed:?}");
        assert!(failed.stdout.is_empty(), "{failed:?}");
        let stderr = String::from_utf8_lossy(&failed.stderr);
        assert!(stderr.contains(config), "{stderr}");
    }
}

#[test]
fn list_groups_rejects_what_it_cannot_honor() {
    let project = tempfile::tempdir().unwrap();
    for args in [&["--fix"][..], &["--format", "sarif"], &["A.java"]] {
        let output = crate::vlie_command()
            .current_dir(project.path())
            .args(["check", "--list-groups"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    }
}
