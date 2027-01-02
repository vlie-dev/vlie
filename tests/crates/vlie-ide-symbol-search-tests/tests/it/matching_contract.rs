// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_symbol_search::workspace_symbols::matching::{camel_case_matches, humps, score};

#[test]
fn hump_boundaries_cover_separators_acronyms_and_digits() {
    for (name, expected) in [
        ("", vec![]),
        ("__$$", vec![]),
        ("___HTTP2$$Response_", vec!["HTTP", "2", "Response"]),
        ("a99B0c", vec!["a", "99", "B", "0", "c"]),
        ("éclairÀLaMode", vec!["éclair", "ÀLa", "Mode"]),
        ("foo$Bar_baz", vec!["foo", "Bar", "baz"]),
    ] {
        assert_eq!(humps(name), expected, "{name}");
    }
}

/// A tiny exhaustive reference computes every prefix concatenation for a
/// few humps. It is intentionally bounded to short, generated ASCII words.
fn spelled(humps: &[&str]) -> Vec<String> {
    let mut prefixes = vec![String::new()];
    let mut answers = Vec::new();
    for hump in humps {
        let mut next = Vec::new();
        for previous in &prefixes {
            for end in 1..=hump.len() {
                let joined = format!("{previous}{}", &hump[..end]);
                answers.push(joined.clone());
                next.push(joined);
            }
        }
        prefixes = next;
    }
    answers
}

#[test]
fn generated_hump_prefixes_agree_with_the_complete_small_model() {
    let pieces = ["a", "aa", "ab", "b", "ba", "bb"];
    let queries = (0..=6)
        .flat_map(|len| {
            (0..(1 << len)).map(move |bits| {
                (0..len)
                    .map(|offset| if bits & (1 << offset) == 0 { 'a' } else { 'b' })
                    .collect::<String>()
            })
        })
        .collect::<Vec<_>>();
    for first in pieces {
        for middle in pieces {
            for last in pieces {
                let name = format!("{first}_{middle}_{last}");
                let expected = spelled(&[first, middle, last]);
                for query in &queries {
                    assert_eq!(
                        camel_case_matches(&name, query),
                        expected.contains(query),
                        "{name} / {query}"
                    );
                }
            }
        }
    }
}

#[test]
fn unicode_rank_distinguishes_prefix_hump_substring_and_typos() {
    let cases = [
        ("Ångström", "Ång", 801),
        ("Ångström", "ång", 800),
        ("ÄppleÖl", "ÄÖ", 900),
        ("ÄppleÖl", "äö", 600),
        ("värdeÄpple", "äpp", 500),
        ("värdeÄpple", "vpl", 300),
        ("värdeÄpple", "vzz", 100),
        ("plain", "", 801),
        ("", "", 1001),
    ];
    for (name, query, expected) in cases {
        assert_eq!(
            score(name, query, &query.to_lowercase()),
            expected,
            "{name} / {query}"
        );
    }
}
