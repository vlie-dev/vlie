// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Built-in quick-fix and code-action registry, resolution, and
//! fixpoints.

#[cfg(test)]
use vlie_test_support as _;

pub mod fixes;

use vlie_ide_symbol_queries::{callables, cursor_scope, navigation, semantic};
use vlie_ide_edit::{add_override, formatting, importable, imports, replace_text, transaction};
use vlie_ide_rename::rename;
use vlie_ide_symbol_search::workspace_symbols;
