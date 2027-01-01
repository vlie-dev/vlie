// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the Java lexer and parser: any UTF-8 input must parse without a
//! panic, into a tree that holds exactly the input text. The name of a file
//! picks the entry point, so each input is parsed as a compilation unit and as
//! a module declaration, in full and without its bodies.

#![no_main]

use libfuzzer_sys::fuzz_target;
use vlie_core::Language;
use vlie_fuzz::on_analysis_stack;
use vlie_parse_queries::{ParseMode, parse_text};

fuzz_target!(|data: &[u8]| {
    on_analysis_stack(data, |bytes| {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return;
        };
        for path in ["A.java", "module-info.java"] {
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let parse = parse_text(path, text, Language::Java, mode);
                assert_eq!(parse.cst().text().to_string(), text);
            }
        }
    });
});
