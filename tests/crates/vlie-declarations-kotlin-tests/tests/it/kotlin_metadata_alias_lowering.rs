// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The classes that the metadata of a library's typealias names, and how an
//! exceeded bound ends the alias.

use vlie_declaration_index::{ClassViewKey, declared_nested_type_id_in, resolve_type_id_from};
use vlie_declarations_kotlin::{
    AliasError, ExpandedAliasType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_NODES,
};
use vlie_item_tree::Name;
use vlie_salsa::TypeId;
use vlie_type_model::Nullability;

use crate::expansion_metadata::{Alias, Library, alias, class, function, param};
use crate::expansion_support::{Aliases, written};

/// A facade with `declared`, compiled against the classes of `source`.
fn compiled(source: &str, declared: &[Alias]) -> Aliases {
    let library = Library::new().facade("lib/AliasesKt", declared);
    Aliases::with_library(&library, &[source, "package user\n"])
}

/// The declared class at `path`, outermost first, of the package `p`.
fn declared<'db>(aliases: &'db Aliases, path: &[&str]) -> TypeId<'db> {
    let (db, file) = (aliases.db(), aliases.file());
    let (top, nested) = path.split_first().expect("a class");
    let top = resolve_type_id_from(db, file, "p", top).expect("a top-level class");
    let view = ClassViewKey::of_file(db, file);
    nested.iter().fold(top, |owner, name| {
        declared_nested_type_id_in(db, view, owner, name).expect("a nested class")
    })
}

/// The type of an inner class holds the class around it, with the arguments of
/// each, and the parameter of the alias in them.
#[test]
fn library_metadata_inner_class_alias_preserves_outer_type() {
    let outer = class("p/Outer").arg(param(0));
    let inner = class("p/Outer.Inner").arg(class("p/A")).outer(outer);
    let aliases = compiled(
        "package p\nclass A\nclass Outer<T> { inner class Inner<U> }\n",
        &[Alias::new("Use", &[(0, "X")], inner.nullable())],
    );
    let body = aliases.body("lib.Use");
    let ExpandedAliasType::Class {
        type_id,
        args,
        outer: Some(outer),
        nullable: Nullability::Nullable,
    } = body.as_ref()
    else {
        panic!("a nullable inner class: {body:?}");
    };
    assert_eq!(*type_id, declared(&aliases, &["Outer", "Inner"]));
    assert_eq!(args.len(), 1);
    let ExpandedAliasType::Class { type_id, args, .. } = outer.as_ref() else {
        panic!("a class: {outer:?}");
    };
    assert_eq!(*type_id, declared(&aliases, &["Outer"]));
    let [ExpandedTypeArg::Invariant(argument)] = &args[..] else {
        panic!("one argument: {args:?}");
    };
    assert_eq!(
        **argument,
        ExpandedAliasType::AliasParam {
            index: 0,
            name: Name::new("X"),
            nullable: Nullability::NotNull,
        }
    );
    let tree = body.to_type_ref(aliases.db());
    assert_eq!(written(&tree), "p.Outer<X>.Inner<p.A>?");
}

/// A function type in metadata keeps each of its parts, a missing alias is an
/// unresolved type and no class, and a type above the limit is no type at all.
#[test]
fn library_metadata_context_params_absent_alias_and_budget_propagation() {
    let part = |name: &str| class(&format!("p/{name}"));
    let signature = function(&[
        part("Ctx"),
        part("Recv"),
        part("Arg"),
        class("kotlin/coroutines/Continuation").arg(part("Ret")),
        class("kotlin/Any").nullable(),
    ]);
    let too_wide = (0..MAX_ALIAS_EXPANSION_NODES).fold(part("Ret"), |ty, _| ty.arg(part("Arg")));
    let aliases = compiled(
        "package p\nclass Ctx\nclass Recv\nclass Arg\nclass Ret\n",
        &[
            Alias::new(
                "Signature",
                &[],
                signature.suspend().context(1).extension().nullable(),
            ),
            Alias::new("Absent", &[], alias("missing/NoSuchAlias")),
            Alias::new("TooWide", &[], too_wide),
        ],
    );
    assert_eq!(
        aliases.text("lib.Signature"),
        "(suspend context(p.Ctx) p.Recv.(p.Arg) -> p.Ret)?"
    );
    for (name, expected) in [
        ("lib.Absent", AliasError::Unresolved),
        ("lib.TooWide", AliasError::LimitExceeded),
    ] {
        assert_eq!(aliases.body(name).error_kind(), Some(expected), "{name}");
    }
}

/// A `$` in the name of a class or of an alias is a part of the name, and not a
/// place where a nested class begins.
#[test]
fn library_metadata_raw_class_id_preserves_literal_dollars_for_classes_and_aliases() {
    let aliases = compiled(
        "package p\n\
         class `Foo$Bar`\n\
         class Foo { class Bar }\n\
         class `Outer$1` {\n\
             class `Inner$2`\n\
             typealias `Alias$2` = `Foo$Bar`\n\
         }\n\
         typealias `Alias$1` = `Outer$1`.`Inner$2`\n",
        &[
            Alias::new("Top", &[], class("p/Foo$Bar")),
            Alias::new("Member", &[], class("p/Foo.Bar")),
            Alias::new("Both", &[], class("p/Outer$1.Inner$2")),
            Alias::new("TopAlias", &[], alias("p/Alias$1")),
            Alias::new("MemberAlias", &[], alias("p/Outer$1.Alias$2")),
            Alias::new("LibraryAlias", &[], alias("lib/Al$1")),
            Alias::new("Al$1", &[], class("p/Foo$Bar")),
        ],
    );
    for (alias, path) in [
        ("lib.Top", &["Foo$Bar"][..]),
        ("lib.Member", &["Foo", "Bar"]),
        ("lib.Both", &["Outer$1", "Inner$2"]),
        ("lib.TopAlias", &["Outer$1", "Inner$2"]),
        ("lib.MemberAlias", &["Foo$Bar"]),
        ("lib.LibraryAlias", &["Foo$Bar"]),
    ] {
        let class = aliases.body(alias).class_id();
        assert_eq!(class, Some(declared(&aliases, path)), "{alias}");
    }
}
