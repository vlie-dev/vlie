// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Modifiers and Annotations ===

/// Parse a modifier list (annotations + keywords). Always emits `MODIFIER_LIST`.
pub(crate) fn parse_modifiers(p: &mut Parser) -> CompletedMarker {
    crate::parser::java::driver::run_modifiers(p)
}

/// Parse a single annotation: `@Name` or `@Name(value)` or `@Name(key = val, ...)`.
pub(crate) fn parse_annotation(p: &mut Parser) {
    crate::parser::java::driver::run_annotation(p);
}
