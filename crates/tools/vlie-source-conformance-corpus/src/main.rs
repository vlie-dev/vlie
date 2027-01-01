// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The corpus tools' entry point: downloading the upstream corpora, checking
//! the parser and HIR against them in process, and running `vlie check` on
//! real projects against their baselines. Run it through `cargo xtask corpus`
//! or `cargo xtask check-corpus`, which forward their arguments here
//! (ADR-0408).

use anyhow::Result;
use clap::Parser;
use std::process::ExitCode;
use vlie_source_conformance_corpus::cli::{Cli, run};

fn main() -> Result<ExitCode> {
    run(Cli::parse())
}
