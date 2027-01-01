// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_core::Language;
    use vlie_formatter::{
        comments::Comments,
        cst::{is_significant_token, next_token_of},
    };
    use vlie_syntax::SyntaxNode;
    use vlie_syntax_kind::SyntaxKind;

    fn parse(source: &str) -> SyntaxNode {
        vlie_formatter::parse_cst("A.java", source, Language::Java)
    }

    fn first(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
        root.descendants()
            .find(|node| node.kind() == kind)
            .expect("the source holds the node")
    }

    /// The texts of the comments that `owners` attaches to `node`.
    fn all(comments: &Comments) -> Vec<&str> {
        comments.all_comments().map(|c| c.text()).collect()
    }

    /// REQ-1421, REQ-8203: a comment attaches to the declaration below it, the
    /// statement before it on its line, or the empty body around it.
    #[test]
    fn comments_attach_to_what_they_describe() {
        let root = parse(concat!(
            "// header\n/* block */\nclass A { void f() {\n// empty\n}\n",
            "void g() { int x = 1; // on x\n} }\n",
        ));
        let comments = Comments::from_root(&root);
        let class = first(&root, SyntaxKind::CLASS_DECL);
        assert_eq!(
            comments
                .leading_comments(&class)
                .map(|c| c.text())
                .collect::<Vec<_>>(),
            ["// header", "/* block */"]
        );
        let local = first(&root, SyntaxKind::LOCAL_VAR_DECL);
        assert_eq!(
            comments
                .trailing_comments(&local)
                .map(|c| c.text())
                .collect::<Vec<_>>(),
            ["// on x"]
        );
        let empty = first(&root, SyntaxKind::BLOCK);
        assert_eq!(
            comments
                .dangling_comments(&empty)
                .map(|c| c.text())
                .collect::<Vec<_>>(),
            ["// empty"]
        );
        assert_eq!(
            all(&comments),
            ["// header", "/* block */", "// empty", "// on x"]
        );
    }

    /// REQ-8203: an inline comment before closing punctuation belongs to what
    /// the punctuation closes, and any other one to what follows it.
    #[test]
    fn inline_comments_attach_inside_their_punctuation() {
        let root = parse("class A { void f() { g(/* name */ x); break /* why */; } }");
        let comments = Comments::from_root(&root);
        let argument = first(&root, SyntaxKind::NAME_EXPR);
        let argument = argument
            .parent()
            .and_then(|call| {
                call.descendants()
                    .find(|node| node.kind() == SyntaxKind::ARG_LIST)
            })
            .and_then(|list| list.first_child())
            .expect("the call has an argument");
        assert_eq!(
            comments
                .leading_comments(&argument)
                .map(|c| c.text())
                .collect::<Vec<_>>(),
            ["/* name */"]
        );
        let word = first(&root, SyntaxKind::BREAK_STMT)
            .first_token()
            .and_then(|token| {
                std::iter::successors(Some(token), next_token_of).find(is_significant_token)
            })
            .expect("the statement has a keyword");
        assert!(comments.has_token_trailing(&word));
    }

    /// REQ-1422: a comment inside a region that prints as the source has it
    /// belongs to the region and is never attached.
    #[test]
    fn comments_inside_verbatim_regions_stay_unattached() {
        let root = parse("class A { void f() { g(a, /* inside */ b\n; } } // after\n");
        let comments = Comments::from_root(&root);
        assert_eq!(all(&comments), ["// after"]);
    }

    /// A node's trimmed range leaves out the trivia the parser puts in front of
    /// its first token, and a node without a token has none.
    #[test]
    fn trimmed_ranges_hold_no_trivia() {
        let source = "class A { /* c */  int  x ; }";
        let root = parse(source);
        let comments = Comments::from_root(&root);
        let field = first(&root, SyntaxKind::FIELD_DECL);
        let range = comments.trimmed_range(&field).expect("the field has text");
        assert_eq!(&source[std::ops::Range::<usize>::from(range)], "int  x ;");
        let modifiers = first(&root, SyntaxKind::MODIFIER_LIST);
        assert_eq!(comments.trimmed_range(&modifiers), None);
    }
}
