// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Starlark script host, plugin and rule evaluation, argument schema,
//! and sandbox contract tests.

use vlie_test_support as _;

mod answers;
mod api;
mod arguments;
mod cancellation;
mod edits;
mod limits;
mod parts;
mod semantic;
mod support;

mod ext_contracts;
mod starlark_argument_schema;
mod starlark_plugins;
mod starlark_rules;
