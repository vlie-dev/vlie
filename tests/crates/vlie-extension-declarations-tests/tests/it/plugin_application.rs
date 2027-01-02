// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How a plugin's output changes the Java class it read: whole or not at
//! all, with the source's members in their places and each plugin's own
//! output checked against the class as the source declares it.

use std::sync::Arc;

use vlie_extension_abi::{self as api, Fact, Member};
use vlie_extension_declarations::extensions::java_declarations;

use vlie_declaration_index::normalized_java_declarations;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{FileAstId, Item, MemberItem};
use vlie_salsa::TestDb;
use vlie_test_mocks::MockExtensionHost;

use crate::support::*;

pub(super) fn same_named(name: &str, types: &[api::Type]) -> Member {
    Member::Method(method(name, types))
}

/// The declaration of the member at `slot` of the class `path`.
pub(super) fn member_id(run: &Plugins, path: &str, slot: usize) -> FileAstId {
    match &run.class(path).members[slot] {
        MemberItem::Field(f) => f.ast_id,
        MemberItem::Method(m) => m.ast_id,
        MemberItem::Constructor(c) => c.ast_id,
        MemberItem::Nested(n) => n.ast_id,
        other => panic!("{other:?}"),
    }
}

/// The source's members keep their indexes, which every other fact about a
/// class counts on, and the plugins' follow in the order of the plugins.
#[test]
fn added_members_follow_the_source_members_in_plugin_order() {
    let run = plugins(
        "@p.Gen class C { int a; void b() {} }",
        [
            members([same_named("x", &[]), same_named("y", &[])]),
            members([same_named("z", &[])]),
        ],
    );
    assert_eq!(
        run.members("C"),
        [
            "int a",
            "- b()",
            "public void x()",
            "public void y()",
            "public void z()"
        ]
    );
    let declarations = run.declarations();
    let synthetic: Vec<_> = declarations
        .synthetic_members()
        .iter()
        .map(|m| (m.class.clone(), m.member_index, m.extension.as_str()))
        .collect();
    let top = ItemLoc::top_level(0);
    assert_eq!(
        synthetic,
        [
            (top.clone(), 2, "one"),
            (top.clone(), 3, "one"),
            (top.clone(), 4, "two")
        ]
    );
    assert_eq!(declarations.synthetic(&top, 1), None, "a source member");
    assert_eq!(declarations.synthetic(&top, 5), None, "past the members");
    assert_eq!(
        declarations.synthetic(&ItemLoc::top_level(1), 2),
        None,
        "another class"
    );
}

/// The records come in the order of the classes, whatever order the plugins
/// reached them in.
#[test]
fn synthetic_members_are_ordered_by_class_and_index() {
    let (mut db, file) = TestDb::single_java(concat!(
        "@p.Gen class A { @p.Gen class In { @p.Gen class Deep {} } @p.Gen class Last {} }\n",
        "@p.Gen class B {}\n",
    ));
    let host = Arc::new(MockExtensionHost::new(vec![
        extension("one", &["p.Gen"]),
        extension("two", &["p.Gen"]),
    ]));
    for id in ["one", "two"] {
        for class in ["A", "In", "Deep", "Last", "B"] {
            host.script(id, class, Ok(members([same_named(id, &[])])));
        }
    }
    install(&mut db, &host);
    let declarations = java_declarations(db.db(), file);
    let found: Vec<_> = declarations
        .synthetic_members()
        .iter()
        .map(|m| (m.class.clone(), m.member_index, m.extension.as_str()))
        .collect();
    let a = ItemLoc::top_level(0);
    let inner = a.clone().nested(0);
    let classes = [
        (a.clone(), 2),
        (inner.clone(), 1),
        (inner.nested(0), 0),
        (a.nested(1), 0),
        (ItemLoc::top_level(1), 0),
    ];
    let expected: Vec<_> = classes
        .into_iter()
        .flat_map(|(class, first)| [(class.clone(), first, "one"), (class, first + 1, "two")])
        .collect();
    assert_eq!(found, expected);
    for (class, index, extension) in expected {
        let member = declarations.synthetic(&class, index).expect("a member");
        assert_eq!(member.extension, extension);
    }
}

/// An output that one wrong value makes invalid changes nothing: not its
/// other members, modifications, facts or reports.
#[test]
fn an_invalid_output_applies_nothing_of_it() {
    let sneaky = |slot| Fact::SneakyThrows {
        slot,
        types: Vec::new(),
    };
    let bad = [
        ("a member", members([Member::Field(field("f", prim("x")))])),
        ("a fact", facts([sneaky(7)])),
        ("a report", facts([report("r", Some(7), None, None)])),
    ];
    let source = "@p.Gen class C { void m() {} }";
    for (what, output) in bad {
        let whole = api::PluginOutput {
            members: std::iter::once(same_named("added", &[]))
                .chain(output.members)
                .collect(),
            facts: [
                sneaky(0),
                report("fine", None, None, None),
                Modify {
                    is_final: Some(true),
                    ..Modify::default()
                }
                .into(),
            ]
            .into_iter()
            .chain(output.facts)
            .collect(),
        };
        let run = plugins(source, [whole, members([same_named("kept", &[])])]);
        let declarations = run.declarations();
        let [failure] = declarations.failures() else {
            panic!("{what}: one failure");
        };
        assert_eq!(failure.extension, "one", "{what}");
        assert_eq!(failure.class_name, "C", "{what}");
        assert_eq!(failure.class, run.class("C").ast_id, "{what}");
        assert!(declarations.facts().is_empty(), "{what}");
        assert!(declarations.reports().is_empty(), "{what}");
        assert_eq!(
            class_text(run.class("C")),
            "@p.Gen class C",
            "{what}: no modifier"
        );
        // The next plugin's output applies all the same.
        assert_eq!(run.members("C"), ["- m()", "public void kept()"], "{what}");
    }
}

#[test]
fn a_class_no_output_changes_is_shared_with_the_item_tree() {
    let source = "@p.Gen class C { class In {} void m() {} } class Other {}";
    let note = facts([
        report("note", None, None, None),
        Fact::SneakyThrows {
            slot: 1,
            types: Vec::new(),
        },
    ]);
    let run = plugins(source, [note]);
    let declarations = run.declarations();
    assert_eq!(declarations.reports().len(), 1);
    assert_eq!(declarations.facts().len(), 1);
    let base = normalized_java_declarations(run.db.db(), run.file);
    for index in 0..2 {
        let (Item::Class(new), Item::Class(old)) =
            (&declarations.tree.items[index], &base.items[index])
        else {
            panic!("two classes");
        };
        assert!(Arc::ptr_eq(new, old), "class {index}");
    }

    // With nothing to record either, the file keeps its own tree.
    let silent = plugins(source, [api::PluginOutput::default()]);
    assert!(Arc::ptr_eq(
        &silent.declarations().tree,
        normalized_java_declarations(silent.db.db(), silent.file)
    ));
    // So it does when what a plugin changes is what the source has.
    let same = plugins(
        source,
        [facts([Modify {
            access: Some(api::Access::Package),
            ..Modify::default()
        }
        .into()])],
    );
    assert!(Arc::ptr_eq(
        &same.declarations().tree,
        normalized_java_declarations(same.db.db(), same.file)
    ));

    // A change copies the class it changes and leaves its siblings shared.
    let changed = plugins(source, [members([same_named("x", &[])])]);
    let base = normalized_java_declarations(changed.db.db(), changed.file);
    let shared = |index: usize| {
        let (Item::Class(new), Item::Class(old)) = (
            &changed.declarations().tree.items[index],
            &base.items[index],
        ) else {
            panic!("two classes");
        };
        Arc::ptr_eq(new, old)
    };
    assert!(!shared(0));
    assert!(shared(1));
}

#[test]
fn a_modification_changes_only_what_it_states() {
    let source = "@p.Gen class C { private int f; static void m() {} C() {} class N {} }";
    let kept = ["private int f", "static - m()", "new()", "class N"];
    let changed = |slot: usize, text: &str| {
        let mut lines = kept.map(String::from);
        lines[slot] = text.into();
        lines
    };
    let public = Modify {
        access: Some(api::Access::Public),
        ..Modify::default()
    };
    let of = |slot, change: Modify| Modify {
        slot: Some(slot),
        ..change
    };
    for (what, change, expected) in [
        (
            "a field's access",
            of(0, public.clone()),
            changed(0, "public int f"),
        ),
        (
            "a field's modifiers",
            of(
                0,
                Modify {
                    is_static: Some(true),
                    is_final: Some(true),
                    ..Modify::default()
                },
            ),
            changed(0, "private static final int f"),
        ),
        (
            "a field's type",
            of(
                0,
                Modify {
                    ty: Some(ty("String")),
                    ..Modify::default()
                },
            ),
            changed(0, "private String f"),
        ),
        (
            "a method no longer static",
            of(
                1,
                Modify {
                    is_static: Some(false),
                    ..Modify::default()
                },
            ),
            changed(1, "- m()"),
        ),
        (
            "a method's annotation",
            of(
                1,
                Modify {
                    annotations: vec![annotation("q.Extra")],
                    ..Modify::default()
                },
            ),
            changed(1, "@q.Extra static - m()"),
        ),
        (
            "a constructor's access",
            of(2, public.clone()),
            changed(2, "public new()"),
        ),
        (
            "a nested class",
            of(
                3,
                Modify {
                    is_static: Some(true),
                    annotations: vec![annotation("q.Extra")],
                    ..public.clone()
                },
            ),
            changed(3, "@q.Extra public static class N"),
        ),
    ] {
        let run = plugins(source, [facts([change.into()])]);
        assert_eq!(run.failures(), [""; 0], "{what}");
        assert_eq!(run.members("C"), expected, "{what}");
        assert_eq!(class_text(run.class("C")), "@p.Gen class C", "{what}");
    }

    let run = plugins(
        source,
        [facts([Modify {
            is_final: Some(true),
            annotations: vec![annotation("q.Extra")],
            ..public
        }
        .into()])],
    );
    assert_eq!(
        class_text(run.class("C")),
        "@p.Gen @q.Extra public final class C"
    );
    assert_eq!(run.members("C"), kept, "the class's members");
}

#[test]
fn a_modification_of_what_cannot_change_fails() {
    let flag = |slot, is_static| Modify {
        slot,
        is_static,
        ..Modify::default()
    };
    let retyped = |slot| Modify {
        slot,
        ty: Some(prim("int")),
        ..Modify::default()
    };
    let nowhere = |at| {
        format!("modify names slot {at}, which no field, method or nested type of the class holds")
    };
    let only_field = "modify changes a type, which only a field's slot may";
    let kotlin = "modify output with Kotlin modality or access is unsupported";
    for (what, change, message) in [
        (
            "a constructor's flag",
            flag(Some(2), Some(true)),
            nowhere(2),
        ),
        (
            "a constructor no longer final",
            Modify {
                slot: Some(2),
                is_final: Some(false),
                ..Modify::default()
            },
            nowhere(2),
        ),
        ("an initializer", flag(Some(3), None), nowhere(3)),
        ("no member", flag(Some(4), None), nowhere(4)),
        ("a class's type", retyped(None), only_field.into()),
        ("a method's type", retyped(Some(1)), only_field.into()),
        ("a constructor's type", retyped(Some(2)), only_field.into()),
        (
            "a modality",
            Modify {
                modality: Some(api::Modality::Open),
                ..Modify::default()
            },
            kotlin.into(),
        ),
        (
            "internal access",
            Modify {
                access: Some(api::Access::Internal),
                ..Modify::default()
            },
            kotlin.into(),
        ),
    ] {
        let run = plugins(
            "@p.Gen class C { int f; void m() {} C() {} {} }",
            [facts([change.into()])],
        );
        assert_eq!(run.failures(), [format!("one: {message}")], "{what}");
    }
}

/// An abstract declaration is never final, nor an abstract method static
/// (JLS 8.1.1.2, 8.4.3), and an interface is abstract without saying so
/// (JLS 9.1.1.1).
#[test]
fn a_modification_never_makes_an_abstract_declaration_final() {
    let make = |slot, is_static, is_final| Modify {
        slot,
        is_static,
        is_final,
        ..Modify::default()
    };
    let yes = Some(true);
    for (source, change, message) in [
        (
            "@p.Gen abstract class C {}",
            make(None, None, yes),
            Some("modify makes class `C` both abstract and final"),
        ),
        (
            "@p.Gen interface C {}",
            make(None, None, yes),
            Some("modify makes class `C` both abstract and final"),
        ),
        (
            "@p.Gen @interface C {}",
            make(None, None, yes),
            Some("modify makes class `C` both abstract and final"),
        ),
        ("@p.Gen class C {}", make(None, None, yes), None),
        ("@p.Gen abstract class C {}", make(None, yes, None), None),
        (
            "@p.Gen abstract class C { abstract void m(); }",
            make(Some(0), yes, None),
            Some("modify makes method `m` abstract and also final or static"),
        ),
        (
            "@p.Gen abstract class C { abstract void m(); }",
            make(Some(0), None, yes),
            Some("modify makes method `m` abstract and also final or static"),
        ),
        (
            "@p.Gen interface C { void m(); }",
            make(Some(0), None, yes),
            Some("modify makes method `m` abstract and also final or static"),
        ),
        (
            "@p.Gen abstract class C { void m() {} }",
            make(Some(0), yes, yes),
            None,
        ),
        (
            "@p.Gen class C { abstract class N {} }",
            make(Some(0), None, yes),
            Some("modify makes nested class `N` both abstract and final"),
        ),
        (
            "@p.Gen class C { interface N {} }",
            make(Some(0), None, yes),
            Some("modify makes nested class `N` both abstract and final"),
        ),
        (
            "@p.Gen class C { @interface N {} }",
            make(Some(0), None, yes),
            Some("modify makes nested class `N` both abstract and final"),
        ),
        (
            "@p.Gen class C { abstract class N {} }",
            make(Some(0), yes, None),
            None,
        ),
        (
            "@p.Gen class C { class N {} }",
            make(Some(0), None, yes),
            None,
        ),
        ("@p.Gen class C { int f; }", make(Some(0), yes, yes), None),
    ] {
        let run = plugins(source, [facts([change.clone().into()])]);
        let expected: Vec<String> = message.iter().map(|m| format!("one: {m}")).collect();
        assert_eq!(
            run.failures(),
            expected,
            "{source} at {:?}: static {:?}, final {:?}",
            change.slot,
            change.is_static,
            change.is_final
        );
    }
}

/// Two changes of one slot count together, in one output and across plugins.
#[test]
fn later_modifications_build_on_earlier_ones() {
    let source = "@p.Gen class C { abstract void m(); int f; }";
    let change = |slot, is_final| -> Fact {
        Modify {
            slot: Some(slot),
            is_final: Some(is_final),
            ..Modify::default()
        }
        .into()
    };
    let annotated = |name: &str| -> Fact {
        Modify {
            slot: Some(1),
            annotations: vec![annotation(name)],
            ..Modify::default()
        }
        .into()
    };
    let run = plugins(
        source,
        [
            facts([change(1, true), annotated("q.A"), annotated("q.B")]),
            facts([annotated("q.D")]),
        ],
    );
    assert_eq!(run.members("C")[1], "@q.A @q.B @q.D final int f");

    let undone = plugins(
        source,
        [facts([change(1, true)]), facts([change(1, false)])],
    );
    assert_eq!(undone.members("C")[1], "int f");

    // An earlier plugin made the class final, so a later one can't.
    let final_class = plugins(
        "@p.Gen class C { class N {} void m() {} }",
        [
            facts([Modify {
                is_static: Some(true),
                slot: Some(1),
                ..Modify::default()
            }
            .into()]),
            facts([Modify {
                is_final: Some(true),
                slot: Some(1),
                ..Modify::default()
            }
            .into()]),
        ],
    );
    assert_eq!(final_class.members("C"), ["class N", "static final - m()"]);
}

/// A slot and a name mean the source's members to every plugin, so what an
/// earlier plugin added can't make a later one's wrong output right, and the
/// order of two plugins changes no failure.
#[test]
fn a_plugin_names_only_members_of_the_source() {
    let adds = || {
        members([
            Member::Field(api::FieldOut {
                annotations: vec![annotation("q.Mark")],
                ..field("extra", prim("int"))
            }),
            same_named("added", &[]),
        ])
    };
    let source = "@p.Gen class C { void m() {} }";
    let delegate = Fact::Delegate {
        field: "extra".into(),
        types: Vec::new(),
        excludes: Vec::new(),
    };
    for (what, output, message) in [
        (
            "modify",
            facts([Modify {
                slot: Some(1),
                ..Modify::default()
            }
            .into()]),
            "modify names slot 1, which no field, method or nested type of the class holds",
        ),
        (
            "sneaky_throws",
            facts([Fact::SneakyThrows {
                slot: 2,
                types: Vec::new(),
            }]),
            "sneaky_throws names slot 2, which no method or constructor of the class holds",
        ),
        (
            "a report's slot",
            facts([report("r", Some(1), None, None)]),
            "report names slot 1, which no member of the class holds",
        ),
        (
            "a report's cause",
            facts([report("r", None, Some("extra"), None)]),
            "cause `extra` names no field of the class",
        ),
        (
            "delegate",
            facts([delegate]),
            "delegate names `extra`, which is no field of the class",
        ),
        (
            "a member's cause",
            members([Member::Method(api::MethodOut {
                cause: Some("extra".into()),
                ..method("m2", &[])
            })]),
            "cause `extra` names no field of the class",
        ),
        (
            "an assignment",
            members([Member::Constructor(api::ConstructorOut {
                assigns: Some(vec!["extra".into()]),
                ..constructor(&[])
            })]),
            "a constructor assigns `extra`, which is no field of the class",
        ),
    ] {
        let after = plugins(source, [adds(), output.clone()]);
        assert_eq!(after.failures(), [format!("two: {message}")], "{what}");
        let before = plugins(source, [output, adds()]);
        assert_eq!(before.failures(), [format!("one: {message}")], "{what}");
    }
}

#[test]
fn a_kotlin_declaration_is_no_output_for_a_java_class() {
    for (output, name) in [
        (Fact::AddSupertype(ty("A")), "add_supertype"),
        (
            Fact::SynthesizeCompanion(Vec::new()),
            "synthesize_companion",
        ),
        (
            Fact::SynthesizeObject {
                name: "O".into(),
                members: Vec::new(),
            },
            "synthesize_object",
        ),
        (
            Fact::SynthesizeTopLevel(Box::new(same_named("m", &[]))),
            "synthesize_top_level",
        ),
    ] {
        let run = plugins("@p.Gen class C {}", [facts([output])]);
        assert_eq!(
            run.failures(),
            [format!("one: {name} output is unsupported")]
        );
    }
}
