// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The definition a resolved member is, by what its class declares.

use std::sync::Arc;

use vlie_hir_queries::{DefKind, InnerClass, MemberId, file_functions, inner_class_type_id};
use vlie_inference_context::context::{MemberKinds, member_def_id};
use vlie_salsa::{Db, FileId, SourceFile, TypeId};

use crate::support::{class_id, java, kotlin};

fn kind(definition: DefKind<'_>) -> (&'static str, u32) {
    match definition {
        DefKind::Function(member) => ("function", member.index),
        DefKind::Constructor(member) => ("constructor", member.index),
        DefKind::Property(member) => ("property", member.index),
        DefKind::Field(member) => ("field", member.index),
        _ => panic!("no member"),
    }
}

/// The kinds of the first `count` members of `class`, which says of a member
/// it doesn't find that it is a type.
fn kinds<'db>(
    db: &'db dyn Db,
    from: FileId,
    class: TypeId<'db>,
    count: u32,
) -> Vec<Option<(&'static str, u32)>> {
    let mut members = MemberKinds::default();
    (0..count)
        .map(|index| {
            let implied = |member: MemberId<'db>| DefKind::Type(member.owner);
            match member_def_id(db, from, &mut members, class, index, implied).kind {
                DefKind::Type(owner) => {
                    assert_eq!(owner, class);
                    None
                }
                found => Some(kind(found)),
            }
        })
        .collect()
}

/// The class of the last body of `file`, which an inner class declares.
fn inner_class<'db>(db: &'db dyn Db, file: SourceFile) -> TypeId<'db> {
    let functions = file_functions(db, file);
    let inner = functions.last().expect("a body of the inner class");
    assert!(matches!(
        inner.inner_class(db),
        Some(InnerClass::Local(_) | InnerClass::Anonymous(_))
    ));
    inner_class_type_id(db, *inner).expect("the inner class")
}

#[test]
fn a_member_of_a_java_class_is_what_the_class_declares() {
    let (db, file) = java("enum E { ONE; int field; E() {} void method() {} }");
    let found = kinds(&*db, file.file_id(&*db), class_id(&*db, file, "E"), 9);
    let expected = [
        ("field", 0),
        ("field", 1),
        ("constructor", 2),
        ("function", 3),
    ];
    assert_eq!(found[..4], expected.map(Some));
    assert_eq!(
        found[8], None,
        "`values` and `valueOf` are implicit, and no more"
    );
}

#[test]
fn a_member_of_a_kotlin_class_is_what_the_class_declares() {
    let (db, file) = kotlin("class A { constructor()\n val property = 1\n fun function() {} }");
    let found = kinds(&*db, file.file_id(&*db), class_id(&*db, file, "A"), 4);
    let expected = [("constructor", 0), ("property", 1), ("function", 2)];
    assert_eq!(
        found,
        [
            Some(expected[0]),
            Some(expected[1]),
            Some(expected[2]),
            None
        ]
    );
}

/// No class index lists the members of a class that a body declares.
#[test]
fn a_member_of_a_local_class_is_what_the_body_declares() {
    let source = "class A { void f() { class L { int field; L() {} void method() {} } } }";
    let (db, file) = java(source);
    let found = kinds(&*db, file.file_id(&*db), inner_class(&*db, file), 4);
    let expected = [("field", 0), ("constructor", 1), ("function", 2)];
    assert_eq!(
        found,
        [
            Some(expected[0]),
            Some(expected[1]),
            Some(expected[2]),
            None
        ]
    );
}

#[test]
fn a_member_of_an_anonymous_object_is_what_the_body_declares() {
    let source = "fun f() { object { val property = 1\n fun function() {} } }";
    let (db, file) = kotlin(source);
    let found = kinds(&*db, file.file_id(&*db), inner_class(&*db, file), 3);
    assert_eq!(found, [Some(("property", 0)), Some(("function", 1)), None]);
}

/// The declaration of a class is read once for all its members. A class of the
/// body is not an entry, because its members come from the body.
#[test]
fn the_members_of_one_class_share_its_declaration() {
    let (db, file) = java("class A { int a; int b; } class B { void f() { new A() {}.a(); } }");
    let (from, a, b) = (
        file.file_id(&*db),
        class_id(&*db, file, "A"),
        class_id(&*db, file, "B"),
    );
    let mut members = MemberKinds::default();
    member_def_id(&*db, from, &mut members, a, 0, DefKind::Function);
    let declared = members[&a].clone();
    member_def_id(&*db, from, &mut members, a, 1, DefKind::Function);
    assert!(Arc::ptr_eq(&declared, &members[&a]));
    assert_eq!(members.len(), 1);
    member_def_id(&*db, from, &mut members, b, 0, DefKind::Field);
    assert_eq!(members.len(), 2);
}

#[test]
fn a_class_of_a_body_is_no_declaration_of_the_index() {
    let (db, file) = java("class A { void f() { class L { void method() {} } } }");
    let class = inner_class(&*db, file);
    let mut members = MemberKinds::default();
    let found = member_def_id(
        &*db,
        file.file_id(&*db),
        &mut members,
        class,
        0,
        DefKind::Field,
    );
    assert_eq!(kind(found.kind), ("function", 0));
    assert!(members.is_empty());
}
