// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax::parser::token_source::measure_kind_reads;

    /// What a file can repeat: whole constructs, their openings and closings
    /// with nothing that matches them, and the words a scan passes or stops at.
    const FRAGMENTS: &[&str] = &[
        "@A ",
        "@A( ",
        "@A(b) ",
        "@ ",
        "@interface ",
        "a ",
        "a. ",
        "a.b c ",
        "int ",
        "int a; ",
        "a< ",
        "a<b> ",
        "> ",
        ">> ",
        "? ",
        "& ",
        ", ",
        "; ",
        ": ",
        "= ",
        "-> ",
        "( ",
        "(a ",
        "(a) ",
        ") ",
        "{ ",
        "} ",
        "{ } ",
        "[ ",
        "[] ",
        "] ",
        "1 ",
        "+ ",
        "++ ",
        "final ",
        "static ",
        "default ",
        "sealed ",
        "non-sealed ",
        "record ",
        "record a ",
        "record a(int b) { } ",
        "yield ",
        "yield ( ",
        "module a ",
        "import a; ",
        "import ",
        "class ",
        "class a { } ",
        "class a { ",
        "enum a { ",
        "void a() ",
        "void a() { ",
        "a(b, c) ",
        "new ",
        "new a() { ",
        "if (a) ",
        "else ",
        "for ( ",
        "for (a b : ",
        "try ",
        "try (a b = ",
        "catch (a b) ",
        "switch (a) { ",
        "case ",
        "case a ",
        "case a(b c) ",
        "instanceof ",
        "when ",
    ];

    fn reads(source: &str) -> usize {
        measure_kind_reads(|| vlie_parser_java::parse_java_raw(source, ParseMode::Full)).1
    }

    /// The parser reads the tokens of a file a bounded number of times,
    /// whatever they are: a file that repeats any two fragments twice as often
    /// takes about twice the reads. A scan that started again at each token
    /// would take four times as many.
    #[test]
    fn a_parse_reads_each_token_a_bounded_number_of_times() {
        let mut slow = Vec::new();
        for before in ["", "class A { void f() { "] {
            for first in FRAGMENTS {
                for second in FRAGMENTS {
                    let reads = |n: usize| {
                        reads(&format!("{before}{}", format!("{first}{second}").repeat(n)))
                    };
                    let grows = |n: usize| reads(2 * n) > reads(n) * 5 / 2 + 200;
                    // Recovery changes its course a few tokens into a fault,
                    // so only growth that goes on is the scans' cost.
                    if grows(12) && grows(48) {
                        slow.push(format!("`{before}` `{first}{second}`"));
                    }
                }
            }
        }
        assert!(slow.is_empty(), "{}:\n{}", slow.len(), slow.join("\n"));
    }
}
