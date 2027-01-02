// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use anyhow::Result;
    use ungrammar::Grammar;
    use vlie_xtask_verify::codegen::emit::Ast;
    use vlie_xtask_verify::codegen::tokens::{Kinds, Language};

    const KINDS: &str = "    IDENT = 0x0001,\n    A = 0x0002,\n    B = 0x0003,\n    C = 0x0004,\n";

    fn plan(source: &str) -> Result<Ast> {
        plan_with(KINDS, source)
    }

    fn plan_with(kinds: &str, source: &str) -> Result<Ast> {
        let grammar: Grammar = source.parse().expect("a valid grammar");
        Ast::plan(&grammar, &Kinds::parse(kinds), Language::Java)
    }

    #[test]
    fn a_node_without_a_kind_groups_nodes_only() {
        let ast = plan("A = 'ident'\nB = 'ident'\nEither = A | B\n").expect("a plan");
        assert_eq!(ast.nodes.len(), 2);
        assert_eq!(ast.groups[0].variants, ["A", "B"]);
        for source in ["Missing = 'ident'\n", "A = 'ident'\nMixed = A | 'ident'\n"] {
            assert!(plan(source).is_err(), "{source}");
        }
    }

    #[test]
    fn the_most_common_signature_of_a_method_gets_its_trait() {
        let ast = plan("A = 'ident'\nB = x:A\nC = x:A\n").expect("a plan");
        let traits: Vec<_> = ast.traits.values().collect();
        assert_eq!(traits, ["HasX"]);
        assert!(ast.module("a.ungram").contains("impl HasX for C {}"));
    }

    #[test]
    fn every_public_method_has_a_documentation() {
        let source = "A = 'ident'\nB = x:A 'ident' y:A* 'ident'\nC = x:A y:B* A\n\
            D = x:A\n";
        let module = plan_with(&format!("{KINDS}    D = 0x0005,\n"), source)
            .expect("a plan")
            .module("a.ungram");
        let lines: Vec<&str> = module.lines().map(str::trim).collect();
        let methods: Vec<usize> = (0..lines.len())
            .filter(|&at| {
                lines[at].starts_with("pub fn ")
                    || (lines[at].starts_with("fn ") && lines[at].contains("(&self) -> Option<A>"))
            })
            .collect();
        assert!(methods.len() > 5, "{module}");
        for at in methods {
            assert!(lines[at - 1].starts_with("///"), "{}", lines[at]);
        }
    }

    #[test]
    fn a_fault_names_its_rule() {
        let error = plan("A = 'ident'\nB = x:A? y:A\n")
            .err()
            .expect("ambiguous");
        assert_eq!(error.to_string(), "in the rule of `B`");
    }
}

#[test]
fn table_uses_the_same_grammar_slots_and_token_methods_as_ast() {
    use ungrammar::Grammar;
    use vlie_xtask_verify::codegen::emit::Ast;
    use vlie_xtask_verify::codegen::tokens::{Kinds, Language};

    let grammar: Grammar = "A = 'ident'\nB = x:A item:C* 'ident'\nC = 'ident'\n"
        .parse()
        .unwrap();
    let kinds =
        Kinds::parse("    IDENT = 0x0001,\n    A = 0x0002,\n    B = 0x0003,\n    C = 0x0004,\n");
    for (language, module) in [(Language::Java, "java"), (Language::Kotlin, "kotlin")] {
        let plan = Ast::plan(&grammar, &kinds, language).unwrap();
        let sources = plan.sources("grammar.ungram", module);
        assert!(sources.ast.contains("fn ident_token("), "{module}");
        assert!(
            sources
                .table
                .contains(&format!("use vlie_ast_{module}::*;")),
            "{module}"
        );
        assert!(sources.table.contains("use vlie_syntax::parser::AstNode;"));
        assert!(sources.table.contains("name: \"A\""));
        assert!(sources.table.contains("name: \"B\""));
        assert!(sources.table.contains("B::cast(n.clone()).map(|n| n.x())"));
        assert!(
            sources
                .table
                .contains("all(B::cast(n.clone()).map(|n| n.items()))")
        );
        assert!(sources.table.contains("A::cast(n.clone())?.ident_token()"));
    }
}

#[test]
fn a_cycle_of_syntax_groupings_is_rejected_but_a_shared_alternative_is_valid() {
    use ungrammar::Grammar;
    use vlie_xtask_verify::codegen::emit::Ast;
    use vlie_xtask_verify::codegen::tokens::{Kinds, Language};

    let kinds = Kinds::parse("    IDENT = 0x0001,\n    A = 0x0002,\n    B = 0x0003,\n");
    let cyclic: Grammar = "A = 'ident'\nLeft = Right | A\nRight = Left | A\n"
        .parse()
        .unwrap();
    let error = Ast::plan(&cyclic, &kinds, Language::Java).err().unwrap();
    assert!(error.to_string().contains("cyclic syntax grouping"));
    let diamond: Grammar =
        "A = 'ident'\nB = 'ident'\nLeft = A | B\nRight = A | B\nBoth = Left | Right\n"
            .parse()
            .unwrap();
    let ast = Ast::plan(&diamond, &kinds, Language::Java).unwrap();
    let source = ast.module("grammar.ungram");
    let both = source.split_once("impl AstNode for Both").unwrap().1;
    assert!(both.contains("matches!(kind, SyntaxKind::A | SyntaxKind::B)"));
}
