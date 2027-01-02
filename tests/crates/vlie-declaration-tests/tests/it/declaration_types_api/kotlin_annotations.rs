// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use vlie_declaration_types::kotlin_annotations::{KotlinAnnotationImports, NamedImport};
use vlie_item_tree::{ImportItem, Name};

use super::names;

#[test]
fn annotation_imports_are_read_once_and_keep_first_bindings() {
    let named = |path: &[&str], alias: &str| ImportItem::Named {
        path: names(path),
        alias: Some(Name::new(alias)),
    };
    let star = |path: &[&str]| ImportItem::Star { path: names(path) };
    let imports = [
        named(&["kotlin", "SinceKotlin"], "Since"),
        named(&["other", "Since"], "Since"),
        named(&["other", "Deprecated"], "Deprecated"),
        star(&["first"]),
        star(&["kotlin"]),
        star(&["second"]),
        star(&["first"]),
    ];
    let reads = Cell::new(0);
    let table =
        KotlinAnnotationImports::new(imports.iter().inspect(|_| reads.set(reads.get() + 1)));
    assert_eq!(reads.get(), imports.len());
    assert!(
        matches!(table.named(&Name::new("Since")), Some(NamedImport::KotlinStd(name)) if name.as_str() == "SinceKotlin")
    );
    assert!(matches!(
        table.named(&Name::new("Deprecated")),
        Some(NamedImport::Other)
    ));
    assert!(table.named(&Name::new("Missing")).is_none());
    assert_eq!(table.star_packages(), ["first", "second"]);
    assert_eq!(reads.get(), imports.len());
}

#[test]
fn annotation_imports_distinguish_kotlin_from_other_or_invalid_paths() {
    use vlie_declaration_types::kotlin_annotations::is_kotlin_package;

    let named = |path: &[&str]| ImportItem::Named {
        path: names(path),
        alias: None,
    };
    let star = |path: &[&str]| ImportItem::Star { path: names(path) };
    let imports = [
        named(&["kotlin", "Deprecated"]),
        named(&["kotlin", "foo", "Bar"]),
        named(&[]),
        ImportItem::Named {
            path: names(&[]),
            alias: Some(Name::new("Invalid")),
        },
        star(&[]),
        star(&["kotlin"]),
        star(&["kotlin", "foo"]),
        star(&["a", "b"]),
        ImportItem::StaticNamed {
            path: names(&["java", "Type"]),
            member: Name::new("Static"),
            alias: None,
        },
        ImportItem::StaticStar {
            path: names(&["java", "Type"]),
        },
    ];
    let table = KotlinAnnotationImports::new(&imports);
    assert_eq!(
        table.named(&Name::new("Deprecated")),
        Some(&NamedImport::KotlinStd(Name::new("Deprecated")))
    );
    assert_eq!(table.named(&Name::new("Bar")), Some(&NamedImport::Other));
    assert_eq!(table.named(&Name::new("Invalid")), None);
    assert_eq!(table.named(&Name::new("Static")), None);
    assert_eq!(table.star_packages(), ["kotlin.foo", "a.b"]);
    assert!(is_kotlin_package(&names(&["kotlin"])));
    assert!(!is_kotlin_package(&names(&["kotlin", "foo"])));
    assert!(!is_kotlin_package(&names(&[])));
}
