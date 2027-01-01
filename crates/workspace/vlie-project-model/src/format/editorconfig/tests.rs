// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests of the EditorConfig core. The official core test suite runs against
//! the `editorconfig` example of this crate in CI.

use super::parser::parse;
use super::*;

fn matches(name: &str, relative: &str) -> bool {
    Glob::new(name).matches(relative)
}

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
fn only_the_preamble_sets_root() {
    assert!(parse("root = false\nROOT = True\n[*]\n").root);
    assert!(!parse("[*]\nroot = true\n").root);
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
        let glob = Glob::new(&format!("f{{{lo}..{hi}}}"));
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
