// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use fst::automaton::Subsequence;
use vlie_binary_declarations::class_stub::{MemberStub, TypeRef};
use vlie_binary_declarations::{ClassKind, ClassStub, MemberKind, Visibility};
use vlie_library_index::library_symbols::*;

fn names(index: &LibrarySymbolIndex, query: &str) -> Vec<String> {
    let mut found: Vec<String> = index
        .search(Subsequence::new(query))
        .map(|e| e.qualified_name().to_string())
        .collect();
    found.sort();
    found
}

fn member(name: &str, kind: MemberKind, visibility: Visibility) -> MemberStub {
    MemberStub {
        name: name.into(),
        kind,
        visibility,
        ..MemberStub::default()
    }
}

#[test]
fn an_index_holds_types_and_their_visible_members() {
    let mut stub = ClassStub::new("p.Box".into());
    stub.members = vec![
        member(
            "put",
            MemberKind::Method {
                is_static: false,
                is_default: false,
                is_vararg: false,
            },
            Visibility::Public,
        ),
        member(
            "hidden",
            MemberKind::Method {
                is_static: false,
                is_default: false,
                is_vararg: false,
            },
            Visibility::Private,
        ),
        member(
            "<init>",
            MemberKind::Constructor { is_vararg: false },
            Visibility::Public,
        ),
        member(
            "cost$gross",
            MemberKind::Field {
                is_static: true,
                is_volatile: false,
            },
            Visibility::Public,
        ),
    ];
    let mut record = ClassStub::new("p.Point".into());
    record.superclass = Some(TypeRef::Single("java.lang.Record".into()));
    let facade = library_class_name("p.UtilKt").unwrap();
    let mut facade_stub = ClassStub::new("p.UtilKt".into());
    facade_stub.kotlin_info = Some(vlie_binary_declarations::class_stub::KotlinClassInfo {
        is_file_facade: true,
        ..Default::default()
    });
    facade_stub.members = vec![member(
        "helper",
        MemberKind::Method {
            is_static: true,
            is_default: false,
            is_vararg: false,
        },
        Visibility::Public,
    )];
    let index = LibrarySymbolIndex::build([
        (library_class_name("p.Box").unwrap(), Some(&stub)),
        (library_class_name("p.Point").unwrap(), Some(&record)),
        (library_class_name("p.Box$Inner").unwrap(), None),
        (facade, Some(&facade_stub)),
    ]);
    assert_eq!(
        names(&index, ""),
        [
            "p.Box",
            "p.Box.Inner",
            "p.Box.cost$gross",
            "p.Box.put",
            "p.Point",
            "p.UtilKt.helper"
        ]
    );
    assert_eq!(names(&index, "pu"), ["p.Box.put"]);
    let kinds: Vec<_> = index
        .entries()
        .iter()
        .map(|e| (e.name.as_str(), e.kind))
        .collect();
    assert!(kinds.contains(&("Point", LibrarySymbolKind::Record)));
    assert!(kinds.contains(&("put", LibrarySymbolKind::Method)));
    assert!(LibrarySymbolKind::Class.is_type());
    assert!(!LibrarySymbolKind::Method.is_type());
}

/// A protected member takes part with a public one, the kinds of a
/// class stub give the kinds of its entry, and a part of a multi-file
/// facade is no type, its members named through the facade.
#[test]
fn protected_members_and_every_type_kind_take_part() {
    use vlie_binary_declarations::class_stub::KotlinClassInfo;
    let mut owner = ClassStub::new("p.Owner".into());
    owner.members = vec![
        member(
            "guard",
            MemberKind::Method {
                is_static: false,
                is_default: false,
                is_vararg: false,
            },
            Visibility::Protected,
        ),
        member(
            "flag",
            MemberKind::Field {
                is_static: false,
                is_volatile: false,
            },
            Visibility::Public,
        ),
        member("RED", MemberKind::EnumConstant, Visibility::Public),
    ];
    let kinded = |fqn: &str, kind: ClassKind| {
        let mut stub = ClassStub::new(fqn.into());
        stub.kind = kind;
        stub
    };
    let (interface, enumeration, annotation, object) = (
        kinded("p.I", ClassKind::Interface),
        kinded("p.E", ClassKind::Enum),
        kinded("p.A", ClassKind::Annotation),
        kinded("p.O", ClassKind::Object),
    );
    let mut part = ClassStub::new("p.ListsKt__ListsKt".into());
    part.kotlin_info = Some(KotlinClassInfo {
        multifile_facade: Some("p.ListsKt".into()),
        ..Default::default()
    });
    part.members = vec![member(
        "listOf",
        MemberKind::Method {
            is_static: true,
            is_default: false,
            is_vararg: false,
        },
        Visibility::Public,
    )];
    let index = LibrarySymbolIndex::build([
        (library_class_name("p.Owner").unwrap(), Some(&owner)),
        (library_class_name("p.I").unwrap(), Some(&interface)),
        (library_class_name("p.E").unwrap(), Some(&enumeration)),
        (library_class_name("p.A").unwrap(), Some(&annotation)),
        (library_class_name("p.O").unwrap(), Some(&object)),
        (
            library_class_name("p.ListsKt__ListsKt").unwrap(),
            Some(&part),
        ),
    ]);
    let found: Vec<_> = index
        .entries()
        .iter()
        .map(|e| (e.qualified_name().to_string(), e.kind))
        .collect();
    use LibrarySymbolKind as K;
    for (name, kind) in [
        ("p.Owner.guard", K::Method),
        ("p.Owner.flag", K::Field),
        ("p.Owner.RED", K::EnumConstant),
        ("p.I", K::Interface),
        ("p.E", K::Enum),
        ("p.A", K::Annotation),
        ("p.O", K::Object),
        ("p.ListsKt.listOf", K::Method),
    ] {
        assert!(
            found.contains(&(name.to_string(), kind)),
            "{name}: {found:?}"
        );
    }
    assert!(found.iter().all(|(name, _)| !name.contains("__")));
}

#[test]
fn a_stored_index_is_verified_before_it_is_served() {
    let stub = ClassStub::new("p.A".into());
    let index = LibrarySymbolIndex::build([(library_class_name("p.A").unwrap(), Some(&stub))]);
    assert_eq!(index.clone().verified().as_ref(), Some(&index));

    let wire = serde_json::to_value(&index).unwrap();
    let mut torn_wire = wire.clone();
    let names = torn_wire["names"].as_array_mut().unwrap();
    let half = names.len() / 2;
    names.truncate(half);
    let torn: LibrarySymbolIndex = serde_json::from_value(torn_wire).unwrap();
    assert!(torn.verified().is_none());

    let mut overrun_wire = wire;
    overrun_wire["entries"].as_array_mut().unwrap().clear();
    let overrun: LibrarySymbolIndex = serde_json::from_value(overrun_wire).unwrap();
    assert!(overrun.verified().is_none());
}
