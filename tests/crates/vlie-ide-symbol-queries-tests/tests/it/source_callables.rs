// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashSet;
use vlie_ide_symbol_queries::callables::{
    CallableLookup, CallableTarget, kotlin_callables, kotlin_top_levels,
};
use vlie_test_mocks::TestDb;

#[test]
fn name_package_and_top_level_lookup_preserve_callable_kind_and_receiver() {
    let mut fixture = TestDb::new();
    let (reader, _) = fixture.add_kotlin("package reader\nfun use() {}\n");
    let (java, _) = fixture.add_java("package reader; class Reader {} ");
    fixture.add_kotlin("package alpha\nclass Value\nfun call() {}\nval size = 0\ntypealias Alias = Value\nfun Value.extension() {}\n");
    fixture.add_kotlin("package beta\nfun call() {}\nprivate val hidden = 1\nfun other() {}\n");
    fixture.seal_workspace();
    let db = fixture.db();
    let lookup = |name| kotlin_callables(db, reader, CallableLookup::Name(name));
    let named = lookup("call");
    let mut packages: Vec<_> = named.iter().map(|item| item.package.as_str()).collect();
    packages.sort_unstable();
    assert_eq!(packages, ["alpha", "beta"]);
    assert!(
        named
            .iter()
            .all(|item| matches!(item.target, CallableTarget::Function(_)) && !item.is_extension)
    );
    assert!(
        matches!(lookup("size").as_slice(), [item] if matches!(item.target, CallableTarget::Property(_)))
    );
    assert!(
        matches!(lookup("Alias").as_slice(), [item] if matches!(item.target, CallableTarget::TypeAlias(_)))
    );
    assert!(matches!(lookup("extension").as_slice(), [item] if item.is_extension));
    assert!(lookup("hidden").is_empty());
    assert!(lookup("missing").is_empty());

    let packages = FxHashSet::from_iter(["beta".into(), "alpha".into()]);
    let members = kotlin_callables(db, reader, CallableLookup::Packages(&packages));
    let mut names: Vec<_> = members
        .iter()
        .map(|item| (item.package.as_str(), item.name.as_str()))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            ("alpha", "call"),
            ("alpha", "extension"),
            ("alpha", "size"),
            ("beta", "call"),
            ("beta", "other")
        ]
    );
    assert_eq!(members.first().unwrap().package, "alpha");
    assert_eq!(members.last().unwrap().package, "beta");
    let filtered = kotlin_top_levels(db, reader, &|name| {
        matches!(name, "Alias" | "extension" | "call")
    });
    assert_eq!(filtered.len(), 3);
    assert!(filtered.iter().all(|item| !item.is_extension));
    assert!(
        filtered
            .iter()
            .any(|item| matches!(item.target, CallableTarget::TypeAlias(_)))
    );
    assert!(kotlin_callables(db, java, CallableLookup::Name("call")).is_empty());
    assert!(kotlin_callables(db, java, CallableLookup::Packages(&packages)).is_empty());
    assert!(kotlin_top_levels(db, java, &|_| true).is_empty());
}

#[test]
fn callable_visibility_follows_readable_compilations_friends_and_private_files() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments};

    let mut fixture = TestDb::new();
    let (definition, definition_id) = fixture.add_kotlin(
        "package lib\nprivate fun secret() {}\ninternal fun shared() {}\nfun exposed() {}\n",
    );
    let readers = ["same", "friend", "ordinary", "isolated"]
        .map(|name| fixture.add_kotlin(&format!("package {name}\nfun own() {{}}\n")));
    fixture.seal_workspace();
    let compilation = |name: &str| CompilationId {
        module: name.into(),
        name: "main".into(),
    };
    let lib = compilation("lib");
    let friend = compilation("friend");
    let ordinary = compilation("ordinary");
    let isolated = compilation("isolated");
    let table = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([
            (definition_id, lib.clone()),
            (readers[0].1, lib.clone()),
            (readers[1].1, friend.clone()),
            (readers[2].1, ordinary.clone()),
            (readers[3].1, isolated.clone()),
        ]),
        BTreeMap::from([
            (lib.clone(), Compilation::default()),
            (
                friend,
                Compilation {
                    friend_compilations: vec![lib.clone()],
                    depends_on: vec![lib.clone()],
                    ..Default::default()
                },
            ),
            (
                ordinary,
                Compilation {
                    depends_on: vec![lib],
                    ..Default::default()
                },
            ),
            (isolated, Compilation::default()),
        ]),
    );
    fixture.db_mut().set_file_compilations(table);
    let modules = ModuleAssignments::new(
        fixture.db(),
        BTreeMap::from([
            (definition_id, "lib".into()),
            (readers[0].1, "lib".into()),
            (readers[1].1, "friend".into()),
            (readers[2].1, "ordinary".into()),
            (readers[3].1, "isolated".into()),
        ]),
        BTreeMap::from([
            ("lib".into(), vec![]),
            ("friend".into(), vec!["lib".into()]),
            ("ordinary".into(), vec!["lib".into()]),
            ("isolated".into(), vec![]),
        ]),
    );
    fixture.db_mut().set_module_assignments(modules);
    let db = fixture.db();
    for (reader, expected) in [
        (definition, [true, true, true]),
        (readers[0].0, [false, true, true]),
        (readers[1].0, [false, true, true]),
        (readers[2].0, [false, false, true]),
        (readers[3].0, [false, false, false]),
    ] {
        for (name, visible) in ["secret", "shared", "exposed"].into_iter().zip(expected) {
            assert_eq!(
                kotlin_callables(db, reader, CallableLookup::Name(name)).len(),
                usize::from(visible),
                "{name}"
            );
        }
        assert_eq!(
            kotlin_top_levels(db, reader, &|name| matches!(
                name,
                "secret" | "shared" | "exposed"
            ))
            .len(),
            expected.into_iter().filter(|visible| *visible).count()
        );
    }
}

#[test]
fn receiver_lookup_visits_nominal_supertypes_then_generic_fallback_once() {
    use rowan::TextSize;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::navigation::symbol_at;
    use vlie_type_model::{Nullability, Type, TypeKind};

    let text = "package p\nopen class Base\nclass Derived : Base()\nclass Other\nfun Base.pick() {}\nfun Derived.pick() {}\nfun Other.pick() {}\nfun <T> T.pick() {}\nfun Base.additional() {}\n";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let class = |name: &str| {
        let at = TextSize::of(&text[..text.find(name).unwrap()]);
        let DefKind::Type(base) = symbol_at(db, file, at).unwrap() else {
            panic!("expected a class");
        };
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::default(),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let derived = class("Derived");
    let other = class("Other");
    let all = kotlin_callables(db, file, CallableLookup::Receiver(derived));
    assert_eq!(all.iter().filter(|item| item.name == "pick").count(), 3);
    assert_eq!(
        all.iter().filter(|item| item.name == "additional").count(),
        1
    );
    let named = kotlin_callables(
        db,
        file,
        CallableLookup::Extension {
            receiver: derived,
            name: "pick",
        },
    );
    assert_eq!(named.len(), 3);
    assert!(
        named
            .iter()
            .all(|item| item.name == "pick" && item.is_extension)
    );
    assert_eq!(
        named
            .iter()
            .map(|item| item.target)
            .collect::<FxHashSet<_>>()
            .len(),
        3
    );
    let unrelated = kotlin_callables(
        db,
        file,
        CallableLookup::Extension {
            receiver: other,
            name: "pick",
        },
    );
    assert_eq!(unrelated.len(), 2);
    assert_eq!(
        named.last().unwrap().target,
        unrelated.last().unwrap().target
    );
    assert!(kotlin_callables(db, file, CallableLookup::Receiver(Type::new_error(db))).is_empty());
}

#[test]
fn builtin_receiver_lookup_distinguishes_primitive_arrays_and_generic_fallback() {
    use rowan::TextSize;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::navigation::symbol_at;
    use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

    let text = "fun Int.pick() {}\nfun IntArray.pick() {}\nfun Array<*>.pick() {}\nfun Unit.pick() {}\nfun <T> T.pick() {}\nclass Other\n";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let at = TextSize::of(&text[..text.find("Other").unwrap()]);
    let DefKind::Type(base) = symbol_at(db, file, at).unwrap() else {
        panic!("expected Other");
    };
    let other = Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let array = |element| Type::new(db, TypeKind::Array(element), Nullability::NotNull);
    let receivers = [int, array(int), array(other), Type::new_unit(db)];
    let results = receivers.map(|receiver| {
        kotlin_callables(
            db,
            file,
            CallableLookup::Extension {
                receiver,
                name: "pick",
            },
        )
    });
    assert!(results.iter().all(|items| items.len() == 2));
    assert!(
        results
            .iter()
            .all(|items| items[1].target == results[0][1].target)
    );
    assert_eq!(
        results
            .iter()
            .map(|items| items[0].target)
            .collect::<FxHashSet<_>>()
            .len(),
        4
    );
}

#[test]
fn extension_receiver_queries_traverse_flexible_intersection_and_type_parameter_bounds_once() {
    use rowan::TextSize;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::navigation::symbol_at;
    use vlie_type_model::{Nullability, Type, TypeKind};

    let text = "open class Left\ninterface Right\nclass Holder<T> where T : Left, T : Right\nfun Left.pick() {}\nfun Right.pick() {}\nfun <T> T.pick() {}";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let class = |name| {
        let at = TextSize::of(&text[..text.find(name).unwrap()]);
        let DefKind::Type(id) = symbol_at(db, file, at).unwrap() else {
            panic!("expected a class {name}");
        };
        id
    };
    let left = class("Left");
    let right = class("Right");
    let holder = class("Holder");
    let applied = |base, nullable| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::default(),
                outer: None,
            },
            nullable,
        )
    };
    let lo = applied(left, Nullability::NotNull);
    let hi = applied(left, Nullability::Nullable);
    let platform = Type::new(
        db,
        TypeKind::Flexible {
            lower: lo,
            upper: hi,
        },
        Nullability::Unknown,
    );
    let right = applied(right, Nullability::NotNull);
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([platform, right, lo])),
        Nullability::NotNull,
    );
    let parameter = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder,
            index: 0,
        },
        Nullability::NotNull,
    );
    let lookup = |receiver| {
        kotlin_callables(
            db,
            file,
            CallableLookup::Extension {
                receiver,
                name: "pick",
            },
        )
    };
    let platform_matches = lookup(platform);
    assert_eq!(platform_matches.len(), 2);
    let intersection_matches = lookup(intersection);
    let parameter_matches = lookup(parameter);
    assert_eq!(intersection_matches.len(), 3);
    assert_eq!(parameter_matches.len(), 3);
    assert_eq!(
        intersection_matches
            .iter()
            .map(|item| item.target)
            .collect::<FxHashSet<_>>(),
        parameter_matches
            .iter()
            .map(|item| item.target)
            .collect::<FxHashSet<_>>()
    );
    assert_eq!(
        platform_matches
            .iter()
            .map(|item| item.target)
            .collect::<FxHashSet<_>>(),
        lookup(lo)
            .iter()
            .map(|item| item.target)
            .collect::<FxHashSet<_>>()
    );
}

#[test]
fn integer_literal_and_bottom_receivers_use_their_distinct_extension_keys() {
    use vlie_type_model::{IntegerConstant, Nullability, Type, TypeKind};
    let text = "fun Int.pick() {}\nfun UInt.pick() {}\nfun <T> T.pick() {}";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let literal = |unsigned| {
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(1),
                unsigned,
            }),
            Nullability::NotNull,
        )
    };
    let lookup = |receiver| {
        kotlin_callables(
            db,
            file,
            CallableLookup::Extension {
                receiver,
                name: "pick",
            },
        )
    };
    let signed = lookup(literal(false));
    let unsigned = lookup(literal(true));
    let bottom = lookup(Type::new_never(db, Nullability::NotNull));
    assert_eq!(signed.len(), 2);
    assert_eq!(unsigned.len(), 2);
    assert_ne!(signed[0].target, unsigned[0].target);
    assert_eq!(signed[1].target, unsigned[1].target);
    assert_eq!(bottom.len(), 1);
    assert_eq!(bottom[0].target, signed[1].target);
    assert!(lookup(Type::new_error(db)).is_empty());
}
