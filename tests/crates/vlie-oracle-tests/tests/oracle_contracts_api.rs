// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compiler runner, staging, parsing and parity report contracts.

use vlie_test_support as _;

#[path = "oracle_contracts/annotation.rs"]
mod annotation;
#[path = "oracle_contracts/examples.rs"]
mod examples;
#[path = "oracle_contracts/examples_and_report.rs"]
mod examples_and_report;
#[path = "oracle_contracts/files.rs"]
mod files;
#[path = "oracle_contracts/javac.rs"]
mod javac;
#[path = "oracle_contracts/jdk.rs"]
mod jdk;
#[path = "oracle_contracts/kotlinc.rs"]
mod kotlinc;
#[path = "oracle_contracts/oracle.rs"]
mod oracle;
#[path = "oracle_contracts/oracle_modes.rs"]
mod oracle_modes;
#[path = "oracle_contracts/pair.rs"]
mod pair;
#[path = "oracle_contracts/parse.rs"]
mod parse;
#[path = "oracle_contracts/project.rs"]
mod project;
#[path = "oracle_contracts/report.rs"]
mod report;
#[path = "oracle_contracts/runs.rs"]
mod runs;
#[path = "oracle_contracts/staged.rs"]
mod staged;
#[path = "oracle_contracts/test_dependencies.rs"]
mod test_dependencies;
#[path = "oracle_contracts/testdata.rs"]
mod testdata;
#[path = "oracle_contracts/type_records.rs"]
mod type_records;
#[path = "oracle_contracts/verdict.rs"]
mod verdict;
#[path = "oracle_contracts/verdict_compact.rs"]
mod verdict_compact;
#[path = "oracle_contracts/verdict_kotlin.rs"]
mod verdict_kotlin;
#[path = "oracle_contracts/verdict_runner.rs"]
mod verdict_runner;
