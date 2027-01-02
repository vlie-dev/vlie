// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use vlie_project_model::format::{
    EditorConfigLookup, EditorConfigProperties, SpecVersion, editorconfig_overrides,
    editorconfig_properties,
};

/// The properties of `file` under a root `.editorconfig` holding `sections`.
fn resolve(sections: &str, file: &str) -> Vec<(String, String)> {
    let root = std::path::Path::new(if cfg!(windows) {
        r"C:\project"
    } else {
        "/project"
    });
    let mut source = vlie_test_mocks::editorconfig::MemoryEditorConfigSource::new(root);
    source.insert(".editorconfig", format!("root = true\n{sections}"));
    pairs(&EditorConfigLookup::default().properties_from(&root.join(file), &source))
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

/// Exercise the production lookup's glob and property path with an isolated
/// configuration. Source files need not exist, including long names.
struct Matcher {
    root: tempfile::TempDir,
}

impl Matcher {
    fn new(name: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join(".editorconfig"),
            format!("root=true\n[{name}]\nmatched=yes\n"),
        )
        .unwrap();
        Self { root }
    }

    fn matches(&self, relative: &str) -> bool {
        editorconfig_properties(&self.root.path().join(relative)).get("matched") == Some("yes")
    }
}

fn matches(name: &str, relative: &str) -> bool {
    Matcher::new(name).matches(relative)
}

#[test]
fn only_the_preamble_sets_root() {
    let outer = tempfile::tempdir().unwrap();
    std::fs::write(
        outer.path().join(".editorconfig"),
        "root=true\n[*]\nfrom_outer=yes\n",
    )
    .unwrap();
    let inner = outer.path().join("inner");
    std::fs::create_dir(&inner).unwrap();
    let file = inner.join("A.kt");
    std::fs::write(
        inner.join(".editorconfig"),
        "root = false\nROOT = True\n[*]\n",
    )
    .unwrap();
    assert_eq!(editorconfig_properties(&file).get("from_outer"), None);
    std::fs::write(inner.join(".editorconfig"), "[*]\nroot = true\n").unwrap();
    assert_eq!(
        editorconfig_properties(&file).get("from_outer"),
        Some("yes")
    );
}

/// EditorConfig's `**` matches any string, `/` included, wherever it sits.
#[test]
fn glob_translation_follows_editorconfig_semantics() {
    assert!(matches("src/**.java", "src/D.java"));
    assert!(matches("src/**.java", "src/a/b/C.java"));
    assert!(!matches("src/**.java", "lib/C.java"));
    assert!(matches("**/a/**.java", "src/a/b/C.java"));
    assert!(matches("*.java", "src/a/C.java"));
    assert!(matches("*", "x/y.kt"));
    assert!(matches("src/*.java", "src/C.java"));
    assert!(!matches("src/*.java", "src/a/C.java"));
    assert!(matches("/src/*.java", "src/C.java"));
    assert!(!matches("/A.java", "src/A.java"));
    assert!(matches("*.{java,kt}", "a/B.kt"));
    assert!(!matches("*.{java,kt}", "a/B.kts"));
    assert!(matches("{one}.kt", "{one}.kt"));
    assert!(matches("[ab].kt", "a.kt"));
    assert!(!matches("[!ab].kt", "a.kt"));
    assert!(matches("?.kt", "z.kt"));
    assert!(!matches("?.kt", "zz.kt"));
}

#[test]
fn a_double_star_between_slashes_may_match_no_directory() {
    for path in ["src/A.kt", "src/a/A.kt", "src/a/b/A.kt"] {
        assert!(matches("src/**/*.kt", path), "{path}");
    }
    assert!(matches("**/A.kt", "A.kt"));
    assert!(!matches("src/**/A.kt", "srcA.kt"));
}

#[test]
fn brackets_hold_literals_and_ranges() {
    assert!(matches(r"[\]ab].kt", "].kt"));
    assert!(matches("[-ab].kt", "-.kt"));
    assert!(matches("[!-a].kt", "b.kt"));
    assert!(!matches("[!-a].kt", "-.kt"));
    assert!(matches("[d-g].kt", "e.kt"));
    assert!(matches("[{,}].kt", ",.kt"));
    assert!(matches("{[,],b}.kt", ",.kt"));
    // A bracket holding a `/` is literal text.
    assert!(matches("ab[e/]cd", "ab[e/]cd"));
    assert!(!matches("ab[e/]cd", "abecd"));
    assert!(matches("a<b>.kt", "a<b>.kt"));
}

#[test]
fn an_integer_range_matches_exactly_its_integers() {
    for (lo, hi) in [(1, 3), (3, 120), (-12, -3), (-5, 105), (0, 1000), (98, 201)] {
        let glob = Matcher::new(&format!("f{{{lo}..{hi}}}"));
        for n in -130..=1100 {
            assert_eq!(
                glob.matches(&format!("f{n}")),
                (lo..=hi).contains(&n),
                "{n} in {lo}..{hi}"
            );
        }
    }
    let widest = format!("{{{}..{}}}", i64::MIN, i64::MAX);
    for n in [i64::MIN, -1, 0, i64::MAX] {
        assert!(matches(&widest, &n.to_string()), "{n}");
    }
    assert!(!matches("{3..120}", "060"));
    // A range must ascend; otherwise the braces are literal.
    assert!(matches("{3..1}", "{3..1}"));
    assert!(!matches("{3..1}", "2"));
}

#[test]
fn an_integer_range_has_no_size_limit() {
    // Around the largest signed and unsigned 64-bit integers, and far past.
    for (lo, inside, hi, outside) in [
        (
            "9223372036854775808",
            "9223372036854775809",
            "9223372036854775810",
            "9223372036854775811",
        ),
        (
            "-18446744073709551618",
            "-18446744073709551617",
            "-18446744073709551616",
            "-18446744073709551619",
        ),
    ] {
        let name = format!("{{{lo}..{hi}}}");
        assert!(matches(&name, inside), "{inside} in {name}");
        assert!(!matches(&name, outside), "{outside} in {name}");
    }
    let huge = "9".repeat(500);
    assert!(matches(&format!("{{1..{huge}}}"), &huge));
}

#[test]
fn an_escaped_slash_anchors_like_a_slash() {
    for name in [r"src\/A.kt", r"\/src/A.kt"] {
        assert!(matches(name, "src/A.kt"), "{name}");
        assert!(!matches(name, "nested/src/A.kt"), "{name}");
    }
    assert!(matches(r"src\/**\/A.kt", "src/A.kt"));
}

#[test]
fn adjacent_recursive_directories_may_each_match_nothing() {
    for name in ["src/**/**/A.kt", "src/**/**/**/A.kt", "**/**/A.kt"] {
        for path in ["src/A.kt", "src/a/A.kt", "src/a/b/c/A.kt"] {
            assert!(matches(name, path), "{name} {path}");
        }
        assert!(!matches(name, "src/B.kt"), "{name}");
    }
}

#[test]
fn braces_nest_as_deeply_as_a_name_allows() {
    let name = format!("{}a{}", "{x,".repeat(250), "}".repeat(250));
    assert!(matches(&name, "a"));
    assert!(matches(&name, "x"));
    assert!(!matches(&name, "y"));
}

#[test]
fn an_escape_inside_braces_makes_them_no_range() {
    for name in [
        r"{1\..3}",
        r"{1\.\.3}",
        r"{\1..3}",
        r"{1..\3}",
        r"{1..3\}",
        r"\{1..3}",
    ] {
        assert!(matches(name, "{1..3}"), "{name}");
        assert!(!matches(name, "2"), "{name}");
    }
    assert!(matches(r"{\-1..3}", "{-1..3}"));
    assert!(!matches(r"{\-1..3}", "2"));
    // A range beside an escape, or as an alternative, is still one.
    assert!(matches(r"\{{1..3}", "{2"));
    assert!(matches("{a,{1..3}}", "2"));
}

#[test]
fn editorconfig_lookup_respects_source_boundary_and_skips_invalid_documents() {
    use std::path::Path;
    use vlie_test_mocks::editorconfig::MemoryEditorConfigSource;
    let root = Path::new(if cfg!(windows) {
        r"C:\project"
    } else {
        "/project"
    });
    let mut source = MemoryEditorConfigSource::new(root);
    source.insert(
        root.parent().unwrap().join(".editorconfig"),
        "[*]\nforbidden = true\n",
    );
    source.insert(
        ".editorconfig",
        "[*]\nkey = root\n[*.kt]\nindent_size = 4\n",
    );
    source.insert("a/.editorconfig", b"\xff");
    source.insert("a/b/.editorconfig", "[*]\nkey = leaf\n");
    let properties = EditorConfigLookup::default().properties_from(&root.join("a/b/A.kt"), &source);
    assert_eq!(
        pairs(&properties),
        owned(&[("indent_size", "4"), ("key", "leaf"), ("tab_width", "4")])
    );

    source.insert("a/b/.editorconfig", "root = true\n[*]\nkey = leaf\n");
    let properties = EditorConfigLookup::default().properties_from(&root.join("a/b/A.kt"), &source);
    assert_eq!(pairs(&properties), owned(&[("key", "leaf")]));
}

#[test]
fn editorconfig_port_uses_last_matching_section_after_a_large_invalid_file() {
    use std::path::Path;
    use vlie_test_mocks::editorconfig::MemoryEditorConfigSource;
    let root = Path::new(if cfg!(windows) {
        r"C:\project"
    } else {
        "/project"
    });
    let mut files = MemoryEditorConfigSource::new(root);
    files.insert(
        ".editorconfig",
        "[*]\nkey = root\n[*.{java,kt}]\nkey = language\n[*.java]\nkey = java\n",
    );
    files.insert("nested/.editorconfig", vec![b'x'; 1024 * 1024 + 1]);
    for (name, value) in [("A.java", "java"), ("A.kt", "language"), ("A.txt", "root")] {
        let properties =
            EditorConfigLookup::default().properties_from(&root.join("nested").join(name), &files);
        assert_eq!(pairs(&properties), owned(&[("key", value)]));
    }
}

#[test]
fn editorconfig_source_contract_holds_for_memory_and_workspace_files() {
    use std::path::Path;
    use vlie_project_model::format::editorconfig::{
        EditorConfigSource, WorkspaceEditorConfigSource,
    };
    use vlie_test_mocks::editorconfig::MemoryEditorConfigSource;
    fn contract(source: &impl EditorConfigSource, root: &Path) {
        use std::io::ErrorKind;
        assert!(source.contains(root));
        let file = root.join(".editorconfig");
        assert_eq!(source.read(&file, 3).unwrap(), "a=b");
        assert_eq!(
            source.read(&file, 2).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            source.read(&root.join("invalid"), 8).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert_eq!(
            source.read(&root.join("missing"), 8).unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut memory = MemoryEditorConfigSource::new(root);
    memory.insert(".editorconfig", "a=b");
    memory.insert("invalid", [0xff]);
    contract(&memory, root);
    std::fs::write(root.join(".editorconfig"), b"a=b").unwrap();
    std::fs::write(root.join("invalid"), [0xff]).unwrap();
    contract(&WorkspaceEditorConfigSource, root);
}
