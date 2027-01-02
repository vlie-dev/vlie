// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source-conformance and real-project corpus reader, catalog,
//! comparison, and report contract tests.

use vlie_test_support as _;

mod cli;
mod compare_contract;
mod corpus_check;
mod project_catalog;
mod project_corpus_cache_and_run;
mod project_corpus_sync_and_jdk;
mod project_report_contract;
mod project_report_output;
mod source_check_public;
mod source_corpus_check_and_reports;
mod source_corpus_cli_and_toolchains;
mod support;
