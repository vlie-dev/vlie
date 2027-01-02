// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The way between a typealias declaration in source, its identity and its
//! name.

use vlie_declaration_index::{ClassViewKey, TypeAliasLoc};
use vlie_declarations_kotlin::{source_alias_at, source_alias_item, type_alias_name};
use vlie_item_tree::item_tree::{Item, MemberItem};
use vlie_item_tree::queries::item_tree;
use vlie_item_tree::{FileAstId, Name};
use vlie_salsa::FileId;

use crate::alias_support::World;

const ALIASES: &str = r"package p
typealias First = Int
class Outer {
    typealias InOuter = Int
    fun between() {}
    typealias Second = String
    object In { typealias Deep = Int }
    companion object { typealias InCompanion = Int }
}
interface Face { typealias InFace = Int }
fun between() {}
typealias First = String
typealias Last<T> = List<T>
";

/// The syntax position of each alias that `members` holds, with its name.
fn member_aliases(members: &[MemberItem]) -> Vec<(FileAstId, Name)> {
    members
        .iter()
        .filter_map(|member| match member {
            MemberItem::TypeAlias(alias) => Some((alias.ast_id, alias.name.clone())),
            _ => None,
        })
        .collect()
}

/// Every alias of a file, with the class around it, its position and its name.
fn aliases(world: &World, file: &str) -> Vec<(Option<String>, FileAstId, Name)> {
    fn of_class(
        path: &str,
        members: &[MemberItem],
        found: &mut Vec<(Option<String>, FileAstId, Name)>,
    ) {
        for (at, name) in member_aliases(members) {
            found.push((Some(format!("p:{path}")), at, name));
        }
        for member in members {
            if let MemberItem::Nested(nested) = member {
                let name = nested
                    .name
                    .as_ref()
                    .map_or("Companion", |name| name.as_str());
                of_class(&format!("{path}.{name}"), &nested.members, found);
            }
        }
    }
    let mut found = Vec::new();
    for item in item_tree(world.db(), world.source(file)).items.iter() {
        match item {
            Item::TypeAlias(alias) => found.push((None, alias.ast_id, alias.name.clone())),
            Item::Class(class) => {
                let name = class.name.as_ref().expect("a class name");
                of_class(name.as_str(), &class.members, &mut found);
            }
            _ => {}
        }
    }
    found
}

/// The position of an alias gives its identity, which gives the same item back,
/// for every alias of a file, two of one name included.
#[test]
fn a_position_and_an_identity_name_the_same_alias() {
    let world = World::new(&[("p/Use.kt", ALIASES)]);
    let file = world.file("p/Use.kt");
    let view = ClassViewKey::of_file(world.db(), file);
    let all = aliases(&world, "p/Use.kt");
    let names: Vec<&str> = all.iter().map(|(.., name)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "First",
            "InOuter",
            "Second",
            "Deep",
            "InCompanion",
            "InFace",
            "First",
            "Last"
        ]
    );
    let mut seen = Vec::new();
    for (owner, at, name) in &all {
        let class = owner.as_deref().map(|path| world.class("p/Use.kt", path));
        let loc = source_alias_at(world.db(), file, class, *at)
            .unwrap_or_else(|| panic!("no alias for {name} of {owner:?}"));
        assert!(
            !seen.contains(&loc),
            "{name} of {owner:?} has an identity of its own"
        );
        seen.push(loc);
        match (loc, class) {
            (
                TypeAliasLoc::Source {
                    file: declaring, ..
                },
                None,
            ) => assert_eq!(declaring, file),
            (TypeAliasLoc::Member { owner, .. }, Some(class)) => assert_eq!(owner, class),
            other => panic!("{name}: {other:?}"),
        }
        let (declaring, item) = source_alias_item(world.db(), loc).expect("the item");
        assert_eq!((declaring, item.ast_id), (file, *at), "{name} of {owner:?}");
        assert_eq!(
            type_alias_name(world.db(), view, loc).as_deref(),
            Some(name.as_str()),
            "{owner:?}"
        );
    }
}

/// A position that belongs to no alias of the given place has no identity.
#[test]
fn a_position_outside_the_given_place_has_no_identity() {
    let world = World::with_library(&[("p/Use.kt", ALIASES), ("q/Other.kt", "package q\n")]);
    let file = world.file("p/Use.kt");
    let all = aliases(&world, "p/Use.kt");
    let at = |name: &str| {
        all.iter()
            .find(|(.., alias)| alias.as_str() == name)
            .map(|&(_, at, _)| at)
            .expect(name)
    };
    let class = |path: &str| Some(world.class("p/Use.kt", path));
    let function = item_tree(world.db(), world.source("p/Use.kt"))
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(function) => Some(function.ast_id),
            _ => None,
        })
        .expect("a function");
    for (case, file, owner, at) in [
        ("a member alias at the top level", file, None, at("InOuter")),
        (
            "a top-level alias in a class",
            file,
            class("p:Outer"),
            at("Last"),
        ),
        (
            "an alias of a nested class",
            file,
            class("p:Outer"),
            at("Deep"),
        ),
        (
            "an alias of another class",
            file,
            class("p:Face"),
            at("InOuter"),
        ),
        ("a function", file, None, function),
        ("a library class", file, class("lib:Owner"), at("InOuter")),
        ("another file", world.file("q/Other.kt"), None, at("Last")),
        ("an unknown file", FileId::new(999), None, at("Last")),
    ] {
        assert_eq!(source_alias_at(world.db(), file, owner, at), None, "{case}");
    }
}

/// An identity whose slot holds no alias, such as one that an edit has moved,
/// has neither an item nor a name.
#[test]
fn an_identity_without_an_alias_has_no_item_and_no_name() {
    let world = World::with_library(&[
        ("p/Use.kt", ALIASES),
        ("j/J.java", "package j;\npublic class J { int field; }\n"),
    ]);
    let file = world.file("p/Use.kt");
    let view = ClassViewKey::of_file(world.db(), file);
    let class = |path: &str| world.class("p/Use.kt", path);
    let member = |path: &str, index| TypeAliasLoc::Member {
        owner: class(path),
        index,
    };
    let source = |file, item_index| TypeAliasLoc::Source { file, item_index };
    for (case, loc) in [
        ("a class at the slot", source(file, 1)),
        ("a slot after the last item", source(file, 99)),
        ("an unknown file", source(FileId::new(999), 0)),
        ("a function at the member slot", member("p:Outer", 1)),
        ("a slot after the last member", member("p:Outer", 99)),
        ("a field of a Java class", member("j:J", 0)),
        (
            "a member identity of a library class",
            member("lib:Owner", 0),
        ),
        (
            "a library slot after the last alias",
            TypeAliasLoc::Library {
                facade: class("lib:Owner"),
                index: 99,
            },
        ),
        (
            "a library identity of a source class",
            TypeAliasLoc::Library {
                facade: class("p:Outer"),
                index: 0,
            },
        ),
    ] {
        assert!(source_alias_item(world.db(), loc).is_none(), "{case}");
        assert_eq!(type_alias_name(world.db(), view, loc), None, "{case}");
    }
}

/// A library alias has a name and no source item.
#[test]
fn a_library_alias_has_a_name_alone() {
    let world = World::with_library(&[("use/Use.kt", "package use\nimport lib.*\n")]);
    let site = world.at("use/Use.kt", "");
    let view = ClassViewKey::of_file(world.db(), site.file);
    for (written, name) in [
        ("PublicTop", "PublicTop"),
        ("Swapped", "Swapped"),
        ("Owner.PublicAlias", "PublicAlias"),
        ("Owner.Companion.CompanionAlias", "CompanionAlias"),
    ] {
        let loc = site.found(written).as_alias().expect(written);
        assert!(
            matches!(loc, TypeAliasLoc::Library { .. }),
            "{written}: {loc:?}"
        );
        assert_eq!(
            type_alias_name(world.db(), view, loc).as_deref(),
            Some(name),
            "{written}"
        );
        assert!(source_alias_item(world.db(), loc).is_none(), "{written}");
    }
}
