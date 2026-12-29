// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Arguments ===

/// Parse a type argument list: `<in T, out U, *>`
pub(crate) fn parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    driver::run_parse_type_arg_list(p)
}
