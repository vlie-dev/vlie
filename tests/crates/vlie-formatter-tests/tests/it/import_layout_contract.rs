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

#[test]
fn import_statements_render_each_supported_kind() {
    let layout = ImportLayout::default();
    let module = key(ImportKind::Module, "java.base", None);
    let static_import = key(ImportKind::Static, "a.A.*", None);
    let plain = key(ImportKind::Type, "a.A", None);
    assert_eq!(
        layout.format_statement(Language::Java, module),
        "import module java.base;"
    );
    assert_eq!(
        layout.format_statement(Language::Java, static_import),
        "import static a.A.*;"
    );
    assert_eq!(
        layout.format_statement(Language::Java, plain),
        "import a.A;"
    );
    for language in [Language::Kotlin, Language::KotlinScript] {
        assert_eq!(layout.format_statement(language, plain), "import a.A");
        assert_eq!(
            layout.format_statement(language, key(ImportKind::Type, "a.A", Some("B"))),
            "import a.A as B"
        );
    }
}

#[test]
fn import_thresholds_are_independent_and_do_not_change_ordering() {
    use std::num::NonZeroU16;

    let layout = ImportLayout::new(StaticImports::First, AliasImports::Last);
    let configured = layout.with_thresholds(NonZeroU16::new(1), NonZeroU16::new(u16::MAX));
    assert_eq!(configured.on_demand_threshold, NonZeroU16::new(1));
    assert_eq!(
        configured.static_on_demand_threshold,
        NonZeroU16::new(u16::MAX)
    );
    let a = key(ImportKind::Type, "a.A", None);
    let s = key(ImportKind::Static, "z.Z.f", None);
    assert_eq!(configured.compare(Language::Java, s, a), Ordering::Less);
    assert!(!configured.same_section(Language::Java, a, s));
    assert_eq!(configured.with_thresholds(None, None), layout);
}

#[test]
fn kotlin_same_path_uses_alias_as_tie_breaker() {
    let layout = ImportLayout::default();
    let plain = key(ImportKind::Type, "a.A", None);
    let first = key(ImportKind::Type, "a.A", Some("B"));
    let second = key(ImportKind::Type, "a.A", Some("C"));
    for language in [Language::Kotlin, Language::KotlinScript] {
        assert_eq!(layout.compare(language, plain, first), Ordering::Less);
        assert_eq!(layout.compare(language, first, second), Ordering::Less);
        assert_eq!(layout.compare(language, second, first), Ordering::Greater);
        assert_eq!(layout.compare(language, first, first), Ordering::Equal);
        assert!(layout.same_section(language, first, second));
    }
}

#[test]
fn import_order_is_total_and_section_order_is_contiguous() {
    let keys = [
        key(ImportKind::Type, "b.B", Some("C")),
        key(ImportKind::Type, "a.A", Some("D")),
        key(ImportKind::Type, "a.A", None),
        key(ImportKind::Static, "a.A.f", None),
        key(ImportKind::Module, "z", None),
        key(ImportKind::Type, "b.B", None),
    ];
    for language in [Language::Java, Language::Kotlin, Language::KotlinScript] {
        for static_imports in [StaticImports::First, StaticImports::Last] {
            for alias_imports in [AliasImports::Sorted, AliasImports::Last] {
                let layout = ImportLayout::new(static_imports, alias_imports);
                for a in keys {
                    for b in keys {
                        let ab = layout.compare(language, a, b);
                        assert_eq!(ab, layout.compare(language, b, a).reverse());
                        assert_eq!(ab == Ordering::Equal, a == b);
                        for c in keys {
                            let bc = layout.compare(language, b, c);
                            if ab != Ordering::Greater && bc != Ordering::Greater {
                                assert_ne!(layout.compare(language, a, c), Ordering::Greater);
                                if layout.same_section(language, a, c) {
                                    assert!(layout.same_section(language, a, b));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn import_section_precedence_overrides_path_order() {
    let module_z = key(ImportKind::Module, "z", None);
    let module_a = key(ImportKind::Module, "a", None);
    let type_z = key(ImportKind::Type, "z.Z", None);
    let type_a = key(ImportKind::Type, "a.A", None);
    let static_z = key(ImportKind::Static, "z.Z.f", None);
    let static_a = key(ImportKind::Static, "a.A.f", None);
    for (placement, expected) in [
        (StaticImports::First, [module_a, module_z, static_a, static_z, type_a, type_z]),
        (StaticImports::Last, [module_a, module_z, type_a, type_z, static_a, static_z]),
    ] {
        let layout = ImportLayout::new(placement, AliasImports::Last);
        for (index, left) in expected.iter().enumerate() {
            for (other, right) in expected.iter().enumerate() {
                assert_eq!(layout.compare(Language::Java, *left, *right), index.cmp(&other));
                assert_eq!(layout.same_section(Language::Java, *left, *right), index / 2 == other / 2);
            }
        }
    }
    let alias_a = key(ImportKind::Type, "a.A", Some("Z"));
    let alias_z = key(ImportKind::Type, "z.Z", Some("A"));
    for language in [Language::Kotlin, Language::KotlinScript] {
        for (placement, expected) in [
            (AliasImports::Sorted, [type_a, alias_a, type_z, alias_z]),
            (AliasImports::Last, [type_a, type_z, alias_a, alias_z]),
        ] {
            let layout = ImportLayout::new(StaticImports::First, placement);
            for (index, left) in expected.iter().enumerate() {
                for (other, right) in expected.iter().enumerate() {
                    assert_eq!(layout.compare(language, *left, *right), index.cmp(&other));
                    assert_eq!(layout.same_section(language, *left, *right), placement == AliasImports::Sorted || index / 2 == other / 2);
                }
            }
        }
    }
}
