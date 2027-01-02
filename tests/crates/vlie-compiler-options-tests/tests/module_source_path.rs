// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which `--module-source-path` values javac rejects, and in which words.

use vlie_test_support as _;

use proptest::prelude::*;
use vlie_compiler_options::JavacOptions;

const SEPARATOR: char = if cfg!(windows) { ';' } else { ':' };

fn parse(values: &[&str]) -> JavacOptions {
    let args: Vec<String> = values
        .iter()
        .flat_map(|value| ["--module-source-path".to_owned(), (*value).to_owned()])
        .collect();
    JavacOptions::parse(&args)
}

/// What javac says of `value`, or `None` when it takes it.
#[track_caller]
fn rejection(value: &str) -> Option<String> {
    let mut options = parse(&[value]);
    match options.rejected.pop() {
        Some((option, reason)) => {
            assert_eq!(option, "--module-source-path");
            assert_eq!(options.rejected, [], "`{value}` is rejected once");
            assert_eq!(options.module_source_path, None, "`{value}`");
            Some(reason)
        }
        None => {
            assert_eq!(options.module_source_path.as_deref(), Some(value));
            None
        }
    }
}

fn illegal_star(path: &str) -> Option<String> {
    Some(format!("illegal use of * in {path}"))
}

fn mismatched() -> Option<String> {
    Some("mismatched braces".to_owned())
}

#[test]
fn a_star_is_a_whole_segment_after_a_separator() {
    for value in ["", "src", "/*", "src/*", "src/*/", "src/*/java", "a//*//b"] {
        assert_eq!(rejection(value), None, "`{value}`");
    }
    for value in [
        "*",
        "*/src",
        "src*",
        "src/*java",
        "src/**",
        "a/*/b/*",
        "a/*/*",
        "a/*/b*",
    ] {
        assert_eq!(rejection(value), illegal_star(value), "`{value}`");
    }
}

/// On Unix a `\` is a character of a name, so a `*` after it stands inside a
/// segment.
#[test]
fn only_the_platform_s_separators_end_a_segment() {
    let expected = if cfg!(windows) {
        None
    } else {
        illegal_star(r"src\*")
    };
    assert_eq!(rejection(r"src\*"), expected);
    assert_eq!(rejection("src/*"), None);
}

#[test]
fn unpaired_braces_are_rejected() {
    for value in [
        "{", "}", "a}", "{a", "{a,b", "{{a}", "{a}}", "}{", "a/{b/{c}",
    ] {
        assert_eq!(rejection(value), mismatched(), "`{value}`");
    }
    for value in ["{}", "{a}", "{,}", "{{a}}", "{a,{b,c}}", "{a}{b}"] {
        assert_eq!(rejection(value), None, "`{value}`");
    }
}

#[test]
fn a_comma_outside_braces_is_part_of_a_name() {
    assert_eq!(rejection("a,b/*"), None);
    assert_eq!(rejection("a,b*"), illegal_star("a,b*"));
    assert_eq!(rejection("{x,y},b*"), illegal_star("x,b*"));
}

/// javac expands the leftmost alternatives first and stops at the first path
/// that breaks the rule.
#[test]
fn the_message_names_the_first_rejected_path_in_javacs_order() {
    for (value, path) in [
        ("{ok,b*c}{x*y}", "okx*y"),
        ("{a/,b}*", "b*"),
        ("{a,b/}*", "a*"),
        ("{a/,b/}{*,x*}", "a/x*"),
        ("x/{ok,{ok2,a*b}}", "x/a*b"),
        ("{a/*,b}{/c,d}{/e,f*}", "a/*/cf*"),
        ("{a/*,b}/{*,c}", "a/*/*"),
        ("{p,q}{r,s}*", "pr*"),
        ("src/{*,m}{/x,y}", "src/*y"),
    ] {
        assert_eq!(rejection(value), illegal_star(path), "`{value}`");
    }
}

/// javac expands the braces of every part before it looks at a `*`.
#[test]
fn unpaired_braces_of_a_later_part_come_before_an_earlier_star() {
    let value = |parts: [&str; 2]| parts.join(&SEPARATOR.to_string());
    assert_eq!(rejection(&value(["a*b", "{x"])), mismatched());
    assert_eq!(rejection(&value(["a*b", "{x}"])), illegal_star("a*b"));
    assert_eq!(rejection(&value(["src/*", "x*"])), illegal_star("x*"));
    assert_eq!(rejection(&value(["x*", "y*"])), illegal_star("x*"));
    assert_eq!(rejection(&value(["src/*", "lib/*"])), None);
}

/// `module=path` names a module's own path, whose text javac doesn't expand.
/// The name holds ASCII letters and digits, `$`, `_` and `.` alone.
#[test]
fn a_module_specific_path_is_taken_as_written() {
    for value in ["m=a*b", "a.b_c$1=*", "M9={x", "m=", "m=a=b*"] {
        assert_eq!(rejection(value), None, "`{value}`");
    }
    for value in ["modulé=a*b", "a-b=c*", "=a*", "a/b=c*", "m n=c*"] {
        assert_eq!(rejection(value), illegal_star(value), "`{value}`");
    }
}

/// The file manager keeps no module source path once it rejected one.
#[test]
fn a_later_value_replaces_an_accepted_one_and_no_rejected_one() {
    let kept = |values: &[&str]| parse(values).module_source_path;
    assert_eq!(kept(&["m=a", "n=b"]).as_deref(), Some("n=b"));
    assert_eq!(kept(&["a*b", "m=src"]), None);
    assert_eq!(kept(&["m=src", "a*b"]), None);
}

#[test]
fn a_deep_or_wide_pattern_is_decided_in_linear_space() {
    let doubled = "{a,b}".repeat(64);
    assert_eq!(rejection(&format!("{doubled}/*")), None);
    assert_eq!(
        rejection(&format!("{doubled}*")),
        illegal_star(&format!("{}*", "a".repeat(64)))
    );
    let depth = 20_000;
    let nested = format!("{}a*{}", "{".repeat(depth), "}".repeat(depth));
    assert_eq!(rejection(&nested), illegal_star("a*"));
    assert_eq!(rejection(&nested[1..]), mismatched());
}

/// javac's own algorithm, written as `Locations` runs it: every path in
/// expansion order, then the first one with a misplaced `*`.
fn javacs_answer(value: &str) -> Option<String> {
    let mut paths = Vec::new();
    for part in value.split(SEPARATOR) {
        if !expand(part, &mut paths) {
            return mismatched();
        }
    }
    let separator = |c: char| c == '/' || c == std::path::MAIN_SEPARATOR;
    paths
        .into_iter()
        .find(|path| {
            path.split_once('*').is_some_and(|(before, after)| {
                !before.ends_with(separator)
                    || !(after.is_empty() || after.starts_with(separator))
                    || after.contains('*')
            })
        })
        .and_then(|path| illegal_star(&path))
}

/// Adds the paths of `value` to `paths`; `false` when its braces don't pair.
fn expand(value: &str, paths: &mut Vec<String>) -> bool {
    let Some(open) = value.find(['{', '}']) else {
        paths.push(value.to_owned());
        return true;
    };
    let mut depth = 0usize;
    let mut alternatives = vec![String::new()];
    for (at, c) in value[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return false,
            '}' => depth -= 1,
            _ => {}
        }
        match (c, depth) {
            ('{', 1) => {}
            ('}', 0) => {
                let rest = &value[open + at + 1..];
                return alternatives
                    .iter()
                    .all(|chosen| expand(&format!("{}{chosen}{rest}", &value[..open]), paths));
            }
            (',', 1) => alternatives.push(String::new()),
            _ => alternatives.last_mut().unwrap().push(c),
        }
    }
    false
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 4_000,
        rng_seed: proptest::test_runner::RngSeed::Fixed(1),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn any_pattern_is_answered_as_writing_out_its_paths_answers_it(
        tokens in prop::collection::vec(
            prop::sample::select(vec!["{", "}", ",", "*", "/", "a", "b", "/*", "{a,", "}/", ":"]),
            0..14,
        )
    ) {
        let value = tokens.concat();
        prop_assert_eq!(rejection(&value), javacs_answer(&value), "`{}`", value);
    }
}
