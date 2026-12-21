// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the whole analysis pipeline on one file (REQ-9892): any UTF-8 input,
//! as Java or as Kotlin, must produce diagnostics through the driver without
//! a crash. A panic inside analysis is allowed only as the internal-error
//! diagnostic the driver turns it into, so the fuzzer finds every panic as a
//! diagnostic in the output and every stack overflow as a crash.
//!
//! Seed it with real files so libFuzzer mutates corpus code, such as deleted
//! brackets, truncations and duplicated blocks. The first byte of an input
//! picks the language, so one seed directory exercises both.

#![no_main]

use libfuzzer_sys::fuzz_target;
use vlie_analysis::driver::{Jobs, Schedule, diagnostics_for};
use vlie_common::Language;
use vlie_salsa::TestDb;

fuzz_target!(|data: &[u8]| {
    let Some((&selector, rest)) = data.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let language = if selector % 2 == 0 {
        Language::Java
    } else {
        Language::Kotlin
    };
    let mut db = TestDb::new();
    let (file, _) = db.add_file_lang(text, language);
    // An unsealed workspace analyzes every file clean, which would fuzz
    // nothing past the parser.
    db.seal_workspace();
    let reports = diagnostics_for(db.db(), &[file], &Schedule::Given, Jobs::Serial)
        .expect("nothing writes to the database, so nothing cancels");
    assert_eq!(reports.len(), 1);
});
