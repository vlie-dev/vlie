// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The oracle's view of the shared compiler key map: it looks up a parsed
//! compiler diagnostic by its key, fragment and symbol kind.

pub(crate) use vlie_diagnostics::CompilerKeyMap as KeyMap;

use super::parse::ToolDiagnostic;

/// The lookup of a parsed compiler diagnostic in the [`KeyMap`].
pub(crate) trait ToolCodes {
    /// The Vlie codes `d` maps to, narrowed by its fragment and its symbol
    /// kind.
    fn codes_of(&self, d: &ToolDiagnostic) -> Option<&[String]>;
}

impl ToolCodes for KeyMap {
    fn codes_of(&self, d: &ToolDiagnostic) -> Option<&[String]> {
        self.codes_narrowed(&d.key, d.fragment.as_deref(), d.kind.as_deref())
    }
}
