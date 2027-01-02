// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_script_api::wrap;

#[test]
fn a_wrapped_line_keeps_each_code_span_whole() {
    let mut out = String::new();
    let span = "`workspace.files(glob: str = \"**\", limit: int = 1000)`";
    let text = format!("The call {span} lists files, in path order, {span} too.");
    wrap(&mut out, "- ", &text);
    assert_eq!(
        out,
        format!("- The call {span} lists\n  files, in path order,\n  {span} too.\n")
    );
}

#[test]
fn wrapping_counts_unicode_characters_and_keeps_unbreakable_words() {
    let mut out = String::new();
    let word = "λ".repeat(69);
    wrap(&mut out, "- ", &format!("{word} x"));
    assert_eq!(out, format!("- {word}\n  x\n"));
    let long = "x".repeat(100);
    let mut out = String::new();
    wrap(&mut out, "", &long);
    assert_eq!(out, format!("{long}\n"));
    let mut out = String::new();
    wrap(&mut out, "- ", "  \t\n");
    assert_eq!(out, "- \n");
}

#[test]
fn resource_and_reference_render_the_catalog_without_a_script_host() {
    let resource = vlie_script_api::resource_text();
    assert!(resource.contains(&vlie_script_api::describe::overview().json()));
    let reference = vlie_script_api::reference();
    for ty in vlie_script_api::TYPES {
        assert!(reference.contains(&format!("## `{}`", ty.name)));
        for method in ty.methods {
            assert!(reference.contains(&format!("### `{}.{}`", ty.name, method.name)));
        }
    }
}

#[test]
fn the_published_reference_is_current() {
    expect_test::expect_file!["../../../../../crates/ext/vlie-script-api/reference.md"]
        .assert_eq(&vlie_script_api::reference());
}
