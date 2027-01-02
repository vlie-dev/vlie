// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Facts, report positions, and constructor initialization provenance.

use vlie_declaration_types::ItemLoc;
use vlie_extension_abi::{self as api, Fact, Member};
use vlie_extension_declarations::extensions::ClassFact;

use crate::plugin_application::{member_id, same_named};
use crate::support::*;

/// A field a plugin gives another type no longer holds its written
/// initializer's value. Giving it the type it had is no change.
#[test]
fn a_retyped_field_is_recorded_once_while_its_type_differs() {
    let source = "@p.Gen class C { int a = 1; int b = 2; }";
    let to = |slot, name: &str| -> Fact {
        Modify {
            slot: Some(slot),
            ty: Some(prim(name)),
            ..Modify::default()
        }
        .into()
    };
    let retyped = |run: &Plugins| -> Vec<(String, u32)> {
        run.declarations()
            .facts()
            .iter()
            .map(|fact| match &fact.fact {
                ClassFact::RetypedField { field_slot } => (fact.extension.to_string(), *field_slot),
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let (one, two) = (String::from("one"), String::from("two"));
    for (what, outputs, expected) in [
        (
            "another type",
            vec![facts([to(0, "long")])],
            vec![(&one, 0)],
        ),
        ("its own type", vec![facts([to(0, "int")])], vec![]),
        (
            "two fields",
            vec![facts([to(1, "long"), to(0, "long")])],
            vec![(&one, 1), (&one, 0)],
        ),
        (
            "one field twice",
            vec![facts([to(0, "long"), to(0, "char")])],
            vec![(&one, 0)],
        ),
        (
            "there and back in one output",
            vec![facts([to(0, "long"), to(0, "int")])],
            vec![],
        ),
        (
            "by two plugins",
            vec![facts([to(0, "long")]), facts([to(0, "char")])],
            vec![(&two, 0)],
        ),
        (
            "another field by the second",
            vec![facts([to(0, "long")]), facts([to(1, "char")])],
            vec![(&one, 0), (&two, 1)],
        ),
        (
            "undone by the second",
            vec![facts([to(0, "long")]), facts([to(0, "int")])],
            vec![],
        ),
    ] {
        let run = plugins(source, outputs);
        let expected: Vec<_> = expected
            .into_iter()
            .map(|(id, slot)| (id.clone(), slot))
            .collect();
        assert_eq!(retyped(&run), expected, "{what}");
    }
}

#[test]
fn each_fact_keeps_its_class_and_types() {
    let source = "class Outer { @p.Gen class C { int f; void m() {} C() {} } }";
    let list = || vec![ty("A"), generic("B", &[ty("T")])];
    let run = plugins(
        source,
        [facts([
            Fact::SneakyThrows {
                slot: 1,
                types: vec![ty("E")],
            },
            Fact::SneakyThrows {
                slot: 2,
                types: Vec::new(),
            },
            Fact::ExtensionMethods {
                types: list(),
                suppress_base_methods: true,
            },
            Fact::ReportUses {
                name: "q.Old".into(),
                message: "old".into(),
                error: true,
            },
            Fact::Delegate {
                field: "f".into(),
                types: list(),
                excludes: vec![ty("X")],
            },
        ])],
    );
    assert_eq!(run.failures(), [""; 0]);
    let texts = |types: &[vlie_item_tree::TypeRef]| -> String {
        let texts: Vec<_> = types.iter().map(type_text).collect();
        texts.join(", ")
    };
    let declarations = run.declarations();
    let class = ItemLoc::top_level(0).nested(0);
    let shown: Vec<_> = declarations
        .facts_of(&class)
        .map(|fact| match fact {
            ClassFact::SneakyThrows { slot, types } => format!("{slot} throws [{}]", texts(types)),
            ClassFact::ExtensionMethods {
                types,
                suppress_base_methods,
            } => format!("extends with [{}], {suppress_base_methods}", texts(types)),
            ClassFact::ReportUses {
                name,
                message,
                error,
            } => format!("{name}: {message}, {error}"),
            ClassFact::Delegate {
                field_slot,
                types,
                excludes,
            } => format!(
                "{field_slot} as [{}] less [{}]",
                texts(types),
                texts(excludes)
            ),
            ClassFact::RetypedField { field_slot } => format!("{field_slot} retyped"),
        })
        .collect();
    assert_eq!(
        shown,
        [
            "1 throws [E]",
            "2 throws []",
            "extends with [A, B<T>], true",
            "q.Old: old, true",
            "0 as [A, B<T>] less [X]",
        ]
    );
    assert_eq!(declarations.facts_of(&ItemLoc::top_level(0)).count(), 0);
    assert!(
        declarations
            .facts()
            .iter()
            .all(|fact| fact.class_id == run.class("Outer.C").ast_id && fact.extension == "one")
    );
}

#[test]
fn a_fact_about_the_wrong_member_or_type_fails() {
    let bad = || vec![prim("x")];
    let sneaky = |slot, types| Fact::SneakyThrows { slot, types };
    let delegate = |field: &str, types, excludes| Fact::Delegate {
        field: field.into(),
        types,
        excludes,
    };
    let no_body = |slot| {
        format!(
            "sneaky_throws names slot {slot}, which no method or constructor of the class holds"
        )
    };
    let no_type = String::from("`x` names no primitive type");
    for (what, fact, message) in [
        ("a field throws", sneaky(0, Vec::new()), no_body(0)),
        ("nothing throws", sneaky(9, Vec::new()), no_body(9)),
        ("a thrown type", sneaky(1, bad()), no_type.clone()),
        (
            "an extension's type",
            Fact::ExtensionMethods {
                types: bad(),
                suppress_base_methods: false,
            },
            no_type.clone(),
        ),
        (
            "a method delegates",
            delegate("m", Vec::new(), Vec::new()),
            "delegate names `m`, which is no field of the class".into(),
        ),
        (
            "a delegate's type",
            delegate("f", bad(), Vec::new()),
            no_type.clone(),
        ),
        (
            "a delegate's exclusion",
            delegate("f", Vec::new(), bad()),
            no_type.clone(),
        ),
        (
            "a field's new type",
            Modify {
                slot: Some(0),
                ty: Some(prim("x")),
                ..Modify::default()
            }
            .into(),
            no_type,
        ),
    ] {
        let run = plugins("@p.Gen class C { int f; void m() {} }", [facts([fact])]);
        assert_eq!(run.failures(), [format!("one: {message}")], "{what}");
    }
}

/// A report stands at the member at its slot, the field or record component
/// that caused it, or the class, and at the annotation it names there.
#[test]
fn a_report_stands_where_it_names() {
    let source = concat!(
        "@p.Gen class C {\n",
        "    @q.A @q.B int f;\n",
        "    @q.B void m() {}\n",
        "    @q.B C() {}\n",
        "    @q.B class N {}\n",
        "}\n",
    );
    for (slot, cause, annotation, expected) in [
        (None, None, None, (None, None)),
        (None, None, Some("p.Gen"), (None, Some(0))),
        (Some(0), None, None, (Some(0), None)),
        (Some(0), None, Some("q.B"), (Some(0), Some(1))),
        (Some(1), None, Some("q.B"), (Some(1), Some(0))),
        (Some(2), None, Some("q.B"), (Some(2), Some(0))),
        (Some(3), None, Some("q.B"), (Some(3), Some(0))),
        (None, Some("f"), None, (Some(0), None)),
        (None, Some("f"), Some("q.A"), (Some(0), Some(0))),
    ] {
        let run = plugins(source, [facts([report("r", slot, cause, annotation)])]);
        assert_eq!(run.failures(), [""; 0]);
        let (member, index) = expected;
        let at = member.map_or(run.class("C").ast_id, |slot| member_id(&run, "C", slot));
        let [found] = run.declarations().reports() else {
            panic!("one report");
        };
        assert_eq!(
            (found.at, found.component, found.annotation),
            (at, None, index),
            "slot {slot:?}, cause {cause:?}, annotation {annotation:?}"
        );
        assert_eq!(
            (
                found.extension.as_str(),
                found.message.as_str(),
                found.error
            ),
            ("one", "r", false)
        );
    }
}

/// A component has no declaration of its own, and its annotations aren't its
/// record's, so a report at it says which component it is.
#[test]
fn a_report_at_a_record_component_names_the_component() {
    let source = "@p.Gen record C(@q.A int x, @q.A @q.B int y) {}";
    for (cause, annotation, component, index) in [
        ("x", None, 0, None),
        ("y", None, 1, None),
        ("y", Some("q.B"), 1, Some(1)),
        ("x", Some("q.A"), 0, Some(0)),
    ] {
        let run = plugins(
            source,
            [facts([report("r", None, Some(cause), annotation)])],
        );
        assert_eq!(run.failures(), [""; 0]);
        let found = &run.declarations().reports()[0];
        assert_eq!(
            (found.at, found.component, found.annotation),
            (run.class("C").ast_id, Some(component), index),
            "{cause} at {annotation:?}"
        );
    }
    let run = plugins(
        source,
        [facts([report("r", None, Some("x"), Some("p.Gen"))])],
    );
    assert_eq!(
        run.failures(),
        ["one: report names annotation `p.Gen`, which the declaration doesn't carry"]
    );
}

#[test]
fn a_report_that_names_no_declaration_or_annotation_fails() {
    let source = "@p.Gen class C { int f; @q.A void m() {} {} }";
    let slot = |at| format!("report names slot {at}, which no member of the class holds");
    let missing =
        |name| format!("report names annotation `{name}`, which the declaration doesn't carry");
    for (at, cause, annotation, message) in [
        (Some(2), None, None, slot(2)),
        (Some(3), None, None, slot(3)),
        (
            Some(0),
            Some("f"),
            None,
            "a report names both a cause and a slot".into(),
        ),
        (
            None,
            Some("m"),
            None,
            "cause `m` names no field of the class".into(),
        ),
        (Some(0), None, Some("q.A"), missing("q.A")),
        (None, None, Some("q.A"), missing("q.A")),
        // An annotation is named by what it means and not as it is written.
        (Some(1), None, Some("A"), missing("A")),
    ] {
        let run = plugins(source, [facts([report("r", at, cause, annotation)])]);
        assert_eq!(
            run.failures(),
            [format!("one: {message}")],
            "slot {at:?}, cause {cause:?}, annotation {annotation:?}"
        );
    }
    let error = Fact::Report {
        message: "broken".into(),
        cause: None,
        error: true,
        slot: None,
        annotation: None,
    };
    let run = plugins(source, [facts([error])]);
    assert!(run.declarations().reports()[0].error);
}

/// A constructor that says which fields it assigns is checked as if it had a
/// body that does.
#[test]
fn a_constructor_assigns_only_fields_of_the_class() {
    let source = "@p.Gen class C { final int a; @q.Mark int b; void m() {} }";
    let made = |assigns: Option<&[&str]>, origin: Option<&str>, cause: Option<&str>| {
        Member::Constructor(api::ConstructorOut {
            assigns: assigns.map(|names| names.iter().map(|&name| name.into()).collect()),
            origin: origin.map(Into::into),
            cause: cause.map(Into::into),
            ..constructor(&[])
        })
    };
    for (what, member, expected) in [
        ("nothing said", made(None, None, None), Ok(None)),
        (
            "no field",
            made(Some(&[]), None, None),
            Ok(Some((vec![], None))),
        ),
        (
            "two fields from the class's annotation",
            made(Some(&["b", "a"]), Some("p.Gen"), None),
            Ok(Some((vec!["b", "a"], Some(0)))),
        ),
        (
            "a field's annotation",
            made(Some(&["a"]), Some("q.Mark"), Some("b")),
            Ok(Some((vec!["a"], Some(0)))),
        ),
        (
            "a method",
            made(Some(&["m"]), None, None),
            Err("a constructor assigns `m`, which is no field of the class"),
        ),
        (
            "another declaration's annotation",
            made(Some(&["a"]), Some("q.Mark"), None),
            Err("a constructor names annotation `q.Mark`, which the declaration doesn't carry"),
        ),
        (
            "an origin alone",
            made(None, Some("p.Gen"), None),
            Err("a constructor names an origin but no assigned fields"),
        ),
    ] {
        let run = plugins(source, [members([member])]);
        match expected {
            Err(message) => assert_eq!(run.failures(), [format!("one: {message}")], "{what}"),
            Ok(init) => {
                assert_eq!(run.failures(), [""; 0], "{what}");
                let found = run.declarations().synthetic_members()[0]
                    .constructor_init
                    .as_ref()
                    .map(|init| {
                        let names = init.assigns.iter().map(|name| name.as_str()).collect();
                        (names, init.origin)
                    });
                assert_eq!(found, init, "{what}");
            }
        }
    }
}

/// A nested constructor's initialization facts follow the constructor's
/// final slot, including when its class merges into a source declaration.
#[test]
fn nested_constructor_initialization_is_validated_and_recorded() {
    let make = |field_name: &str, origin: Option<&str>| {
        Member::Constructor(api::ConstructorOut {
            assigns: Some(vec![field_name.into()]),
            origin: origin.map(Into::into),
            ..constructor(&[])
        })
    };
    let cases = [
        ("@p.Gen class C {}", "added", Some("p.Gen"), true),
        (
            "@p.Gen class C { class N { int own; } }",
            "own",
            Some("p.Gen"),
            true,
        ),
        ("@p.Gen class C {}", "missing", None, false),
        ("@p.Gen class C { int outer; }", "outer", None, false),
        ("@p.Gen class C {}", "added", Some("q.Other"), false),
    ];
    for (source, assigned, origin, valid) in cases {
        let run = plugins(
            source,
            [members([
                same_named("beside", &[]),
                Member::NestedClass(nested(
                    "N",
                    vec![
                        Member::Field(field("added", prim("int"))),
                        make(assigned, origin),
                    ],
                )),
            ])],
        );
        let declarations = run.declarations();
        if valid {
            assert!(run.failures().is_empty());
            let init = declarations
                .synthetic_members()
                .iter()
                .find_map(|m| m.constructor_init.as_ref())
                .unwrap();
            assert_eq!(init.assigns.as_ref(), [assigned]);
            assert_eq!(init.origin, Some(0));
        } else {
            assert_eq!(run.failures().len(), 1);
            assert!(declarations.synthetic_members().is_empty());
        }
    }
}
