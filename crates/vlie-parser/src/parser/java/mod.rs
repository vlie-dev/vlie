// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java-specific parser modules.

pub(crate) mod declarations;
pub(crate) mod driver;
pub(crate) mod expressions;
pub(crate) mod lookahead;
pub(crate) mod module_info;
pub(crate) mod patterns;
pub(crate) mod recovery;
pub(crate) mod statements;
pub(crate) mod types;

#[cfg(test)]
mod tests {
    use vlie_common::SyntaxKind;

    use super::super::*;

    fn has_node_kind(node: &SyntaxNode, kind: SyntaxKind) -> bool {
        use rowan::NodeOrToken;
        for child in node.children_with_tokens() {
            match child {
                NodeOrToken::Node(n) => {
                    if n.kind() == kind || has_node_kind(&n, kind) {
                        return true;
                    }
                }
                NodeOrToken::Token(_) => {}
            }
        }
        false
    }

    fn count_node_kind(node: &SyntaxNode, kind: SyntaxKind) -> usize {
        use rowan::NodeOrToken;
        let mut count = 0;
        for child in node.children_with_tokens() {
            match child {
                NodeOrToken::Node(n) => {
                    if n.kind() == kind {
                        count += 1;
                    }
                    count += count_node_kind(&n, kind);
                }
                NodeOrToken::Token(_) => {}
            }
        }
        count
    }

    #[test]
    fn lossless_round_trip_complex() {
        let source = r#"package com.example;

import java.util.List;

/**
 * A sample class.
 */
public class Hello {
    public static void main(String[] args) {
        System.out.println("Hello, world!");
    }
}
"#;
        let parse = parse_java(source, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), source);
    }

    #[test]
    fn lossless_round_trip_empty() {
        let source = "";
        let parse = parse_java(source, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), source);
    }

    #[test]
    fn lossless_round_trip_simple() {
        let source = "class Foo { }";
        let parse = parse_java(source, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), source);
    }

    #[test]
    fn lossless_round_trip_with_comments() {
        let source = "// comment\nclass Foo { }\n";
        let parse = parse_java(source, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), source);
    }

    #[test]
    fn no_panic_on_garbage() {
        let source = "!@#$%^&*()_+{}|:<>?~`";
        let parse = parse_java(source, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), source);
    }

    #[test]
    fn parse_java_empty_string() {
        let parse = parse_java("", ParseMode::Full);
        assert!(parse.ok());
        assert_eq!(parse.tree().syntax().text().to_string(), "");
    }

    #[test]
    fn annotated_constructor_method_reference_expression() {
        let source = "@AA AllLocations.Inner<@AB String>::<@AC Integer>new";
        let parse = parse_java_expr(source);

        assert_eq!(parse.errors(), &[]);
        assert_eq!(
            count_node_kind(parse.tree().syntax(), SyntaxKind::METHOD_REF_EXPR),
            1
        );
        assert_eq!(parse.tree().syntax().text().to_string(), source);
    }

    #[test]
    fn annotated_method_references_in_ternary_arms() {
        let source = "test ? @AO @AP Ext::<@AQ @AR Integer> f : @AS @AT Ext::<@AU @AV Integer> f";
        let parse = parse_java_expr(source);

        assert_eq!(parse.errors(), &[]);
        assert_eq!(
            count_node_kind(parse.tree().syntax(), SyntaxKind::METHOD_REF_EXPR),
            2
        );
        assert_eq!(parse.tree().syntax().text().to_string(), source);
    }

    #[test]
    fn diet_abstract_method_no_stub() {
        let src = "abstract class Foo { abstract void bar(); }";
        let diet = parse_java(src, ParseMode::Diet);
        assert!(!has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn diet_constructor_body_becomes_block_stub() {
        let src = "class Foo { Foo(int x) { this.x = x; } int x; }";
        let diet = parse_java(src, ParseMode::Diet);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn diet_field_initializer_is_kept() {
        let src = "class Foo { static final int X = 42; int y = 42; }";
        let diet = parse_java(src, ParseMode::Diet);
        assert!(!has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn diet_instance_initializer_becomes_block_stub() {
        let src = "class Foo { { int x = 0; } }";
        let diet = parse_java(src, ParseMode::Diet);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn diet_lossless_round_trip() {
        let src = "package com.example;\npublic class Hello {\n    private static final String NAME = \"World\";\n    public Hello() { super(); }\n    public void greet() { System.out.println(\"Hello\"); }\n}";
        let diet = parse_java(src, ParseMode::Diet);
        assert_eq!(diet.tree().syntax().text().to_string(), src);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
    }

    #[test]
    fn diet_method_body_becomes_block_stub() {
        let src = "class Foo { void bar() { int x = 1; return x; } }";
        let full = parse_java(src, ParseMode::Full);
        let diet = parse_java(src, ParseMode::Diet);
        assert!(has_node_kind(full.tree().syntax(), SyntaxKind::BLOCK));
        assert!(!has_node_kind(full.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert!(!has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn diet_multiple_methods() {
        let src = "class Foo { void a() { int x = 1; } void b() { int y = 2; } }";
        let diet = parse_java(src, ParseMode::Diet);
        assert_eq!(
            count_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB),
            2
        );
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn diet_preserves_class_structure() {
        let src =
            "public class Foo { public Foo() {} public int getX() { return x; } private int x; }";
        let full = parse_java(src, ParseMode::Full);
        let diet = parse_java(src, ParseMode::Diet);
        assert!(has_node_kind(full.tree().syntax(), SyntaxKind::CLASS_DECL));
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::CLASS_DECL));
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert!(!has_node_kind(full.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn diet_static_initializer_becomes_block_stub() {
        let src = "class Foo { static { System.out.println(\"init\"); } }";
        let diet = parse_java(src, ParseMode::Diet);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    /// A method body that a missing `}` leaves open ends at each access
    /// modifier, reporting the brace missing once, at the modifier, and the
    /// member after it is a member of the class (ADR-0765).
    #[test]
    fn open_body_ends_at_access_modifier_with_one_missing_brace() {
        for modifier in ["public", "protected", "private"] {
            let source =
                format!("class A {{\n    void a() {{ int x;\n    {modifier} void b() {{}}\n}}\n");
            let parse = parse_java(&source, ParseMode::Full);
            let at = u32::try_from(source.find(modifier).unwrap()).unwrap();
            let errors: Vec<(DiagnosticKind, u32)> = parse
                .errors()
                .iter()
                .map(|d| (d.kind, u32::from(d.range.start())))
                .collect();
            assert_eq!(
                errors,
                [(DiagnosticKind::JExpectedRBrace, at)],
                "{modifier}"
            );
            let class_body = parse
                .tree()
                .syntax()
                .descendants()
                .find(|n| n.kind() == SyntaxKind::CLASS_BODY)
                .unwrap();
            let members = class_body
                .children()
                .filter(|n| n.kind() == SyntaxKind::METHOD_DECL)
                .count();
            assert_eq!(members, 2, "{modifier}");
        }
    }

    #[test]
    fn both_modes_report_the_brace_at_the_access_modifier_after_a_prefix() {
        for statement in ["int x;", "if (true)", "for (int i = 0;", "int[] x = {1, 2"] {
            let source = format!(
                "class C {{ void a() {{ {statement}\n@Override final public int hashCode() {{\
                 return 1; }} }}"
            );
            let expected = source.find("public").unwrap();
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let parse = parse_java(&source, mode);
                let braces: Vec<_> = parse
                    .errors()
                    .iter()
                    .filter(|error| error.kind == DiagnosticKind::JExpectedRBrace)
                    .map(|error| usize::from(error.range.start()))
                    .collect();
                assert_eq!(braces, [expected], "{mode:?} {source}");
                assert_eq!(parse.tree().syntax().text().to_string(), source);
            }
        }
    }

    #[test]
    fn both_modes_keep_modifiers_in_closed_body_constructs() {
        let source = "class C { void a(Object value) { try {} catch (public Exception e) {}\n\
                      boolean matches = value instanceof private String s\n\
                      || value instanceof Box(protected Integer i);\n\
                      @Override public int hashCode() { return 1; } }";
        let expected = source.rfind("public").unwrap();
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_java(source, mode);
            let braces: Vec<_> = parse
                .errors()
                .iter()
                .filter(|error| error.kind == DiagnosticKind::JExpectedRBrace)
                .map(|error| usize::from(error.range.start()))
                .collect();
            assert_eq!(braces, [expected], "{mode:?}");
            let tree = parse.tree();
            assert_eq!(tree.syntax().text().to_string(), source);
            assert_eq!(
                tree.syntax()
                    .descendants()
                    .filter(|node| node.kind() == SyntaxKind::METHOD_DECL)
                    .count(),
                2,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn both_modes_keep_access_modifiers_in_anonymous_classes_in_arrays() {
        let source = "class C { void a() { Object[] x = { new Object() {\
                      public int hashCode() { return 1; } } }; } public void b() {} }";
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_java(source, mode);
            assert!(parse.errors().is_empty(), "{mode:?} {:?}", parse.errors());
            let class_body = parse
                .tree()
                .syntax()
                .descendants()
                .find(|node| node.kind() == SyntaxKind::CLASS_BODY)
                .unwrap();
            assert_eq!(
                class_body
                    .children()
                    .filter(|n| n.kind() == SyntaxKind::METHOD_DECL)
                    .count(),
                2
            );
        }
    }

    #[test]
    fn diet_open_body_ends_at_the_next_member() {
        for (header, kind, modifier) in [
            ("class A { void a()", SyntaxKind::METHOD_DECL, "public"),
            ("class A { A()", SyntaxKind::CONSTRUCTOR_DECL, "protected"),
            (
                "record A(int component) { A",
                SyntaxKind::CONSTRUCTOR_DECL,
                "private",
            ),
            ("class A { static", SyntaxKind::INITIALIZER_BLOCK, "public"),
        ] {
            let source = format!(
                "{header} {{ final int x = 1; abstract class Local {{ private int value; }}\n\
                 {modifier} void b() {{}}\n}}"
            );
            let parse = parse_java(&source, ParseMode::Diet);
            let tree = parse.tree();
            assert_eq!(tree.syntax().text().to_string(), source);
            let body = tree
                .syntax()
                .descendants()
                .find(|node| node.kind() == SyntaxKind::CLASS_BODY)
                .unwrap();
            let members: Vec<_> = body.children().collect();
            assert_eq!(members.len(), 2, "{source}");
            assert_eq!(members[0].kind(), kind);
            assert_eq!(members[1].kind(), SyntaxKind::METHOD_DECL);
            let stub = members[0]
                .children()
                .find(|node| node.kind() == SyntaxKind::BLOCK_STUB)
                .unwrap();
            let stop = source.rfind(modifier).unwrap();
            assert!(usize::from(stub.text_range().end()) <= stop);
            assert!(stub.text().to_string().contains("private int value;"));
            assert_eq!(parse.errors().len(), 1, "{source}");
            let diagnostic = &parse.errors()[0];
            assert_eq!(diagnostic.kind, DiagnosticKind::JExpectedRBrace);
            assert_eq!(usize::from(diagnostic.range.start()), stop);
        }
    }

    #[test]
    fn no_panic_set_wildcard_return() {
        let source = r#"import java.util.Set;
public class T {
    public Set<? extends Option> getSupportedOptions() {
        return Collections.emptySet();
    }
}"#;
        let parse = parse_java(source, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), source);
    }
}
