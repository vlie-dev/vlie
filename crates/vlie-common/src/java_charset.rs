// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The character sets javac's `-encoding` accepts, as the Java platform
//! names them (ADR-0545, ADR-0546).
//!
//! javac looks an encoding up with `Charset.forName`, which matches a
//! charset's canonical name or one of its aliases without regard to case.
//! The table is `Charset.availableCharsets()` of the reference JDK, so a name
//! javac accepts is never reported as unknown.

#[path = "java_charsets_table.rs"]
mod table;

/// The canonical name of the Java character set `name` names, matched as
/// `Charset.forName` matches it, or `None` when the Java platform has none
/// by that name.
///
/// ```
/// # use vlie_test_support as _;
/// assert_eq!(vlie_common::java_charset("utf8"), Some("UTF-8"));
/// assert_eq!(vlie_common::java_charset("Cp1252"), Some("windows-1252"));
/// assert_eq!(vlie_common::java_charset("UNSUPPORTED"), None);
/// ```
pub fn java_charset(name: &str) -> Option<&'static str> {
    table::JAVA_CHARSETS
        .iter()
        .find(|(canonical, aliases)| {
            canonical.eq_ignore_ascii_case(name)
                || aliases.iter().any(|a| a.eq_ignore_ascii_case(name))
        })
        .map(|(canonical, _)| *canonical)
}
