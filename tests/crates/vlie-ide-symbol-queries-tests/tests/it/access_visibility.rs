// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use rowan::TextSize;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::access::Access;
use vlie_ide_symbol_queries::navigation::{symbol_at, type_decl};
use vlie_item_tree::Visibility;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, SourceFile, TypeId};
use vlie_test_mocks::TestDb;

fn at(text: &str, name: &str) -> TextSize {
    TextSize::of(&text[..text.find(name).unwrap()])
}

fn declared_class<'db>(db: &'db TestDb, file: SourceFile, text: &str, name: &str) -> TypeId<'db> {
    match symbol_at(db.db(), file, at(text, name)).unwrap() {
        DefKind::Type(class) => class,
        _ => panic!("expected a class at {name}"),
    }
}

#[test]
fn java_protected_receiver_must_be_the_accessing_subclass_or_its_subtype() {
    let mut fixture = TestDb::new();
    let base_text = "package p; public class Base { protected void instance() {} protected static void shared() {} private void secret() {} void packageOnly() {} public void open() {} }";
    let sub_text = "package q; import p.Base; public class Sub extends Base { void f(Base b, Sub s) { b.instance(); super.instance(); s.instance(); } }";
    let leaf_text = "package q; public class Leaf extends Sub {}";
    let peer_text = "package q; import p.Base; public class Peer extends Base {}";
    let package_text = "package p; class Same { void use(Base b) { b.instance(); } }";
    let outside_text =
        "package r; import p.Base; class Other { void use(Base b) { b.instance(); } }";
    let (base_file, _) = fixture.add_java(base_text);
    let (sub_file, _) = fixture.add_java(sub_text);
    let (leaf_file, _) = fixture.add_java(leaf_text);
    let (peer_file, _) = fixture.add_java(peer_text);
    let (package_file, _) = fixture.add_java(package_text);
    let (outside_file, _) = fixture.add_java(outside_text);
    fixture.seal_workspace();

    let db = fixture.db();
    let base = declared_class(&fixture, base_file, base_text, "Base");
    let sub = declared_class(&fixture, sub_file, sub_text, "Sub");
    let leaf = declared_class(&fixture, leaf_file, leaf_text, "Leaf");
    let peer = declared_class(&fixture, peer_file, peer_text, "Peer");
    let root = vlie_parse_queries::queries::full_cst(db, sub_file).cst();
    let access = Access::at(
        db,
        sub_file,
        &root,
        at(sub_text, "b.instance") + TextSize::of("b."),
    );
    let decl = type_decl(db, access.view, base);
    let members = decl.members(db);
    let member = |name: &str| members.iter().find(|m| m.name.as_str() == name).unwrap();
    for (receiver, expected) in [(base, false), (sub, true), (leaf, true), (peer, false)] {
        assert_eq!(access.member(receiver, base, member("instance")), expected);
        assert_eq!(
            access.visible(base, Visibility::Protected, Some(receiver)),
            expected
        );
    }
    assert!(access.member(base, base, member("shared")));
    assert!(access.member(sub, base, member("shared")));
    assert!(!access.member(sub, base, member("secret")));
    assert!(!access.member(sub, base, member("packageOnly")));
    assert!(access.member(sub, base, member("open")));
    let super_access = Access::at(
        db,
        sub_file,
        &root,
        at(sub_text, "super.instance") + TextSize::of("super."),
    );
    assert!(super_access.visible(base, Visibility::Protected, Some(base)));

    for (file, text, expected) in [
        (package_file, package_text, true),
        (outside_file, outside_text, false),
    ] {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let site = Access::at(db, file, &root, at(text, "b.instance") + TextSize::of("b."));
        assert_eq!(site.member(base, base, member("instance")), expected);
        assert_eq!(
            site.visible(base, Visibility::PackagePrivate, Some(base)),
            expected
        );
        assert!(!site.reaches_private(base));
        assert!(site.visible(base, Visibility::Public, Some(base)));
    }
}

#[test]
fn kotlin_protected_access_depends_on_subclass_and_receiver_even_inside_same_package() {
    let mut fixture = TestDb::new();
    let base_text = "package p\nopen class Base { protected fun hidden() {} }";
    let child_text = "package p\nopen class Child : Base() { fun use(b: Base, c: Child) { b.hidden(); c.hidden(); super.hidden() } }";
    let other_text = "package p\nclass Other { fun use(b: Base) { b.hidden() } }";
    let leaf_text = "package p\nclass Leaf : Child()";
    let (base_file, _) = fixture.add_kotlin(base_text);
    let (child_file, _) = fixture.add_kotlin(child_text);
    let (other_file, _) = fixture.add_kotlin(other_text);
    let (leaf_file, _) = fixture.add_kotlin(leaf_text);
    fixture.seal_workspace();
    let db = fixture.db();
    let base = declared_class(&fixture, base_file, base_text, "Base");
    let child = declared_class(&fixture, child_file, child_text, "Child");
    let leaf = declared_class(&fixture, leaf_file, leaf_text, "Leaf");
    let root = vlie_parse_queries::queries::full_cst(db, child_file).cst();
    let site = Access::at(
        db,
        child_file,
        &root,
        at(child_text, "c.hidden") + TextSize::of("c."),
    );
    let decl = type_decl(db, site.view, base);
    let members = decl.members(db);
    let hidden = members
        .iter()
        .find(|m| m.name.as_str() == "hidden")
        .unwrap();
    assert!(!site.member(base, base, hidden));
    assert!(site.member(child, base, hidden));
    assert!(site.member(leaf, base, hidden));
    let super_site = Access::at(
        db,
        child_file,
        &root,
        at(child_text, "super.hidden") + TextSize::of("super."),
    );
    assert!(super_site.member(base, base, hidden));
    let root = vlie_parse_queries::queries::full_cst(db, other_file).cst();
    let outsider = Access::at(
        db,
        other_file,
        &root,
        at(other_text, "b.hidden") + TextSize::of("b."),
    );
    assert!(!outsider.member(base, base, hidden));
}

#[test]
fn private_companion_members_belong_to_the_containing_class_but_not_siblings() {
    let text = "class Container { companion object Named { private fun secret() {} }; fun use() { secret() } }\nclass Outside { fun use() {} }";
    let (mut fixture, file) = TestDb::single_kotlin(text);
    fixture.seal_workspace();
    let owner = declared_class(&fixture, file, text, "Named");
    let db = fixture.db();
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let site = Access::at(db, file, &root, at(text, "fun use() { secret"));
    let decl = type_decl(db, site.view, owner);
    let members = decl.members(db);
    let secret = members
        .iter()
        .find(|member| member.name.as_str() == "secret")
        .unwrap();
    assert!(site.reaches_private(owner));
    assert!(site.member(owner, owner, secret));
    let outside = Access::at(
        db,
        file,
        &root,
        at(text, "class Outside") + TextSize::of("class Outside {"),
    );
    assert!(!outside.reaches_private(owner));
    assert!(!outside.member(owner, owner, secret));
}

#[test]
fn kotlin_top_level_private_access_is_file_local_and_internal_access_uses_friends() {
    let mut fixture = TestDb::new();
    let text = "package p\nprivate fun secret() {}\ninternal fun ours() {}\nfun use() { secret(); ours() }";
    let (def, def_id) = fixture.add_kotlin(text);
    let other = "package p\nfun use() { ours() }";
    let (same, same_id) = fixture.add_kotlin(other);
    let (friend, friend_id) = fixture.add_kotlin(other);
    let (unrelated, unrelated_id) = fixture.add_kotlin(other);
    fixture.seal_workspace();
    let lib = CompilationId {
        module: "lib".into(),
        name: "main".into(),
    };
    let test = CompilationId {
        module: "friend".into(),
        name: "test".into(),
    };
    let app = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let compilations = BTreeMap::from([
        (lib.clone(), Compilation::default()),
        (
            test.clone(),
            Compilation {
                friend_compilations: vec![lib.clone()],
                ..Default::default()
            },
        ),
        (
            app.clone(),
            Compilation {
                depends_on: vec![lib.clone()],
                ..Default::default()
            },
        ),
    ]);
    let table = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([
            (def_id, lib.clone()),
            (same_id, lib),
            (friend_id, test),
            (unrelated_id, app),
        ]),
        compilations,
    );
    fixture.db_mut().set_file_compilations(table);
    let db = fixture.db();
    let DefKind::Function(secret) = symbol_at(db, def, at(text, "secret")).unwrap() else {
        panic!("expected function");
    };
    let DefKind::Function(ours) = symbol_at(db, def, at(text, "ours")).unwrap() else {
        panic!("expected function");
    };
    for (file, source, private, internal) in [
        (def, text, true, true),
        (same, other, false, true),
        (friend, other, false, true),
        (unrelated, other, false, false),
    ] {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let site = Access::at(db, file, &root, at(source, "fun use"));
        assert_eq!(
            site.visible(secret.owner, Visibility::Private, None),
            private
        );
        assert_eq!(
            site.visible(ours.owner, Visibility::Internal, None),
            internal
        );
    }
}

#[test]
fn top_level_private_access_differs_for_nested_java_and_kotlin_classes() {
    for (language, text, expect_nested) in [
        (
            Language::Java,
            "class Outer { static class Nested { private void secret() {} } void use() {} }",
            true,
        ),
        (
            Language::Kotlin,
            "class Outer { class Nested { private fun secret() {} }; fun use() {} }",
            false,
        ),
    ] {
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let owner = declared_class(&fixture, file, text, "Nested");
        let db = fixture.db();
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let site = Access::at(db, file, &root, at(text, "use()"));
        assert_eq!(site.reaches_private(owner), expect_nested, "{language:?}");
    }
}

#[test]
fn protected_receivers_in_body_classes_use_actual_local_and_anonymous_subtypes() {
    use vlie_analysis::body_classes::{anonymous_at, body_class_at};
    use vlie_salsa::DeclOrigin;

    for (language, base_text, text) in [
        (
            Language::Java,
            "package p; public class Base { protected void hidden() {} }",
            "package q; import p.Base; class Reader { void make() { class Local extends Base { void localSite(Base other) { super.hidden(); other.hidden(); } } Base value = new Base() { void anonSite(Base other) { super.hidden(); other.hidden(); } }; } }",
        ),
        (
            Language::Kotlin,
            "package p\nopen class Base { protected fun hidden() {} }",
            "package q\nimport p.Base\nclass Reader { fun make() { class Local : Base() { fun localSite(other: Base) { super.hidden(); other.hidden() } }; val value = object : Base() { fun anonSite(other: Base) { super.hidden(); other.hidden() } } } }",
        ),
    ] {
        let mut fixture = TestDb::new();
        let (base_file, _) = fixture.add_file_lang(base_text, language);
        let (reader, _) = fixture.add_file_lang(text, language);
        fixture.seal_workspace();
        let db = fixture.db();
        let base = declared_class(&fixture, base_file, base_text, "Base");
        let local = body_class_at(db, reader, at(text, "Local")).unwrap();
        let anonymous = anonymous_at(db, reader, at(text, "anonSite")).unwrap();
        assert!(matches!(local.origin_ref(db), DeclOrigin::Local { .. }));
        assert!(matches!(
            anonymous.origin_ref(db),
            DeclOrigin::Anonymous { .. }
        ));
        let root = vlie_parse_queries::queries::full_cst(db, reader).cst();
        let positions = text
            .match_indices("super.hidden")
            .zip(text.match_indices("other.hidden"));
        for (owner, ((super_at, _), (other_at, _))) in [local, anonymous].into_iter().zip(positions)
        {
            let super_site = Access::at(
                db,
                reader,
                &root,
                TextSize::of(&text[..super_at + "super.".len()]),
            );
            assert_eq!(
                super_site.classes.first().copied(),
                Some(owner),
                "{language:?}"
            );
            assert!(
                super_site.visible(base, Visibility::Protected, Some(base)),
                "{language:?}"
            );
            let other_site = Access::at(
                db,
                reader,
                &root,
                TextSize::of(&text[..other_at + "other.".len()]),
            );
            assert!(
                other_site.visible(base, Visibility::Protected, Some(owner)),
                "{language:?}"
            );
            assert!(
                !other_site.visible(base, Visibility::Protected, Some(base)),
                "{language:?}"
            );
            assert!(other_site.inherited(base, None), "{language:?}");
        }
        let outside = Access::at(db, reader, &root, at(text, "make()"));
        assert!(!outside.inherited(base, None));
    }
}

#[test]
fn java_private_nested_members_are_visible_to_nestmates_but_not_same_package_peers() {
    let mut fixture = TestDb::new();
    let text = "package p; class Outer { class Left { private void secret() {} } class Right { void site() {} } } class Peer { void peerSite() {} }";
    let (file, _) = fixture.add_java(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let left = declared_class(&fixture, file, text, "Left");
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let right = Access::at(db, file, &root, at(text, "site()"));
    assert!(right.reaches_private(left));
    assert!(right.visible(left, Visibility::Private, Some(left)));
    let peer = Access::at(db, file, &root, at(text, "peerSite()"));
    assert!(!peer.reaches_private(left));
    assert!(!peer.visible(left, Visibility::Private, Some(left)));
}
