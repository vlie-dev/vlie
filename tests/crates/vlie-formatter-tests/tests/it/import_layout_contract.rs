// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Ordering;
use vlie_core::{AliasImports, Language, StaticImports};
use vlie_formatter::imports::{ImportKey, ImportKind, ImportLayout};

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
