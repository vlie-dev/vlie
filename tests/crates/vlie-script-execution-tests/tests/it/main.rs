// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Script execution state, selection, resource limits and staged edit
//! contract tests.

use vlie_test_support as _;

mod edit_merge;
mod errors;
mod limits;
mod run;
mod selection;
mod semantic;
mod semantic_read;
mod snapshot;
mod support;
mod watch;

mod staged_contracts;

mod execution_boundaries;
