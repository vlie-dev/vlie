// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The indentation style shared by formatter settings and the formatter.

/// Indentation character style for formatted output.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum IndentStyle {
    /// Indent with ASCII spaces (`' '`).
    #[default]
    Spaces,
    /// Indent with ASCII tabs (`'\t'`).
    Tabs,
}
