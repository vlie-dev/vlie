// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the EditorConfig core. The official core test suite runs against
//! the `editorconfig` example of this crate in CI.

use vlie_project_model::format::editorconfig::parser::parse;

#[test]
fn a_header_starts_and_ends_a_line_with_brackets() {
    let document =
        parse("\u{feff}  [a]b]  \r\nk=1\r\n[c] ; trailing\r\nl=2\n [ d ] \n# [e]\nno pair\n=3\n");
    let sections: Vec<_> = document
        .sections
        .iter()
        .map(|section| (section.name, section.pairs.len()))
        .collect();
    assert_eq!(sections, [("a]b", 2), (" d ", 0)]);
}

#[test]
fn names_keys_and_values_are_honored_up_to_their_limits() {
    let name = "a".repeat(1024);
    let long_name = "a".repeat(1025);
    let key = "k".repeat(1024);
    let value = "v".repeat(4096);
    let text = format!(
        "[*]\n{key}={value}\n{key}k=1\nlong={value}v\n[{long_name}]\nleak=1\n[{name}]\nfit=1\n"
    );
    let document = parse(&text);
    assert_eq!(document.sections.len(), 2);
    assert_eq!(document.sections[0].pairs, [(key, value.as_str())]);
    assert_eq!(document.sections[1].name, name);
    assert_eq!(document.sections[1].pairs, [("fit".to_owned(), "1")]);
}
