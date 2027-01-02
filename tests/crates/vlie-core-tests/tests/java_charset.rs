// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use vlie_core::java_charset;

/// What a Java platform answers, one character set a line.
const PLATFORM: &str = include_str!("fixtures/java_charsets.txt");

/// Names from the documentation of the character sets a Java platform has.
#[test]
fn a_charset_answers_to_its_canonical_name_and_its_aliases_in_any_case() {
    for (name, canonical) in [
        ("UTF-8", "UTF-8"),
        ("utf-8", "UTF-8"),
        ("UTF8", "UTF-8"),
        ("utf8", "UTF-8"),
        ("US-ASCII", "US-ASCII"),
        ("ascii", "US-ASCII"),
        ("646", "US-ASCII"),
        ("ISO-8859-1", "ISO-8859-1"),
        ("latin1", "ISO-8859-1"),
        ("LATIN1", "ISO-8859-1"),
        ("ISO8859_1", "ISO-8859-1"),
        ("Cp1252", "windows-1252"),
        ("WINDOWS-1252", "windows-1252"),
        ("sjis", "Shift_JIS"),
        ("MS932", "windows-31j"),
        ("UTF-16", "UTF-16"),
        ("UTF-16LE", "UTF-16LE"),
        ("koi8_r", "KOI8-R"),
    ] {
        assert_eq!(java_charset(name), Some(canonical), "{name:?}");
    }
}

/// `Charset.forName` trims nothing and completes nothing.
#[test]
fn a_name_that_only_resembles_a_charset_names_none() {
    for name in [
        "",
        " ",
        "UTF",
        "UTF-9",
        "UTF 8",
        " UTF-8",
        "UTF-8 ",
        "UTF-8\0",
        "latin",
        "Cp125",
        "UTF-8,UTF-16",
        // The long s, which Unicode folds to an ASCII letter.
        "\u{17f}jis",
    ] {
        assert_eq!(java_charset(name), None, "{name:?}");
    }
}

/// Each name leads back to the line it stands in, in any case, so none stands
/// in two.
#[test]
fn no_name_belongs_to_two_charsets() {
    let lines: Vec<_> = PLATFORM
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    assert_eq!(lines.len(), 173);
    for line in lines {
        let (canonical, aliases) = line.split_once(':').unwrap();
        for name in std::iter::once(canonical).chain(aliases.split_whitespace()) {
            for spelling in [
                name.to_owned(),
                name.to_ascii_uppercase(),
                name.to_ascii_lowercase(),
            ] {
                assert_eq!(java_charset(&spelling), Some(canonical), "{spelling}");
            }
        }
    }
}
