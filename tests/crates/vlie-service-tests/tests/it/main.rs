// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor service integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `scale` stays its own binary,
//! because it measures with the server's global allocator.

use vlie_test_support as _;

mod change_signature_refusal;
mod editor_legend;
mod inlay_hints;
mod invisible_reference;
mod kotlin_declaration_hints;
mod kotlin_property_types;
mod library_jar;
mod mapped_member_completion;
mod overload_navigation;
mod semantic_token_modifiers;
mod semantic_tokens;
mod signature_help;
mod splice;
mod sweep;
mod target;
mod test_jar;
mod usage_freshness;
