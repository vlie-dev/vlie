// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical Java and Kotlin import ordering and layout rules.
//!
//! Shared between the formatter and `vlie-service`'s `ImportBlock` so quick
//! fixes, completion auto-imports, organize-imports actions, and formatting
//! agree on import grouping and ordering.

use std::cmp::Ordering;

use vlie_common::Language;

/// Import group kind matching Java and Kotlin syntax.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ImportKind {
    /// Java `import module m;`.
    Module,
    /// Single-type or wildcard import (Java and Kotlin).
    Type,
    /// Java `import static ...;`.
    Static,
}

/// Comparable key describing one import declaration.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ImportKey<'a> {
    /// Whether this is a module, type, or static import.
    pub kind: ImportKind,
    /// Dotted import path (ending with `.*` for on-demand imports).
    pub path: &'a str,
    /// Optional Kotlin `as` alias.
    pub alias: Option<&'a str>,
}

/// Configurable import-layout policy for Java and Kotlin files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportLayout {
    /// Ordered Java import sections. Defaults to `[Module, Type, Static]`.
    pub java_groups: Vec<ImportKind>,
}

impl Default for ImportLayout {
    fn default() -> Self {
        Self {
            java_groups: vec![ImportKind::Module, ImportKind::Type, ImportKind::Static],
        }
    }
}

impl ImportLayout {
    /// Compares two imports according to this layout for `language`.
    pub fn compare(&self, language: Language, a: ImportKey<'_>, b: ImportKey<'_>) -> Ordering {
        match language {
            Language::Java => self
                .java_rank(a.kind)
                .cmp(&self.java_rank(b.kind))
                .then_with(|| a.path.cmp(b.path))
                .then_with(|| a.alias.cmp(&b.alias)),
            _ => a.path.cmp(b.path).then_with(|| a.alias.cmp(&b.alias)),
        }
    }

    /// Returns whether two adjacent imports belong to the same blank-line
    /// section in `language`.
    pub fn same_section(&self, language: Language, a: ImportKey<'_>, b: ImportKey<'_>) -> bool {
        match language {
            Language::Java => self.java_rank(a.kind) == self.java_rank(b.kind),
            _ => true,
        }
    }

    /// Formats a single import declaration line for `language`.
    pub fn format_statement(&self, language: Language, key: ImportKey<'_>) -> String {
        match language {
            Language::Java => match key.kind {
                ImportKind::Module => format!("import module {};", key.path),
                ImportKind::Type => format!("import {};", key.path),
                ImportKind::Static => format!("import static {};", key.path),
            },
            _ => match key.alias {
                Some(alias) => format!("import {} as {alias}", key.path),
                None => format!("import {}", key.path),
            },
        }
    }

    fn java_rank(&self, kind: ImportKind) -> usize {
        self.java_groups
            .iter()
            .position(|&entry| entry == kind)
            .unwrap_or(self.java_groups.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_layout_orders_module_then_type_then_static() {
        let layout = ImportLayout::default();
        let m = ImportKey {
            kind: ImportKind::Module,
            path: "java.base",
            alias: None,
        };
        let t1 = ImportKey {
            kind: ImportKind::Type,
            path: "java.util.List",
            alias: None,
        };
        let t2 = ImportKey {
            kind: ImportKind::Type,
            path: "java.util.Map",
            alias: None,
        };
        let s = ImportKey {
            kind: ImportKind::Static,
            path: "java.lang.Math.max",
            alias: None,
        };
        let mut items = [s, t2, m, t1];
        items.sort_by(|a, b| layout.compare(Language::Java, *a, *b));
        assert_eq!(items, [m, t1, t2, s]);
        assert!(!layout.same_section(Language::Java, m, t1));
        assert!(layout.same_section(Language::Java, t1, t2));
        assert!(!layout.same_section(Language::Java, t2, s));
    }

    #[test]
    fn kotlin_layout_orders_by_path_and_alias() {
        let layout = ImportLayout::default();
        let a = ImportKey {
            kind: ImportKind::Type,
            path: "a.A",
            alias: Some("Z"),
        };
        let b = ImportKey {
            kind: ImportKind::Type,
            path: "b.B",
            alias: None,
        };
        assert_eq!(layout.compare(Language::Kotlin, a, b), Ordering::Less);
        assert_eq!(
            layout.format_statement(Language::Kotlin, a),
            "import a.A as Z"
        );
        assert_eq!(layout.format_statement(Language::Java, b), "import b.B;");
    }
}
