// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public inference context, state, table, walk fact, and write scan
//! tests.

use vlie_test_support as _;

mod context_env;
mod context_fixup;
mod context_root;
mod expression_walk;
mod hooks;
mod pcla;
mod refinements;
mod resolution_facts;
mod state;
mod support;
mod table;
mod utils;
mod walk_query_hooks;
mod when_case;
