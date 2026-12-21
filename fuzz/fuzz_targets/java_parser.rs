// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the Java lexer and parser: any UTF-8 input must parse without a
//! panic, into a tree that holds exactly the input text.

#![no_main]

use libfuzzer_sys::fuzz_target;
use vlie_parser::{AstNode, ParseMode, parse_java};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    for mode in [ParseMode::Full, ParseMode::Diet] {
        let parse = parse_java(text, mode);
        assert_eq!(parse.tree().syntax().text().to_string(), text);
    }
});
