// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java-specific parser modules.

pub(crate) mod declarations;
pub(crate) mod expressions;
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
