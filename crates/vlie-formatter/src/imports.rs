// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical Java and Kotlin import ordering and layout rules.
//!
//! Shared between the formatter and `vlie-service`'s `ImportBlock` so quick
//! fixes, completion auto-imports, organize-imports actions, and formatting
//! agree on import grouping and ordering.

use std::cmp::Ordering;
use std::num::NonZeroU16;

use vlie_common::{AliasImports, Language, StaticImports};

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

/// Import-layout policy for Java and Kotlin files, set by the
/// `static_imports` and `alias_imports` format settings.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ImportLayout {
    /// Where Java `import static` declarations sort.
    pub static_imports: StaticImports,
    /// Where Kotlin aliased imports sort.
    pub alias_imports: AliasImports,
    /// The number of single-type imports of one package that organize imports
    /// replaces with an on-demand import; `None` for no threshold.
    pub on_demand_threshold: Option<NonZeroU16>,
    /// The same for single-static imports of one type.
    pub static_on_demand_threshold: Option<NonZeroU16>,
}

impl ImportLayout {
    /// A layout with the given placements.
    #[must_use]
    pub const fn new(static_imports: StaticImports, alias_imports: AliasImports) -> Self {
        Self {
            static_imports,
            alias_imports,
            on_demand_threshold: None,
            static_on_demand_threshold: None,
        }
    }

    /// This layout with the Java on-demand thresholds `types` and `statics`.
    #[must_use]
    pub const fn with_thresholds(
        mut self,
        types: Option<NonZeroU16>,
        statics: Option<NonZeroU16>,
    ) -> Self {
        self.on_demand_threshold = types;
        self.static_on_demand_threshold = statics;
        self
    }

    /// Compares two imports according to this layout for `language`.
    pub fn compare(&self, language: Language, a: ImportKey<'_>, b: ImportKey<'_>) -> Ordering {
        self.rank(language, a)
            .cmp(&self.rank(language, b))
            .then_with(|| a.path.cmp(b.path))
            .then_with(|| a.alias.cmp(&b.alias))
    }

    /// Returns whether two adjacent imports belong to the same blank-line
    /// section in `language`.
    pub fn same_section(&self, language: Language, a: ImportKey<'_>, b: ImportKey<'_>) -> bool {
        self.rank(language, a) == self.rank(language, b)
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

    /// The section an import sorts in: a Java file's module, type, and
    /// static imports, or a Kotlin file's plain and aliased imports.
    fn rank(&self, language: Language, key: ImportKey<'_>) -> u8 {
        match language {
            Language::Java => match (key.kind, self.static_imports) {
                (ImportKind::Module, _) => 0,
                (ImportKind::Type, StaticImports::Last)
                | (ImportKind::Static, StaticImports::First) => 1,
                (ImportKind::Static, StaticImports::Last)
                | (ImportKind::Type, StaticImports::First) => 2,
            },
            _ => match self.alias_imports {
                AliasImports::Sorted => 0,
                AliasImports::Last => u8::from(key.alias.is_some()),
            },
        }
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

    fn key<'a>(kind: ImportKind, path: &'a str, alias: Option<&'a str>) -> ImportKey<'a> {
        ImportKey { kind, path, alias }
    }

    #[test]
    fn java_statics_can_sort_before_the_type_imports() {
        let layout = ImportLayout::new(StaticImports::First, AliasImports::Sorted);
        let m = key(ImportKind::Module, "java.base", None);
        let t = key(ImportKind::Type, "java.util.List", None);
        let s = key(ImportKind::Static, "java.lang.Math.max", None);
        let mut items = [t, s, m];
        items.sort_by(|a, b| layout.compare(Language::Java, *a, *b));
        assert_eq!(items, [m, s, t]);
        assert!(!layout.same_section(Language::Java, s, t));
    }

    #[test]
    fn kotlin_aliases_can_sort_into_a_trailing_section() {
        let layout = ImportLayout::new(StaticImports::Last, AliasImports::Last);
        let plain_late = key(ImportKind::Type, "z.Z", None);
        let alias_early = key(ImportKind::Type, "a.A", Some("B"));
        assert_eq!(
            layout.compare(Language::Kotlin, plain_late, alias_early),
            Ordering::Less
        );
        assert!(!layout.same_section(Language::Kotlin, plain_late, alias_early));
        assert!(ImportLayout::default().same_section(Language::Kotlin, plain_late, alias_early));
    }
}
