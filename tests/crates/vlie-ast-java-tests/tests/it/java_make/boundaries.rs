// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn postfix_increment_and_decrement_need_grouping_before_selectors() {
    for source in ["a++", "a--"] {
        for suffix in [".field", "[0]", "::method"] {
            operand_round_trip(source, ExpressionContext::Postfix, true, "", suffix);
        }
    }
}

#[test]
fn qualified_and_generic_type_segments_validate_in_their_own_slots() {
    let single = qualified_name(&id("value"), &[]);
    round_trip(&single, "class C{Object x=", ";}");
    let ordinary =
        |text| Identifier::new(text, JavaVersion::LATEST, NameContext::Ordinary).unwrap();
    let first = TypeSegment {
        name: &ordinary("var"),
        arguments: &[],
    };
    assert!(matches!(
        class_type(
            first,
            &[TypeSegment {
                name: &id("Foo"),
                arguments: &[]
            }]
        ),
        Err(InvalidIdentifier)
    ));
    let argument = class("String");
    let args = [argument];
    let first = TypeSegment {
        name: &id("Outer"),
        arguments: &args,
    };
    let bad = ordinary("record");
    assert!(matches!(
        class_type(
            first,
            &[
                TypeSegment {
                    name: &bad,
                    arguments: &[]
                },
                TypeSegment {
                    name: &id("Inner"),
                    arguments: &[]
                }
            ]
        ),
        Err(InvalidIdentifier)
    ));
    let good = class_type(
        first,
        &[TypeSegment {
            name: &id("Inner"),
            arguments: &[],
        }],
    )
    .unwrap();
    round_trip(&good, "class C{", " field;}");
}

#[test]
fn generic_constructor_validates_its_name_and_preserves_bounds() {
    let type_params = [type_parameter(&id("T"), &[class("Number")]).unwrap()];
    let body = block(&[]);
    let restricted = Identifier::new("record", JavaVersion::LATEST, NameContext::Ordinary).unwrap();
    let name = id("C");
    let fields = Constructor {
        modifiers: &[Modifier::Public],
        type_parameters: &type_params,
        name: &name,
        parameters: &[],
        throws: &[],
        body: &body,
    };
    let built = constructor(&fields).unwrap();
    round_trip(&built, "class C{", "}");
    assert!(matches!(
        constructor(&Constructor {
            name: &restricted,
            ..fields
        }),
        Err(InvalidIdentifier)
    ));
    let iface = interface(&[Modifier::Public], &id("I"), &[]).unwrap();
    round_trip(&iface, "", "");
}

#[test]
fn expression_contexts_preserve_non_infix_and_block_lambda_boundaries() {
    let operand = expr("a+b");
    for context in [
        ExpressionContext::InfixLeft(SyntaxKind::IDENT),
        ExpressionContext::InfixRight(SyntaxKind::IDENT),
    ] {
        assert_eq!(
            parenthesize_if_needed(&operand, context).syntax(),
            operand.syntax()
        );
    }
    for (source, operator, prefix) in [
        ("+a", SyntaxKind::PLUS_PLUS, "++"),
        ("-a", SyntaxKind::MINUS_MINUS, "--"),
    ] {
        operand_round_trip(
            source,
            ExpressionContext::Prefix(operator),
            true,
            prefix,
            "",
        );
    }
    let operand = expr("(F)x->{return x;}");
    assert_eq!(
        parenthesize_if_needed(&operand, ExpressionContext::InfixLeft(SyntaxKind::PLUS)).syntax(),
        operand.syntax()
    );
    let operand = expr("\n  a + b");
    assert!(operand.syntax().text().to_string().starts_with("\n  "));
    let grouped = parenthesized(&operand);
    assert_eq!(grouped.syntax().text().to_string(), "(a + b)");
    round_trip(&grouped, "class C{Object x=", ";}");
}

#[test]
fn mixed_infix_precedences_preserve_both_operand_slots() {
    use SyntaxKind::*;
    // Java precedence, weakest first. Operators in a row have equal power.
    let rows: &[&[(SyntaxKind, &str)]] = &[
        &[(PIPE_PIPE, "||")],
        &[(AMP_AMP, "&&")],
        &[(PIPE, "|")],
        &[(CARET, "^")],
        &[(AMP, "&")],
        &[(EQ_EQ, "=="), (BANG_EQ, "!=")],
        &[(LT, "<"), (GT, ">")],
        &[(LT_LT, "<<"), (GT_GT, ">>")],
        &[(PLUS, "+"), (MINUS, "-")],
        &[(STAR, "*"), (SLASH, "/"), (PERCENT, "%")],
    ];
    for (inner_power, inner_group) in rows.iter().enumerate() {
        for (_, inner) in *inner_group {
            let operand = format!("a{inner}b");
            for (outer_power, outer_group) in rows.iter().enumerate() {
                for (outer_kind, outer) in *outer_group {
                    operand_round_trip(
                        &operand,
                        ExpressionContext::InfixLeft(*outer_kind),
                        inner_power < outer_power,
                        "",
                        &format!("{outer}c"),
                    );
                    operand_round_trip(
                        &operand,
                        ExpressionContext::InfixRight(*outer_kind),
                        inner_power <= outer_power,
                        &format!("c{outer}"),
                        "",
                    );
                }
            }
        }
    }
}
