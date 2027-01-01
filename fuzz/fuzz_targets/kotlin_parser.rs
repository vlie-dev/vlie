// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the Kotlin lexer and parser: any UTF-8 input must parse without a
//! panic, into a tree that holds exactly the input text. Each input is parsed
//! as a source file and as a script, in full and without its bodies.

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
        for (path, language) in [
            ("A.kt", Language::Kotlin),
            ("a.kts", Language::KotlinScript),
        ] {
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let parse = parse_text(path, text, language, mode);
                assert_eq!(parse.cst().text().to_string(), text);
            }
        }
    });
});
