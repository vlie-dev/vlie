// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::FileId;
use vlie_item_tree::item_tree::*;

fn dummy_file() -> FileId {
    FileId::new(0)
}

#[test]
fn modifiers_bitops() {
    let m = Modifiers::ABSTRACT | Modifiers::FINAL;
    assert!(m.contains(Modifiers::ABSTRACT));
    assert!(m.contains(Modifiers::FINAL));
    assert!(!m.contains(Modifiers::STATIC));

    let n = m & Modifiers::FINAL;
    assert!(n.contains(Modifiers::FINAL));
    assert!(!n.contains(Modifiers::ABSTRACT));
    assert!(n.contains(Modifiers::FINAL | Modifiers::STATIC));
}

#[test]
fn modifiers_is_empty() {
    assert!(Modifiers::EMPTY.is_empty());
    assert!(!Modifiers::ABSTRACT.is_empty());
}

#[test]
fn modifiers_helpers() {
    assert!(Modifiers::INLINE.is_inline());
    assert!(Modifiers::SEALED.is_sealed());
    assert!(Modifiers::COMPANION.is_companion());
    assert!(Modifiers::NON_SEALED.is_non_sealed());
}

#[test]
fn a_parameter_default_can_be_written_or_implicit() {
    let mut parameter = ParamItem {
        name: Name::new("value"),
        type_ref: TypeRef::Primitive(PrimitiveType::Int),
        has_default: false,
        annotations: Box::default(),
        modifiers: Modifiers::EMPTY,
    };
    assert!(!parameter.has_default());
    parameter.has_default = true;
    assert!(parameter.has_default());
    parameter.has_default = false;
    parameter.modifiers = Modifiers::IMPLICIT_DEFAULT;
    assert!(parameter.has_default());
}

#[test]
fn item_tree_serde_roundtrip() {
    let tree = ItemTree {
        file: dummy_file(),
        items: Box::new([Item::TypeAlias(TypeAliasItem {
            modifiers: Modifiers::EMPTY,
            ast_id: FileAstId(0),
            name: Name::new("MyAlias"),
            visibility: Visibility::Public,
            type_params: Box::new([]),
            aliased_type: TypeRef::Primitive(PrimitiveType::Int),
            annotations: Box::new([]),
        })]),
        imports: Box::new([ImportItem::Named {
            path: Box::new([Name::new("com"), Name::new("example"), Name::new("Foo")]),
            alias: None,
        }]),
        package: Some(PackageName(Box::new([
            Name::new("com"),
            Name::new("example"),
        ]))),
        file_annotations: Box::new([]),
    };

    let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&tree).expect("serialization failed");
    let decoded: ItemTree =
        rkyv::from_bytes::<_, rkyv::rancor::Error>(&encoded).expect("deserialization failed");
    assert_eq!(tree, decoded);
}

#[test]
fn class_item_roundtrip() {
    let item = ClassItem {
        ast_id: FileAstId(1),
        name: Some(Name::new("Foo")),
        kind: ClassKind::Class,
        visibility: Visibility::Public,
        modifiers: Modifiers::FINAL,
        type_params: Box::new([TypeParam {
            name: Name::new("T"),
            bounds: Box::new([]),
            variance: Variance::Invariant,
            is_reified: false,
            annotations: Box::new([]),
        }]),
        superclass: None,
        interfaces: Box::new([]),
        delegates: Box::default(),
        permits: Box::new([]),
        record_components: Box::new([]),
        members: Box::new([]),
        annotations: Box::new([]),
    };

    let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&item).expect("serialization failed");
    let decoded: ClassItem =
        rkyv::from_bytes::<_, rkyv::rancor::Error>(&encoded).expect("deserialization failed");
    assert_eq!(item, decoded);
}

#[test]
fn import_variants() {
    let named = ImportItem::Named {
        path: Box::new([Name::new("java"), Name::new("util"), Name::new("List")]),
        alias: Some(Name::new("L")),
    };
    let star = ImportItem::Star {
        path: Box::new([Name::new("java"), Name::new("util")]),
    };
    let static_named = ImportItem::StaticNamed {
        path: Box::new([Name::new("java"), Name::new("lang"), Name::new("Math")]),
        member: Name::new("PI"),
        alias: None,
    };
    let static_star = ImportItem::StaticStar {
        path: Box::new([Name::new("java"), Name::new("lang"), Name::new("Math")]),
    };
    let module = ImportItem::Module {
        name: Box::new([Name::new("java"), Name::new("base")]),
    };

    for item in [named, star, static_named, static_star, module] {
        let encoded = rkyv::to_bytes::<rkyv::rancor::Error>(&item).unwrap();
        let decoded: ImportItem = rkyv::from_bytes::<_, rkyv::rancor::Error>(&encoded).unwrap();
        assert_eq!(decoded, item);
    }
}
