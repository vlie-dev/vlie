// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::TargetVersions;
use vlie_diagnostics::DiagnosticKind;
use vlie_parser_java::parse_java_raw;
use vlie_syntax::parser::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::recovery::{assert_owner, assert_owner_at, owner_diagnostics};

fn assert_single_recovery_diagnostic(
    root: &SyntaxNode,
    owner: &str,
    kind: DiagnosticKind,
    range: rowan::TextRange,
    reported_at: rowan::TextSize,
) {
    let diagnostics = owner_diagnostics(root, owner, TargetVersions::default());
    let source = root.text().to_string();
    assert_eq!(diagnostics.len(), 1, "{owner}: {source:?}: {diagnostics:?}");
    assert_eq!(diagnostics[0].kind, kind, "{owner}: {source:?}");
    assert_eq!(diagnostics[0].range, range, "{owner}: {source:?}");
    assert_eq!(
        diagnostics[0].reported_at(),
        reported_at,
        "{owner}: {source:?}"
    );
}

fn recovery_range(source: &str, spelling: &str) -> rowan::TextRange {
    let start = rowan::TextSize::try_from(source.find(spelling).unwrap()).unwrap();
    rowan::TextRange::at(start, rowan::TextSize::of(spelling))
}

#[test]
fn a_detached_class_uses_top_level_modifier_permissions() {
    for (modifier, forbidden) in [
        ("private", true),
        ("protected", true),
        ("static", true),
        ("public", false),
        ("final", false),
    ] {
        let source = format!("class Outer {{ {modifier} class Inner {{}} }}");
        let parsed = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        assert_owner(&parsed, "ModifierList", &[]);

        let member = parsed
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::CLASS_DECL)
            .find(|node| {
                node.parent()
                    .is_some_and(|parent| parent.kind() == SyntaxKind::CLASS_BODY)
            })
            .unwrap();
        let detached = SyntaxNode::new_root(member.green().to_owned());
        let text = detached.text().to_string();
        if forbidden {
            assert_single_recovery_diagnostic(
                &detached,
                "ModifierList",
                DiagnosticKind::JModifierNotAllowed,
                recovery_range(&text, modifier),
                recovery_range(&text, "class").start(),
            );
        } else {
            assert_owner(&detached, "ModifierList", &[]);
        }
    }
}

#[test]
fn a_recovered_class_body_inherits_enum_constructor_permissions() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for modifier in ["public", "protected", "private"] {
        let source = format!("class C {{ {modifier} C() {{}} }}");
        let parsed = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let class_body = parsed
            .descendants()
            .find(|node| node.kind() == SyntaxKind::CLASS_BODY)
            .unwrap();
        for owner in [
            SyntaxKind::ENUM_DECL,
            SyntaxKind::ENUM_BODY,
            SyntaxKind::CLASS_DECL,
        ] {
            let root = SyntaxNode::new_root(rowan::GreenNode::new(
                raw(owner),
                [rowan::NodeOrToken::Node(class_body.green().to_owned())],
            ));
            if owner != SyntaxKind::CLASS_DECL && modifier != "private" {
                let text = root.text().to_string();
                assert_single_recovery_diagnostic(
                    &root,
                    "ModifierList",
                    DiagnosticKind::JModifierNotAllowed,
                    recovery_range(&text, modifier),
                    recovery_range(&text, "C").start(),
                );
            } else {
                assert_owner(&root, "ModifierList", &[]);
            }
        }
    }
}

fn without_direct_name(node: &SyntaxNode) -> rowan::GreenNode {
    let children: Vec<_> = node
        .children_with_tokens()
        .filter(|element| element.kind() != SyntaxKind::NAME)
        .map(|element| match element {
            rowan::NodeOrToken::Node(node) => rowan::NodeOrToken::Node(node.green().to_owned()),
            rowan::NodeOrToken::Token(token) => rowan::NodeOrToken::Token(token.green().to_owned()),
        })
        .collect();
    rowan::GreenNode::new(node.green().kind(), children)
}

#[test]
fn an_illegal_catch_modifier_without_a_parameter_name_reports_at_the_modifier() {
    for modifier in ["public", "static", "final"] {
        let source =
            format!("class C {{ void m() {{ try {{}} catch ({modifier} Exception e) {{}} }} }}");
        let parsed = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let catch = parsed
            .descendants()
            .find(|node| node.kind() == SyntaxKind::CATCH_CLAUSE)
            .unwrap();
        let complete = SyntaxNode::new_root(catch.green().to_owned());
        let recovered = SyntaxNode::new_root(without_direct_name(&catch));
        for (root, named) in [(&complete, true), (&recovered, false)] {
            let text = root.text().to_string();
            if modifier == "final" {
                assert_owner(root, "CatchParameterWithIllegalModifier", &[]);
            } else {
                let range = recovery_range(&text, modifier);
                let reported_at = if named {
                    recovery_range(&text, "e)").start()
                } else {
                    range.start()
                };
                assert_single_recovery_diagnostic(
                    root,
                    "CatchParameterWithIllegalModifier",
                    DiagnosticKind::JCatchParameterWithIllegalModifier,
                    range,
                    reported_at,
                );
            }
        }
    }
}

#[test]
fn interface_field_without_its_separator_does_not_invent_an_equals_error() {
    for declaration in ["interface", "@interface"] {
        for (field, delimiter) in [
            ("int x }", None),
            ("int x", None),
            ("int x; }", Some(";")),
            ("int x, y = 1; }", Some(",")),
            ("int x = 1; }", None),
        ] {
            let source = format!("{declaration} A {{ {field}");
            let root =
                SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
            assert!(
                root.descendants()
                    .any(|node| node.kind() == SyntaxKind::DECLARATOR),
                "{source}"
            );
            match delimiter {
                Some(delimiter) => {
                    let range = recovery_range(&source, delimiter);
                    assert_single_recovery_diagnostic(
                        &root,
                        "JavaTypeMemberCheck",
                        DiagnosticKind::JExpectedEq,
                        range,
                        range.start(),
                    );
                }
                None => assert_owner(&root, "JavaTypeMemberCheck", &[]),
            }
        }
    }
}

#[test]
fn a_record_field_without_a_name_reports_its_declaration_range() {
    for (modifier, semicolon, forbidden) in
        [("", ";", true), ("static ", ";", false), ("", "", false)]
    {
        let source = format!("record R(int x) {{ {modifier}int n{semicolon} }}");
        let root = SyntaxNode::new_root(parse_java_raw(&source, ParseMode::Full).green().clone());
        let field = root
            .descendants()
            .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
            .unwrap();
        let variable = field
            .children()
            .find(|node| node.kind() == SyntaxKind::DECLARATOR)
            .unwrap();
        let name = variable
            .children()
            .find(|node| node.kind() == SyntaxKind::NAME)
            .unwrap();
        if forbidden {
            assert_single_recovery_diagnostic(
                &root,
                "JavaTypeMemberCheck",
                DiagnosticKind::RecordInstanceField,
                name.text_range(),
                name.text_range().start(),
            );
        } else {
            assert_owner(&root, "JavaTypeMemberCheck", &[]);
        }
        let recovered = SyntaxNode::new_root(variable.replace_with(without_direct_name(&variable)));
        let field = recovered
            .descendants()
            .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
            .unwrap();
        assert!(
            !field
                .descendants()
                .any(|node| node.kind() == SyntaxKind::NAME),
            "{source}"
        );
        if forbidden {
            assert_single_recovery_diagnostic(
                &recovered,
                "JavaTypeMemberCheck",
                DiagnosticKind::RecordInstanceField,
                field.text_range(),
                field.text_range().start(),
            );
        } else {
            assert_owner(&recovered, "JavaTypeMemberCheck", &[]);
        }
    }
}

#[test]
fn static_member_class_without_keyword_reports_modifier_at_its_own_start() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    for has_keyword in [false, true] {
        // A missing class keyword cannot occur in a normal parsed class.
        // The public CST should still retain the static modifier diagnostic.
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::CLASS_DECL));
        builder.start_node(raw(SyntaxKind::CLASS_BODY));
        builder.start_node(raw(SyntaxKind::CLASS_DECL));
        builder.start_node(raw(SyntaxKind::CLASS_BODY));
        builder.start_node(raw(SyntaxKind::CLASS_DECL));
        builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
        builder.token(raw(SyntaxKind::STATIC_KW), "static");
        builder.finish_node();
        builder.token(raw(SyntaxKind::WHITESPACE), " ");
        if has_keyword {
            builder.token(raw(SyntaxKind::CLASS_KW), "class");
            builder.token(raw(SyntaxKind::WHITESPACE), " ");
        }
        builder.start_node(raw(SyntaxKind::NAME));
        builder.token(raw(SyntaxKind::IDENT), "Member");
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let source = root.text().to_string();
        let target = TargetVersions {
            java: vlie_core::JavaVersion(15),
            ..Default::default()
        };
        let diagnostics = owner_diagnostics(&root, "JFeatureGateCheck", target);
        assert_eq!(diagnostics.len(), 1, "{source}: {diagnostics:?}");
        let diagnostic = &diagnostics[0];
        assert_eq!(
            diagnostic.kind,
            DiagnosticKind::JModifierNotAllowed,
            "{source}"
        );
        assert_eq!(&source[diagnostic.range], "static", "{source}");
        let expected = if has_keyword {
            source.find("class").unwrap()
        } else {
            source.find("static").unwrap()
        };
        assert_eq!(usize::from(diagnostic.reported_at()), expected, "{source}");
        assert_owner_at(
            &root,
            "JFeatureGateCheck",
            TargetVersions {
                java: vlie_core::JavaVersion(16),
                ..target
            },
            &[],
        );
    }
}

#[test]
fn detached_class_body_has_no_inner_class_or_interface_owner() {
    for (source, fragment, release, kind, expected) in [
        (
            "class A { class Inner { static int value; } }",
            "{ static int value; }",
            15,
            DiagnosticKind::JFeatureBelowMinVersion,
            " value",
        ),
        (
            "interface A { private void method() {} }",
            "{ private void method() {} }",
            8,
            DiagnosticKind::JFeatureBelowMinVersion,
            "private void method",
        ),
    ] {
        let target = TargetVersions {
            java: vlie_core::JavaVersion(release),
            ..Default::default()
        };
        let parsed = SyntaxNode::new_root(parse_java_raw(source, ParseMode::Full).green().clone());
        assert_owner_at(&parsed, "JFeatureGateCheck", target, &[(kind, expected)]);
        let body = parsed
            .descendants()
            .find(|node| {
                node.kind() == SyntaxKind::CLASS_BODY && node.text().to_string().trim() == fragment
            })
            .expect("a parsed class body");
        let detached = SyntaxNode::new_root(body.green().to_owned());
        assert_owner_at(&detached, "JFeatureGateCheck", target, &[]);
    }
}

#[test]
fn sealing_version_gate_requires_a_class_or_interface_and_complete_modifier() {
    let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
    let sealed: &[(SyntaxKind, &str)] = &[(SyntaxKind::IDENT, "sealed")];
    let non_sealed: &[(SyntaxKind, &str)] = &[
        (SyntaxKind::IDENT, "non"),
        (SyntaxKind::MINUS, "-"),
        (SyntaxKind::IDENT, "sealed"),
    ];
    let non_dash: &[(SyntaxKind, &str)] = &[(SyntaxKind::IDENT, "non"), (SyntaxKind::MINUS, "-")];
    let non_other: &[(SyntaxKind, &str)] = &[
        (SyntaxKind::IDENT, "non"),
        (SyntaxKind::MINUS, "-"),
        (SyntaxKind::IDENT, "other"),
    ];
    let target = TargetVersions {
        java: vlie_core::JavaVersion(16),
        ..Default::default()
    };
    for (owner, tokens, expected) in [
        (Some(SyntaxKind::CLASS_DECL), sealed, Some("sealed")),
        (
            Some(SyntaxKind::INTERFACE_DECL),
            non_sealed,
            Some("non-sealed"),
        ),
        (Some(SyntaxKind::FIELD_DECL), sealed, None),
        (Some(SyntaxKind::METHOD_DECL), non_sealed, None),
        (None, sealed, None),
        (Some(SyntaxKind::CLASS_DECL), non_dash, None),
        (Some(SyntaxKind::CLASS_DECL), non_other, None),
    ] {
        let mut builder = rowan::GreenNodeBuilder::new();
        if let Some(owner) = owner {
            builder.start_node(raw(owner));
        }
        builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
        for &(kind, spelling) in tokens {
            builder.token(raw(kind), spelling);
        }
        builder.finish_node();
        if owner.is_some() {
            builder.finish_node();
        }
        let root = SyntaxNode::new_root(builder.finish());
        let expected = expected.map(|text| (DiagnosticKind::JSealedClassBelowMinVersion, text));
        assert_owner_at(
            &root,
            "JSealedClassVersionCheck",
            target,
            expected.as_slice(),
        );
        assert_owner_at(
            &root,
            "JSealedClassVersionCheck",
            TargetVersions {
                java: vlie_core::JavaVersion(17),
                ..target
            },
            &[],
        );
    }
}

#[test]
fn nameless_deprecated_declarations_do_not_invent_diagnostic_anchors() {
    for (source, kind, expected) in [
        (
            "class A { /** @deprecated */ int x, y; }",
            SyntaxKind::DECLARATOR,
            &[(DiagnosticKind::JMissingDeprecatedAnnotation, "y")][..],
        ),
        (
            "class A { /** @deprecated */ void m() {} }",
            SyntaxKind::METHOD_DECL,
            &[][..],
        ),
    ] {
        let root = parse_java_raw(source, ParseMode::Full).cst();
        let declaration = root.descendants().find(|node| node.kind() == kind).unwrap();
        let owner = "JavaMissingDeprecatedAnnotation";
        let diagnostics = owner_diagnostics(&root, owner, TargetVersions::default());
        assert_eq!(diagnostics.len(), expected.len() + 1, "{source}");
        let repaired =
            SyntaxNode::new_root(declaration.replace_with(without_direct_name(&declaration)));
        assert_owner(&repaired, owner, expected);
    }
}
