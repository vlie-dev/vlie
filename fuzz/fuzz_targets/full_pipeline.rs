// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fuzzes the whole analysis pipeline on one file (REQ-9892): any UTF-8 input,
//! as Java or as Kotlin, must produce diagnostics through the driver without
//! a crash. The driver turns a panic into the internal-error diagnostic, but
//! `libfuzzer-sys` aborts in the panic hook, which runs before the driver can
//! catch anything, so every panic is a crash here, as a stack overflow is.
//!
//! The file is alone in its workspace, without a JDK or a library, so the
//! types it names from either are unresolved.
//!
//! Seed it with real files so libFuzzer mutates corpus code, such as deleted
//! brackets, truncations and duplicated blocks. The first byte of an input
//! picks what the rest is, so one seed directory exercises all of them.

#![no_main]

use libfuzzer_sys::fuzz_target;
use vlie_analysis::driver::{Jobs, Schedule, diagnostics_for};
use vlie_common::Language;
use vlie_fuzz::on_analysis_stack;
use vlie_salsa::TestDb;

fuzz_target!(|data: &[u8]| on_analysis_stack(data, analyze));

fn analyze(data: &[u8]) {
    let Some((&selector, rest)) = data.split_first() else {
        return;
    };
    let Ok(text) = std::str::from_utf8(rest) else {
        return;
    };
    let (path, language) = match selector % 4 {
        0 => ("src/A.java", Language::Java),
        1 => ("src/A.kt", Language::Kotlin),
        2 => ("src/a.kts", Language::KotlinScript),
        _ => ("src/module-info.java", Language::Java),
    };
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at(path, text, language);
    // An unsealed workspace analyzes every file clean, which would fuzz
    // nothing past the parser.
    db.seal_workspace();
    // The schedule of `vlie check`, which forces every body before it
    // collects a file's diagnostics.
    let reports = diagnostics_for(db.db(), &[file], &Schedule::LongestFirst, Jobs::Serial)
        .expect("nothing writes to the database, so nothing cancels");
    assert_eq!(reports.len(), 1);
    assert!(!reports[0].partial);
}
