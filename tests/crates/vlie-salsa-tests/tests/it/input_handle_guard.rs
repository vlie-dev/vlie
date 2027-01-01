// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guard: every Salsa input handle is asserted to cross threads.
//!
//! `src/db.rs` asserts at compile time that the input handles are `Send` and
//! `Sync`. The compiler can't tell when an input is missing from that list,
//! so this test compares the list with the structs `#[salsa::input]` marks in
//! every source of the crate.

use std::collections::BTreeSet;
use std::path::Path;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use crate::rust_source::{
    each_level, group, is_ident, is_punct, read, rust_files, tokens, type_name,
};

/// The path an attribute names, without its arguments: `salsa::input` for
/// `#[salsa::input(debug)]`. `None` where `level` has no outer attribute at
/// `at`.
fn attribute(level: &[TokenTree], at: usize) -> Option<(String, TokenStream)> {
    if !is_punct(level.get(at), '#') {
        return None;
    }
    let mut content = group(level.get(at + 1), Delimiter::Bracket)?.into_iter();
    let mut path = String::new();
    let arguments = content.find_map(|token| match token {
        TokenTree::Group(arguments) => Some(arguments.stream()),
        token => {
            path.push_str(&token.to_string());
            None
        }
    });
    Some((path, arguments.unwrap_or_default()))
}

/// The structs of `stream` that `#[salsa::input]` marks, at any depth and
/// with any arguments, but in no item that only a test build has.
fn input_names(stream: TokenStream) -> Vec<String> {
    let mut names = Vec::new();
    let mut streams = vec![stream];
    while let Some(stream) = streams.pop() {
        let level: Vec<TokenTree> = stream.into_iter().collect();
        let mut at = 0;
        // What the attributes of the item at `at` say.
        let (mut input, mut test_only) = (false, false);
        while at < level.len() {
            if let Some((path, arguments)) = attribute(&level, at) {
                input |= path == "salsa::input" || path == "input";
                test_only |= path == "cfg" && arguments.to_string() == "test";
                at += 2;
                continue;
            }
            if input && is_ident(level.get(at), "struct") {
                names.extend(type_name(&level[at + 1..]));
                input = false;
            }
            let ends_item = match &level[at] {
                TokenTree::Group(content) => {
                    if !test_only {
                        streams.push(content.stream());
                    }
                    content.delimiter() == Delimiter::Brace
                }
                token => is_punct(Some(token), ';'),
            };
            if ends_item {
                (input, test_only) = (false, false);
            }
            at += 1;
        }
    }
    names
}

/// The types `stream` passes to `assert_send_sync::<T>()`.
fn asserted_names(stream: TokenStream) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    each_level(stream, &mut |level| {
        for (at, token) in level.iter().enumerate() {
            let turbofish = is_ident(Some(token), "assert_send_sync")
                && is_punct(level.get(at + 1), ':')
                && is_punct(level.get(at + 3), '<');
            if turbofish {
                names.extend(type_name(&level[at + 4..]));
            }
        }
    });
    names
}

/// The inputs of `source` that `assertions` leaves out.
fn missing(source: TokenStream, assertions: &BTreeSet<String>) -> Vec<String> {
    let mut names = input_names(source);
    names.retain(|name| !assertions.contains(name));
    names
}

/// An input is found wherever it is declared and whatever its attribute says,
/// and one that no assertion names is reported.
#[test]
fn an_input_with_no_assertion_is_reported() {
    let asserted = asserted_names(
        tokens("const _: fn() = || { assert_send_sync::<crate::inputs::Listed>(); };").unwrap(),
    );
    for (source, expected) in [
        ("#[salsa::input]\npub struct Listed { a: u8 }", None),
        ("#[salsa::input]\npub struct Plain { a: u8 }", Some("Plain")),
        (
            "#[salsa::input(debug, heap_size = f)]\n#[derive(Debug)]\npub struct Arguments {}",
            Some("Arguments"),
        ),
        (
            "/// One.\n#[ salsa :: input ] /* why */ pub(crate)\nstruct Spaced {}",
            Some("Spaced"),
        ),
        (
            "mod outer { mod inner { #[salsa::input] struct Nested {} } }",
            Some("Nested"),
        ),
        (
            "#[cfg(test)]\nmod checks { #[salsa::input] struct OfATest {} }",
            None,
        ),
        (
            "#[cfg(test)]\nuse a::b;\n#[salsa::input] struct AfterATest {}",
            Some("AfterATest"),
        ),
        ("#[salsa::tracked] struct Tracked {}", None),
        ("// #[salsa::input]\nstruct Comment {}", None),
    ] {
        assert_eq!(
            missing(tokens(source).unwrap(), &asserted),
            Vec::from_iter(expected),
            "{source}"
        );
    }
}

#[test]
fn every_input_handle_is_asserted_send_and_sync() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../crates/base/vlie-salsa/src");
    let asserted = asserted_names(read(&src.join("db.rs")));
    let mut inputs = 0;
    for path in rust_files(&src) {
        // A test module in a file of its own.
        if path.file_name().is_some_and(|name| name == "tests.rs") {
            continue;
        }
        let source = read(&path);
        inputs += input_names(source.clone()).len();
        assert_eq!(
            missing(source, &asserted),
            [] as [String; 0],
            "Salsa inputs in {} that `assert_send_sync` in src/db.rs doesn't list",
            path.display()
        );
    }
    assert!(inputs > 0, "found no Salsa input under {}", src.display());
}
