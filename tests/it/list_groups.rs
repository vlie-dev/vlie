// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::process::Output;

use serde_json::Value;

const CONFIG: &str = r#"[lint.groups]
style = "off"
unused = "off"

[lint.categories]
nullability = "off"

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
    let off = "[lint.groups] \"unused\" = \"off\"";
    let on = "[lint.rules] \"J50001\" = \"warning\"";
    assert_eq!(
        state(&listing, "groups", "unused", "J50001"),
        ("warning", on)
    );
    assert_eq!(state(&listing, "groups", "unused", "K50001"), ("off", off));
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
        format!("  K50001  off          {off}"),
    ] {
        assert!(text.lines().any(|printed| printed == line), "{line}");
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
