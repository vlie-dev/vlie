// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The import-ordering choices shared by formatter settings and the import
//! layout they configure.

/// Where a Java file's `import static` declarations sit relative to its
/// single-type and on-demand imports.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum StaticImports {
    /// After the type imports, in a section of their own.
    #[default]
    Last,
    /// Before the type imports, in a section of their own.
    First,
}

impl StaticImports {
    /// Parses the `static_imports` setting value.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "last" => Some(Self::Last),
            "first" => Some(Self::First),
            _ => None,
        }
    }
}

/// Where a Kotlin file's aliased imports (`import a.B as C`) sit relative to
/// its other imports.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum AliasImports {
    /// Among the other imports, in path order.
    #[default]
    Sorted,
    /// After the other imports, in a section of their own.
    Last,
}

impl AliasImports {
    /// Parses the `alias_imports` setting value.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "sorted" => Some(Self::Sorted),
            "last" => Some(Self::Last),
            _ => None,
        }
    }
}
