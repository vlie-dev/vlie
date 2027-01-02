// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_analysis_modules::module_graph::sites::dotted_name;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

type Element = rowan::NodeOrToken<rowan::GreenNode, rowan::GreenToken>;

pub(crate) fn token(kind: SyntaxKind, text: &str) -> Element {
    rowan::GreenToken::new(rowan::SyntaxKind(kind as u16), text).into()
}

/// A node of a tree deeper than the parser makes. `GreenNodeBuilder` would
/// hash every level of such a tree again each time its cache grows.
pub(crate) fn node<const N: usize>(kind: SyntaxKind, children: [Element; N]) -> rowan::GreenNode {
    rowan::GreenNode::new(rowan::SyntaxKind(kind as u16), children)
}

/// A chain `a.a. ... .a` of `depth` field accesses over one name, built
/// without the parser, whose own nesting budget would stop far sooner.
fn chain(depth: usize) -> rowan::GreenNode {
    let name = || node(SyntaxKind::NAME_REF, [token(SyntaxKind::IDENT, "a")]);
    let mut chain = node(SyntaxKind::NAME_EXPR, [name().into()]);
    for _ in 0..depth {
        chain = node(
            SyntaxKind::FIELD_ACCESS_EXPR,
            [chain.into(), token(SyntaxKind::DOT, "."), name().into()],
        );
    }
    chain
}

/// REQ-9889: the walk of a dotted name spends no stack per segment, so a
/// chain ten thousand names long, five times the nesting the parser
/// allows, reads on a thread with a 256 KiB stack, a fraction of a
/// default thread's.
#[test]
fn a_deep_dotted_name_reads_without_recursion() {
    const DEPTH: usize = 10_000;
    // Building and dropping a green tree recurse once per level inside
    // `rowan`, so both run on a thread with the stack analysis threads
    // get, and only the walk runs on the small one.
    let analysis = |job: Box<dyn FnOnce() -> Option<rowan::GreenNode> + Send>| {
        std::thread::Builder::new()
            .stack_size(vlie_runtime::depth::stack_size())
            .spawn(job)
            .unwrap()
            .join()
            .unwrap()
    };
    let green = analysis(Box::new(|| Some(chain(DEPTH)))).unwrap();
    let green = std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(move || {
            let root = SyntaxNode::new_root(green.clone());
            let segments = dotted_name(&root).map(|s| s.len());
            drop(root);
            (green, segments)
        })
        .unwrap()
        .join()
        .map(|(green, segments)| {
            assert_eq!(segments, Some(DEPTH + 1));
            green
        })
        .unwrap();
    analysis(Box::new(move || {
        drop(green);
        None
    }));
}

/// A chain with a value primary in it, a call or `this`, is no name.
#[test]
fn a_chain_through_a_value_is_no_dotted_name() {
    let parsed = vlie_parse_queries::parse_java(
        "class C { Object o = this.a.b; Object p = a.b.c; }",
        vlie_parse_queries::ParseMode::Full,
    );
    let names: Vec<Option<Vec<SmolStr>>> = SyntaxNode::new_root(parsed.green().clone())
        .descendants()
        .filter(|n| {
            n.kind() == SyntaxKind::FIELD_ACCESS_EXPR
                && n.parent()
                    .is_some_and(|p| p.kind() != SyntaxKind::FIELD_ACCESS_EXPR)
        })
        .map(|n| dotted_name(&n))
        .collect();
    assert_eq!(
        names,
        [
            None,
            Some(vec![
                SmolStr::new("a"),
                SmolStr::new("b"),
                SmolStr::new("c")
            ])
        ]
    );
}
