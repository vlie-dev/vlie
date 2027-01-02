// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ast_kotlin::make::*;
use vlie_ast_kotlin::*;
use vlie_syntax::parser::{AstNode, ParseMode};
use vlie_syntax_kind::SyntaxKind;

fn round_trip(node: &impl AstNode, before: &str, after: &str, expected: &str) {
    let syntax = node.syntax();
    let printed = syntax.text().to_string();
    assert_eq!(printed, expected);
    let source = format!("{before}{printed}{after}");
    for parse in [parse_kotlin, parse_kotlin_script] {
        let parsed = parse(&source, ParseMode::Full);
        assert!(
            parsed.errors().is_empty(),
            "{source}: {:?}",
            parsed.errors()
        );
        let root = parsed.tree();
        assert!(
            root.syntax()
                .descendants()
                .all(|n| n.kind() != SyntaxKind::ERROR)
        );
        let reparsed = root
            .syntax()
            .descendants()
            .find(|candidate| {
                candidate.kind() == syntax.kind()
                    && usize::from(candidate.text_range().start()) == before.len()
                    && usize::from(candidate.text_range().len()) == printed.len()
            })
            .unwrap_or_else(|| panic!("missing {:?} in {:#?}", syntax.kind(), root.syntax()));
        assert_eq!(
            syntax.green(),
            reparsed.green(),
            "{source}\nbuilt: {syntax:#?}\nparsed: {reparsed:#?}"
        );
    }
}

fn id(text: &str) -> Identifier {
    text.parse().expect("valid identifier in test input")
}

fn expr(text: &str) -> KtExpr {
    let parse = parse_kotlin(&format!("val x={text}"), ParseMode::Full);
    assert!(parse.errors().is_empty(), "{text}: {:?}", parse.errors());
    parse
        .tree()
        .syntax()
        .descendants()
        .find_map(KtExpr::cast)
        .expect("test source contains the requested node")
}

fn simple(text: &str) -> KtType {
    KtType::KtUserType(simple_type(&id(text)))
}

#[test]
fn names_quote_hard_keywords_and_keep_soft_keywords() {
    for (input, spelling) in [
        ("when", "`when`"),
        ("total cost", "`total cost`"),
        ("cost$", "`cost$`"),
        ("2nd", "`2nd`"),
        ("Δ2", "Δ2"),
        ("open", "open"),
        ("__", "`__`"),
    ] {
        let ident = id(input);
        round_trip(&name(&ident), "fun f(", ": Int) {}", spelling);
        round_trip(&name_ref(&ident), "val x=", "", spelling);
        round_trip(&name_expr(&ident), "val x=", "", spelling);
    }
    for bad in [
        "", "a`b", "a\nb", "a\rb", "a/b", "a.b", "a[b", "a:b", "a<b", "a;b", "a\\b", "a\0b",
    ] {
        assert_eq!(bad.parse::<Identifier>(), Err(InvalidIdentifier), "{bad:?}");
    }
}

#[test]
fn identifier_boundaries_and_empty_declarations() {
    for (spelling, plain) in [
        ("", false),
        ("_", false),
        ("_a", true),
        ("a_", true),
        ("when", false),
        ("é", true),
        ("2", false),
    ] {
        assert_eq!(is_plain_name(spelling), plain, "{spelling}");
    }
    for forbidden in [']', '>', '\\', '\0', ':'] {
        let spelling = format!("a{forbidden}b");
        assert_eq!(spelling.parse::<Identifier>(), Err(InvalidIdentifier));
    }
    round_trip(&block(&[]), "fun f()", "", "{}");
    round_trip(&object(&id("Empty"), &[]), "", "", "object Empty {}");
    round_trip(
        &property(Binding::Val, &id("x"), None, Some(&expr("1"))),
        "",
        "",
        "val x = 1",
    );
}

mod declarations;
mod expressions;
mod types;
