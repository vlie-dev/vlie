// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use anyhow::Result;
    use std::collections::BTreeSet;
    use ungrammar::{Grammar, Rule};
    use vlie_xtask_verify::codegen::accessors::{Plan, Planner};
    use vlie_xtask_verify::codegen::naming::node_to_kind;
    use vlie_xtask_verify::codegen::tokens::{Kinds, Language};

    const KINDS: &str = "\
    IDENT = 0x0001,
    /// `(`
    L_PAREN = 0x0200,
    /// `)`
    R_PAREN = 0x0201,
    /// `,`
    COMMA = 0x0209,
    /// `;`
    SEMICOLON = 0x0208,
    /// `+`
    PLUS = 0x0300,
    /// `=`
    EQ = 0x0301,
    /// `if`
    IF_KW = 0x0400,
    /// `else`
    ELSE_KW = 0x0401,
    /// `for`
    FOR_KW = 0x0402,
    /// `static`
    STATIC_KW = 0x0403,
";

    fn try_plan(source: &str, name: &str) -> Result<Plan> {
        let grammar: Grammar = source.parse().expect("a valid grammar");
        // Model the same distinction the production grammar makes: only
        // pure alternatives of node names have no concrete syntax kind.
        let mut declarations = KINDS.to_owned();
        for (index, node) in grammar.iter().enumerate() {
            let data = &grammar[node];
            if !matches!(&data.rule, Rule::Alt(variants) if variants.iter().all(|variant| matches!(variant, Rule::Node(_))))
            {
                declarations.push_str(&format!(
                    "    {} = 0x{:04x},\n",
                    node_to_kind(&data.name),
                    0x1000 + index
                ));
            }
        }
        let kinds = Kinds::parse(&declarations);
        let planner = Planner {
            grammar: &grammar,
            kinds: &kinds,
            language: Language::Java,
        };
        let node = grammar
            .iter()
            .find(|&node| grammar[node].name == name)
            .expect("node present");
        planner.plan(node)
    }

    fn plan(source: &str, name: &str) -> Plan {
        try_plan(source, name).expect("a plan")
    }

    /// Each child accessor as `method: Type`, `method: Type*` for a list, with
    /// its place as `index of [type…end end…]`.
    fn children(plan: &Plan) -> Vec<String> {
        plan.children
            .iter()
            .map(|child| {
                let list = if child.many { "*" } else { "" };
                let place = child.place.as_ref().map_or_else(String::new, |place| {
                    let slots: Vec<String> = place
                        .slots
                        .iter()
                        .map(|slot| {
                            let list = if slot.many { "*" } else { "" };
                            let words = |kinds: &BTreeSet<String>| {
                                kinds
                                    .iter()
                                    .map(String::as_str)
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            };
                            let others = slot.others.as_ref().map_or_else(String::new, |others| {
                                format!(" but {}", words(others))
                            });
                            format!("{}{list}<{}{others}>", slot.ty, words(&slot.ends))
                        })
                        .collect();
                    format!(" = {} of {}", place.index, slots.join(" "))
                });
                format!("{}: {}{list}{place}", child.method, child.ty)
            })
            .collect()
    }

    fn tokens(plan: &Plan) -> Vec<&str> {
        plan.tokens
            .iter()
            .map(|token| token.method.as_str())
            .collect()
    }

    #[test]
    fn two_slots_of_one_type_are_told_apart_by_what_stands_between_them() {
        let plan = plan("Expr = 'ident'\nBin = lhs:Expr '+' rhs:Expr\n", "Bin");
        assert_eq!(
            children(&plan),
            [
                "lhs: Expr = 0 of Expr<PLUS> Expr<>",
                "rhs: Expr = 1 of Expr<PLUS> Expr<>",
            ]
        );
    }

    #[test]
    fn a_slot_whose_type_includes_another_type_shares_its_place() {
        // `Stmt` holds a `Local` too: the first `Stmt` child of `for (int i;;) f();`
        // is the initializer.
        let plan = plan(
            "Expr = 'ident'\nLocal = 'ident'\nCall = 'ident'\nStmt = Local | Call\n\
             For = 'for' '(' (Local | init:Expr (',' init:Expr)*)? ';' cond:Expr? ';' \
             (update:Expr (',' update:Expr)*)? ')' body:Stmt\n",
            "For",
        );
        assert_eq!(
            children(&plan),
            [
                "local: Local = 0 of Local<COMMA R_PAREN SEMICOLON> Stmt<>",
                "inits: Expr* = 0 of Expr*<SEMICOLON> Expr<SEMICOLON> Expr*<>",
                "cond: Expr = 1 of Expr*<SEMICOLON> Expr<SEMICOLON> Expr*<>",
                "updates: Expr* = 2 of Expr*<SEMICOLON> Expr<SEMICOLON> Expr*<>",
                "body: Stmt = 1 of Local<COMMA R_PAREN SEMICOLON> Stmt<>",
            ]
        );
    }

    #[test]
    fn a_node_between_two_slots_tells_them_apart_without_a_token() {
        let plan = plan(
            "Params = 'ident'\nName = 'ident'\nFun = early:Params? Name late:Params?\n",
            "Fun",
        );
        assert_eq!(
            children(&plan),
            [
                "early: Params = 0 of Params<NAME> Params<>",
                "name: Name",
                "late: Params = 1 of Params<NAME> Params<>",
            ]
        );
    }

    #[test]
    fn a_slot_ends_at_every_place_where_the_next_one_can_start() {
        // `; E` has no `+`, and its child is `b` all the same.
        let optional = "E = 'ident'\nN = a:E? ('+' b:E)? (';' b:E)?\n";
        assert_eq!(
            children(&plan(optional, "N")),
            [
                "a: E = 0 of E<PLUS SEMICOLON> E*<>",
                "bs: E* = 1 of E<PLUS SEMICOLON> E*<>",
            ]
        );
        // A `b` that comes with an earlier one needs no token of its own.
        for later in ["b:E", "(b:E)?", "(',' b:E)*"] {
            let source = format!("E = 'ident'\nN = a:E? '+' b:E {later}\n");
            assert_eq!(children(&plan(&source, "N"))[0], "a: E = 0 of E<PLUS> E*<>");
        }
        // The first `b` can be absent, and nothing stands ahead of the second.
        assert!(try_plan("E = 'ident'\nN = a:E? ('+' b:E)? b:E?\n", "N").is_err());
        assert!(try_plan("E = 'ident'\nN = a:E? ('+' b:E)? (b:E | ';' b:E)\n", "N").is_err());
    }

    #[test]
    fn a_child_that_is_always_there_ends_its_slot() {
        let source = "E = 'ident'\nArgs = '(' ')'\nLambda = 'ident'\nLast = Lambda | E\n\
             Call = callee:E Args? Last*\nBoth = a:E '='? b:E\n";
        assert_eq!(
            children(&plan(source, "Call")),
            [
                "callee: E = 0 of E<ARGS but ARGS LAMBDA> Last*<>",
                "args: Args",
                "lasts: Last* = 1 of E<ARGS but ARGS LAMBDA> Last*<>",
            ]
        );
        assert_eq!(
            children(&plan(source, "Both"))[1],
            "b: E = 1 of E<EQ but > E<>"
        );
    }

    #[test]
    fn slots_that_nothing_tells_apart_are_an_error() {
        let optional = try_plan("E = 'ident'\nN = a:E? b:E\n", "N").expect_err("ambiguous");
        assert_eq!(
            optional.to_string(),
            "nothing tells `a` from `b`: a token between them has to come with every `b`"
        );
        // The `=` is no help when it can be absent while `b` is there.
        assert!(try_plan("E = 'ident'\nN = a:E? '='? b:E\n", "N").is_err());
        assert!(try_plan("E = 'ident'\nN = a:E? ('=' b:E)?\n", "N").is_ok());
        // Neither is a comma that also stands inside the list.
        assert!(try_plan("E = 'ident'\nN = (a:E ',')* ',' b:E\n", "N").is_err());
        let among = try_plan("E = 'ident'\nN = (a:E '=' b:E)* a:E\n", "N");
        assert_eq!(
            among.expect_err("ambiguous").to_string(),
            "`a` and `b` hold the same kinds and stand among each other"
        );
    }

    #[test]
    fn one_name_in_two_alternatives_is_one_slot() {
        let source = "Expr = 'ident'\nNameRef = 'ident'\nElem = NameRef '=' Expr | Expr\n";
        assert_eq!(
            children(&plan(source, "Elem")),
            ["name_ref: NameRef", "expr: Expr"]
        );
    }

    #[test]
    fn a_repeated_name_is_a_list() {
        let source = "E = 'ident'\nPath = E (',' E)*\nPair = E ',' E\n";
        assert_eq!(children(&plan(source, "Path")), ["es: E*"]);
        assert_eq!(children(&plan(source, "Pair")), ["es: E*"]);
    }

    #[test]
    fn a_name_can_not_stand_for_two_types_or_two_methods() {
        let types = try_plan("A = 'ident'\nB = 'ident'\nN = x:A x:B\n", "N");
        assert_eq!(
            types.expect_err("two types").to_string(),
            "`x` is the name of a `A` and of a `B`"
        );
        let methods = try_plan("A = 'ident'\nB = 'ident'\nN = a:A* as:B\n", "N");
        assert_eq!(
            methods.expect_err("two methods").to_string(),
            "two accessors are named `as_`; label one of the slots"
        );
    }

    #[test]
    fn a_keyword_always_gets_an_accessor_and_punctuation_when_it_is_single() {
        let repeated = plan(
            "N = 'static'* '(' (',' 'ident')* ')' ';' ';' 'record' 'record'\n",
            "N",
        );
        assert_eq!(
            tokens(&repeated),
            [
                "static_token",
                "l_paren_token",
                "r_paren_token",
                "record_token"
            ]
        );
        let exclusive = plan("N = '(' 'ident' ')' | '(' ';' ')'\n", "N");
        assert_eq!(
            tokens(&exclusive),
            [
                "l_paren_token",
                "ident_token",
                "r_paren_token",
                "semicolon_token"
            ]
        );
    }
}
