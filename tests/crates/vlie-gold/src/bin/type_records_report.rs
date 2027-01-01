// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit runner for the full compiler type-record comparison report.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(report) = std::env::var_os("VLIE_TYPES_REPORT")
        .map(PathBuf::from)
        .or_else(|| std::env::args_os().nth(1).map(PathBuf::from))
    else {
        eprintln!(
            "usage: cargo run -p vlie-gold --bin type_records_report -- <output.jsonl> (or set VLIE_TYPES_REPORT)"
        );
        return ExitCode::FAILURE;
    };
    let (total, errors, disagreements) =
        vlie_gold::type_records::corpus::run_full_comparison(&report);
    eprintln!(
        "Compared {total} fixtures; {errors} capture or analysis errors; {disagreements} disagreements with recorded types"
    );
    ExitCode::SUCCESS
}
