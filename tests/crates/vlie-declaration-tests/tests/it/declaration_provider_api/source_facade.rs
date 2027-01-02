// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class that holds the top-level members of a Kotlin file.

use vlie_declaration_index::TypeDecl;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_item_tree::item_tree::{Modifiers, Name, Visibility};
use vlie_item_tree::queries::item_tree;
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb};

fn with_facade<T>(text: &str, read: impl FnOnce(&dyn Db, &TypeDecl) -> T) -> T {
    let (mut fixture, source) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let file = source.file_id(db);
    let fqn = FqName::from_segments("p", &["AKt"]);
    let facade = TypeDecl::source_facade(file, item_tree(db, source), fqn);
    assert_eq!(facade.origin(), DeclOrigin::Source(file));
    read(db, &facade)
}

#[test]
fn a_facade_is_a_final_class_of_static_members() {
    let text = "package p
        class C
        fun f(x: Int, vararg rest: Int) {}
        private fun Int.g(y: Int = 1) {}
        typealias A = Int
        internal val a = 1
        var b: Int = 1
            get() = field
            private set(value) { field = value }
        val Int.c: Int get() = 1
        val d by lazy { 1 }";
    with_facade(text, |db, facade| {
        assert_eq!(facade.fqn(db).display(), "p.AKt");
        assert_eq!(facade.kind(db), DeclKind::Class);
        assert_eq!(facade.visibility(db), Visibility::Public);
        assert_eq!(facade.modifiers(db), Modifiers::FINAL);
        assert!(facade.is_kotlin_file_facade(db));
        assert!(facade.type_params(db).is_empty() && facade.nested_types(db).is_empty());
        assert!(facade.annotations(db).is_empty() && facade.source_location(db).is_none());

        let members = facade.members(db);
        let shape: Vec<_> = members
            .iter()
            .map(|m| (m.member_index, m.name.as_str(), m.visibility))
            .collect();
        // A class and an alias are no members, and they keep their place.
        assert_eq!(
            shape,
            [
                (1, "f", Visibility::Public),
                (2, "g", Visibility::Private),
                (4, "a", Visibility::Internal),
                (5, "b", Visibility::Public),
                (6, "c", Visibility::Public),
                (7, "d", Visibility::Public),
            ]
        );
        assert!(
            members
                .iter()
                .all(|m| m.modifiers.contains(Modifiers::STATIC))
        );
        assert!(members.iter().all(|m| m.source_location.is_some()));

        let parameters = |index| match facade.member(db, index).expect("a member").kind {
            MemberDeclKind::Method {
                params,
                receiver_type_index,
                is_default: false,
            } => {
                let params: Vec<_> = params
                    .iter()
                    .map(|p| (p.name.to_string(), p.has_default, p.is_vararg))
                    .collect();
                (params, receiver_type_index)
            }
            other => panic!("{other:?}"),
        };
        let plain = |name: &str| (name.to_owned(), false, false);
        assert_eq!(
            parameters(1),
            (vec![plain("x"), ("rest".to_owned(), false, true)], None)
        );
        // The JVM passes the receiver first, under a name no source can write.
        assert_eq!(
            parameters(2),
            (
                vec![plain("$this$g"), ("y".to_owned(), true, false)],
                Some(0)
            )
        );

        let property = |index| match facade.member(db, index).expect("a member").kind {
            MemberDeclKind::Property {
                is_var,
                has_custom_getter,
                has_custom_setter,
                has_delegate,
                receiver_type_index,
            } => (
                [is_var, has_custom_getter, has_custom_setter, has_delegate],
                receiver_type_index,
            ),
            other => panic!("{other:?}"),
        };
        assert_eq!(property(4), ([false; 4], None));
        assert_eq!(property(5), ([true, true, true, false], None));
        assert_eq!(property(6), ([false, true, false, false], Some(0)));
        assert_eq!(property(7), ([false, false, false, true], None));
        let setter = |index| {
            facade
                .member(db, index)
                .expect("a member")
                .setter_visibility
        };
        assert_eq!(setter(5), Some(Visibility::Private));
        assert_eq!(setter(4), None);
    });
}

#[test]
fn a_facade_member_states_its_api_version() {
    let text = "@SinceKotlin(\"2.1\") fun f() {}
        @get:SinceKotlin(\"2.2\") val x = 1
        fun g() {}
        @SinceKotlin(\"2.3\") class C";
    with_facade(text, |db, facade| {
        let found: Vec<_> = (0..5)
            .map(|index| {
                let found = facade.member_kotlin_api_availability(db, index);
                [found.property, found.getter].map(|v| v.map(|v| (v.major, v.minor)))
            })
            .collect();
        assert_eq!(
            found,
            [
                [Some((2, 1)), None],
                [None, Some((2, 2))],
                [None, None],
                // The class is an item of the file, not a member of the facade.
                [None, None],
                [None, None],
            ]
        );
    });
}

#[test]
fn a_file_without_members_has_an_empty_facade() {
    with_facade("class C { fun f() {} }", |db, facade| {
        assert!(facade.members(db).is_empty());
        assert!(facade.members_by_name(db, &Name::new("f")).is_empty());
        assert_eq!(facade.member_param_count(db, 0), None);
        assert_eq!(facade.member_inline_param_kind(db, 0, 0), None);
    });
}
