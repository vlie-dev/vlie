// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use vlie_project_model::format::{
    EditorConfigLookup, EditorConfigProperties, SpecVersion, editorconfig_overrides,
    editorconfig_properties,
};

/// The properties of `file` under a root `.editorconfig` holding `sections`.
fn resolve(sections: &str, file: &str) -> Vec<(String, String)> {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".editorconfig"),
        format!("root = true\n{sections}"),
    )
    .unwrap();
    pairs(&editorconfig_properties(&dir.path().join(file)))
}

fn pairs(properties: &EditorConfigProperties) -> Vec<(String, String)> {
    properties
        .iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

fn owned(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|&(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[test]
fn every_property_is_returned_with_a_lowercase_name() {
    let found = resolve(
        "[*]\nSpelling_Language = en-US\ncharset = UTF-8\nTestKey = TestValue\n\
         empty =\nequals = a=b\nhash = a # b ; c\nend_of_line = unset\n",
        "A.java",
    );
    assert_eq!(
        found,
        owned(&[
            ("charset", "utf-8"),
            ("empty", ""),
            ("end_of_line", "unset"),
            ("equals", "a=b"),
            ("hash", "a # b ; c"),
            ("spelling_language", "en-US"),
            ("testkey", "TestValue"),
        ])
    );
}

#[test]
fn the_indentation_properties_follow_from_each_other() {
    let style = "[*]\nindent_style = Tab\n";
    assert_eq!(
        resolve(style, "A.kt"),
        owned(&[("indent_size", "tab"), ("indent_style", "tab")])
    );
    assert_eq!(
        resolve("[*]\nindent_style = tab\ntab_width = 2\n", "A.kt"),
        owned(&[
            ("indent_size", "2"),
            ("indent_style", "tab"),
            ("tab_width", "2")
        ])
    );
    assert_eq!(
        resolve("[*]\nindent_size = 3\n", "A.kt"),
        owned(&[("indent_size", "3"), ("tab_width", "3")])
    );

    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("x"), "root=true\n[*]\nindent_style=tab\n").unwrap();
    let old = EditorConfigLookup {
        file_name: "x".into(),
        version: "0.8.0".parse().unwrap(),
    };
    assert_eq!(
        pairs(&old.properties(&dir.path().join("A.java"))),
        owned(&[("indent_style", "tab")])
    );
}

#[test]
fn a_version_is_three_numbers() {
    assert_eq!("0.17.2".parse(), Ok(SpecVersion::CURRENT));
    assert_eq!(SpecVersion::CURRENT.to_string(), "0.17.2");
    for text in ["0.17", "0.17.2.1", "a.b.c"] {
        assert!(text.parse::<SpecVersion>().is_err(), "{text}");
    }
}

#[test]
fn a_java_and_a_kotlin_file_resolve_to_the_same_properties() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".editorconfig"),
        "root = true\n[*.{java,kt}]\nindent_size = 2\ncharset = utf-8\ncustom = Yes\n",
    )
    .unwrap();
    let java = editorconfig_properties(&dir.path().join("A.java"));
    assert_eq!(java.get("custom"), Some("Yes"));
    assert_eq!(java, editorconfig_properties(&dir.path().join("A.kt")));
}

#[test]
fn a_target_that_does_not_exist_resolves_from_its_ancestors() {
    assert_eq!(
        resolve("[new/**/*.kt]\nkey = 1\n", "new/not/yet/A.kt"),
        owned(&[("key", "1")])
    );
}

#[test]
fn each_root_resolves_its_own_files() {
    let dir = tempfile::tempdir().unwrap();
    let outer = dir.path();
    fs::write(outer.join(".editorconfig"), "[*]\nouter = 1\n").unwrap();
    for (name, value) in [("one", "1"), ("two", "2")] {
        fs::create_dir(outer.join(name)).unwrap();
        fs::write(
            outer.join(name).join(".editorconfig"),
            format!("root = true\n[*]\nkey = {value}\n"),
        )
        .unwrap();
    }
    for (file, value) in [("one/A.java", "1"), ("two/B.kt", "2")] {
        let found = editorconfig_properties(&outer.join(file));
        assert_eq!(pairs(&found), owned(&[("key", value)]), "{file}");
    }
}

/// A case-insensitive file system opens a differently cased file under the
/// lowercase name, which the specification lets a core accept.
#[test]
fn the_file_name_casing_is_the_file_systems() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join(".EditorConfig"),
        "root = true\n[*]\nkey = 1\n",
    )
    .unwrap();
    let case_insensitive = dir.path().join(".editorconfig").exists();
    let found = editorconfig_properties(&dir.path().join("A.java"));
    assert_eq!(found.get("key").is_some(), case_insensitive);
}

/// Outside Windows a `\` is part of a file name, not a separator.
#[cfg(unix)]
#[test]
fn a_backslash_in_a_file_name_is_not_a_separator() {
    assert_eq!(resolve("[dir/A.kt]\nkey = 1\n", r"dir\A.kt"), []);
    assert_eq!(
        resolve("[dir\\\\A.kt]\nkey = 1\n", r"dir\A.kt"),
        owned(&[("key", "1")])
    );
}

#[cfg(unix)]
#[test]
fn a_newline_in_a_path_is_an_ordinary_character() {
    for (section, file) in [("*.kt", "a\nb/A.kt"), ("src/**.java", "src/a\nb.java")] {
        assert_eq!(
            resolve(&format!("[{section}]\nkey = 1\n"), file),
            owned(&[("key", "1")]),
            "{section}"
        );
    }
}

#[test]
fn property_names_are_lowercased_beyond_ascii() {
    assert_eq!(
        resolve("[*]\n\u{c9}DITOR = A\n[*]\n\u{e9}ditor = B\n", "A.kt"),
        owned(&[("\u{e9}ditor", "B")])
    );
}

#[test]
fn derive_indentation_propagates_unset_per_spec_while_overrides_ignore_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join(".editorconfig"),
        "root = true\n[*.java]\nindent_size = unset\n[*.kt]\nindent_size = tab\ntab_width = unset\n",
    )
    .unwrap();
    let java_path = dir.path().join("A.java");
    let java = editorconfig_properties(&java_path);
    assert_eq!(java.get("indent_size"), Some("unset"));
    assert_eq!(java.get("tab_width"), Some("unset"));
    assert_eq!(editorconfig_overrides(&java_path).indent_width, None);

    let kt_path = dir.path().join("A.kt");
    let kt = editorconfig_properties(&kt_path);
    assert_eq!(kt.get("indent_size"), Some("unset"));
    assert_eq!(kt.get("tab_width"), Some("unset"));
    assert_eq!(editorconfig_overrides(&kt_path).indent_width, None);
}

#[test]
fn ancestor_and_section_order_preserve_formatter_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let outer = dir.path();
    let nested = outer.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(
        outer.join(".editorconfig"),
        "root = true\n[*]\nindent_size = 8\ncustom = inherited\ntrim_trailing_whitespace = true\n",
    )
    .unwrap();
    fs::write(
        nested.join(".editorconfig"),
        "[*]\nindent_size = 4\ncustom = unset\n[*.{java,kt}]\nindent_size = 2\ntrim_trailing_whitespace = false\n",
    )
    .unwrap();
    for file in ["A.java", "A.kt"] {
        let path = nested.join(file);
        let properties = editorconfig_properties(&path);
        assert_eq!(properties.get("indent_size"), Some("2"));
        assert_eq!(properties.get("custom"), Some("unset"));
        let overrides = editorconfig_overrides(&path);
        assert_eq!(overrides.indent_width, Some(2));
        assert_eq!(overrides.trim_trailing_whitespace, Some(false));
    }
}
