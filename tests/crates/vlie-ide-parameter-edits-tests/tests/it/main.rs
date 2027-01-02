// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for parameter removal, reordering, and default parameter edits.

use vlie_test_support as _;

mod call_matching;
mod conflicts_and_overloads;
mod declaration_and_rewrite;
mod defaults_and_checks;
mod doc_tags;
mod edits_and_list;
mod effects_and_hoist;
mod parameter_docs;
mod parameter_edits;
mod provider_and_stale;
mod support;
