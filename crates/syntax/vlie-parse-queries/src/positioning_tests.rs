// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use crate::positioning::*;
    use crate::{ParseMode, parse_java};
    use crate::{SyntaxNode, SyntaxToken};
    use rowan::{TextRange, TextSize, TokenAtOffset};
    use vlie_syntax_kind::SyntaxKind;

    fn range_of(source: &str, text: &str) -> TextRange {
        let start = source.find(text).unwrap();
        TextRange::at(
            TextSize::from(start as u32),
            TextSize::from(text.len() as u32),
        )
    }

    fn root(source: &str) -> SyntaxNode {
        SyntaxNode::new_root(parse_java(source, ParseMode::Full).green().clone())
    }

    /// A binary-search lookup answers exactly as rowan's linear one, at every
    /// offset of trees with comments, empty recovery nodes and unclosed
    /// constructs, and at the ends.
    #[test]
    #[expect(
        clippy::disallowed_methods,
        reason = "rowan's own lookup is the oracle the replacement is checked against"
    )]
    fn token_at_offset_answers_as_rowan_does() {
        let java = [
            "class A { /* c */ void f() { int x = 1; // end\n x += 2; } }",
            "class A { void f( { int = ; if (x) } ",
            "import a.; class { int[] a = {1,,2}; void g() { a.; } }",
            "",
            "  ",
        ];
        let kotlin = [
            "fun f(x: Int) = when (x) { 1 -> \"a${x}b\" else -> { } }",
            "class A { fun g( { val = } ",
            "/* only a comment */",
        ];
        let roots = java
            .iter()
            .map(|src| (*src, root(src)))
            .chain(kotlin.iter().map(|src| {
                let parse = crate::parse_kotlin(src, ParseMode::Full);
                (*src, SyntaxNode::new_root(parse.green().clone()))
            }));
        let show = |found: TokenAtOffset<SyntaxToken>| -> Vec<(SyntaxKind, TextRange)> {
            found.map(|t| (t.kind(), t.text_range())).collect()
        };
        for (source, root) in roots {
            let mut nodes: Vec<SyntaxNode> = root.descendants().collect();
            nodes.push(root.clone());
            for node in nodes {
                let range = node.text_range();
                if range.is_empty() {
                    continue;
                }
                for offset in u32::from(range.start())..=u32::from(range.end()) {
                    let offset = TextSize::from(offset);
                    assert_eq!(
                        show(token_at_offset(&node, offset)),
                        show(node.token_at_offset(offset)),
                        "{source:?} in {:?} at {offset:?}",
                        node.kind()
                    );
                }
            }
            assert!(
                matches!(
                    token_at_offset(&root, root.text_range().end() + TextSize::from(1)),
                    TokenAtOffset::None
                ),
                "{source:?}: an offset past the end has no token"
            );
        }
    }

    fn trimmed(source: &str, marked: &str) -> String {
        let root = root(source);
        let range = significant_range(&root, range_of(source, marked));
        source[range].to_string()
    }

    #[test]
    fn leading_comment_and_newline_are_trimmed() {
        let source = "class A {\n  // note\n  int x;\n}\n";
        assert_eq!(trimmed(source, "\n  // note\n  int x;"), "int x;");
    }

    #[test]
    fn trailing_whitespace_is_trimmed() {
        let source = "class A { int x;   }\n";
        assert_eq!(trimmed(source, "int x;   "), "int x;");
    }

    #[test]
    fn a_missing_initializer_does_not_hide_the_equals_token() {
        let source = "class A { void f() { int x = /* missing */ ; } }";
        let root = root(source);
        let semicolon = range_of(source, ";").start();
        let previous = significant_token_before(&root, semicolon).unwrap();
        assert_eq!(previous.kind(), SyntaxKind::EQ);
    }

    #[test]
    fn a_range_of_trivia_alone_is_kept() {
        let source = "class A { /* c */ }\n";
        assert_eq!(trimmed(source, "/* c */"), "/* c */");
    }

    #[test]
    fn a_range_inside_one_token_is_kept() {
        let source = "class Alpha {}\n";
        assert_eq!(trimmed(source, "lph"), "lph");
    }

    /// javac 25.0.5 reports `not.stmt` at these offsets, one expression
    /// statement each, on `tools/javac` behaviour read with `javac -XDrawDiagnostics`.
    #[test]
    fn javac_reports_an_expression_at_the_operator_that_roots_its_tree() {
        for (statement, token) in [
            ("a + 1;", "+ 1;"),
            ("this.a;", ".a;"),
            ("arr[0];", "[0];"),
            ("c ? 1 : 2;", "? 1"),
            ("(a);", "(a);"),
            ("(int) o;", "(int) o;"),
            ("o instanceof String;", "instanceof String;"),
            ("N.class;", ".class;"),
            ("a.b::c;", "a.b::c;"),
            ("int[];", "[];"),
            ("a;", "a;"),
            ("1;", "1;"),
        ] {
            let source = format!("class N {{ void m() {{ {statement} }} }}");
            let root = root(&source);
            let expr = first_of(&root, SyntaxKind::EXPR_STMT)
                .children()
                .next()
                .unwrap();
            let at = usize::from(javac_expression_position(&expr));
            assert!(
                source[at..].starts_with(token),
                "{statement}: javac's position is at {:?}",
                &source[at..]
            );
        }
    }

    #[test]
    fn an_array_type_in_place_of_a_value_stands_at_its_first_dimension() {
        for value in ["int[]", "String[]", "int [][]", "a.B[]"] {
            let source = format!("class N {{ void m() {{ return {value}; }} }}");
            let root = root(&source);
            let expr = first_of(&root, SyntaxKind::RETURN_STMT)
                .children()
                .next()
                .unwrap();
            assert_eq!(
                Some(usize::from(javac_expression_position(&expr))),
                source.find('['),
                "{value}: {expr:#?}"
            );
        }
    }

    #[test]
    fn a_missing_expression_stands_at_the_token_found_in_its_place() {
        for (rest, at) in [
            (" ); } }", 1),
            ("\n\n    ); } }", 6),
            (" /* c */ ); } }", 9),
            ("", 0),
            ("\n\n", 2),
        ] {
            let head = "class N { void m() { return";
            let root = root(&format!("{head}{rest}"));
            let expr = first_of(&root, SyntaxKind::RETURN_STMT)
                .children()
                .next()
                .unwrap();
            assert!(expr.text_range().is_empty(), "{rest:?}: {expr:#?}");
            assert_eq!(
                usize::from(javac_expression_position(&expr)),
                head.len() + at,
                "{rest:?}"
            );
        }
    }

    fn first_of(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
        root.descendants().find(|n| n.kind() == kind).unwrap()
    }

    #[test]
    fn a_header_runs_from_the_first_modifier_to_the_name() {
        let source =
            "class Base {}\n\n// note\n@Deprecated non-sealed class Child extends Base {}\n";
        let root = root(source);
        let decl = root
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
            .nth(1)
            .unwrap();
        let range = declaration_header(&decl);
        assert_eq!(&source[range], "non-sealed class Child");
        assert_eq!(declaration_keyword(&decl).unwrap().text(), "class");
    }

    #[test]
    fn a_clause_runs_from_its_keyword() {
        let source = "sealed class Shape permits Circle, Square {}\n";
        let root = root(source);
        let range = clause_range(&first_of(&root, SyntaxKind::PERMITS_LIST));
        assert_eq!(&source[range], "permits Circle, Square");
    }

    #[test]
    fn a_selected_name_takes_in_its_dot() {
        let source = "class A { void f(Thread t) { t . stop(); } }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "stop"));
        assert_eq!(&source[range], ". stop");
    }

    #[test]
    fn a_selected_name_takes_in_its_type_arguments() {
        let source = "class A { void f(A a) { a . <List<List<B>>> m(); } }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "m()"));
        assert_eq!(&source[range], ". <List<List<B>>> m()");
    }

    #[test]
    fn a_name_after_a_parameterized_type_keeps_its_range() {
        let source = "class A { java.util.List<List<B>> field; }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "field"));
        assert_eq!(&source[range], "field");
    }

    #[test]
    fn a_simple_name_keeps_its_range() {
        let source = "class A { void f() { stop(); } }\n";
        let root = root(source);
        let range = member_selection(&root, range_of(source, "stop"));
        assert_eq!(&source[range], "stop");
    }

    #[test]
    fn a_declaration_header_runs_from_its_modifiers_to_its_name() {
        let source = "/** doc */\n@Deprecated public final class Box<T> extends Object {}\n";
        let root = root(source);
        let header = declaration_header(&first_of(&root, SyntaxKind::CLASS_DECL));
        assert_eq!(&source[header], "public final class Box");
    }

    #[test]
    fn a_catch_header_runs_from_its_keyword_to_its_parenthesis() {
        let source = "class A { void f() { try {} catch (Exception e) { } } }\n";
        let root = root(source);
        let header = catch_clause_header(&first_of(&root, SyntaxKind::CATCH_CLAUSE));
        assert_eq!(&source[header], "catch (Exception e)");
    }

    #[test]
    fn a_trimmed_range_is_significant() {
        let source = "class A {\n  int x;\n}\n";
        let root = root(source);
        let range = significant_range(&root, range_of(source, "\n  int x;\n"));
        assert!(is_significant(&root, range));
        assert!(!is_significant(&root, range_of(source, "\n  int x;\n")));
    }

    fn header(source: &str, kind: SyntaxKind) -> String {
        let root = root(source);
        let decl = root.descendants().find(|n| n.kind() == kind).unwrap();
        source[declaration_header(&decl)].to_string()
    }

    #[test]
    fn a_class_header_runs_from_its_first_modifier_to_its_name() {
        let source = "/** Doc. */\n@Tag public final class Alpha extends B {}\n";
        assert_eq!(
            header(source, SyntaxKind::CLASS_DECL),
            "public final class Alpha"
        );
    }

    #[test]
    fn a_method_header_leaves_its_annotation_out() {
        let source = "class A {\n    @Override\n    void run() throws Exception {}\n}\n";
        assert_eq!(header(source, SyntaxKind::METHOD_DECL), "void run");
    }

    #[test]
    fn a_header_without_modifiers_starts_at_its_keyword() {
        let source = "class A {}\ninterface Beta extends A {}\n";
        assert_eq!(header(source, SyntaxKind::INTERFACE_DECL), "interface Beta");
    }
}
