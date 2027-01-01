// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use vlie_xtask_verify::codegen::naming::*;

    #[test]
    fn pluralize_regular_and_irregular() {
        assert_eq!(pluralize("item"), "items");
        assert_eq!(pluralize("expr"), "exprs");
        // consonant + y -> ies (regression: was `entrys`).
        assert_eq!(pluralize("entry"), "entries");
        assert_eq!(pluralize("when_entry"), "when_entries");
        // vowel + y keeps y.
        assert_eq!(pluralize("key"), "keys");
        // sibilants take -es.
        assert_eq!(pluralize("class"), "classes");
        assert_eq!(pluralize("box"), "boxes");
        assert_eq!(pluralize("branch"), "branches");
        assert_eq!(pluralize("dish"), "dishes");
    }

    #[test]
    fn to_snake_and_pascal_round_trip() {
        assert_eq!(to_snake("ClassDecl"), "class_decl");
        assert_eq!(to_snake("KtWhenExpr"), "kt_when_expr");
        assert_eq!(pascal("class_decl"), "ClassDecl");
        assert_eq!(pascal("kt_when_expr"), "KtWhenExpr");
        assert_eq!(node_to_kind("KtWhenExpr"), "KT_WHEN_EXPR");
    }

    #[test]
    fn sanitize_method_renames_keywords() {
        assert_eq!(sanitize_method("type"), "type_");
        assert_eq!(sanitize_method("loop"), "loop_");
        assert_eq!(sanitize_method("body"), "body");
    }

    #[test]
    fn a_method_name_is_no_keyword_of_the_edition() {
        // Every strict and reserved keyword of Rust 2024 in lower case.
        const KEYWORDS: &str = "abstract as async await become box break const continue crate do \
            dyn else enum extern false final fn for gen if impl in let loop macro match mod move \
            mut override priv pub ref return self static struct super trait true try type typeof \
            unsafe unsized use virtual where while yield";
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let method = |name: &str| format!("fn {name}(&self) {{}}\n");
        for keyword in KEYWORDS.split_whitespace() {
            assert_eq!(child_method(keyword, false), format!("{keyword}_"));
            // The compiler's parser refuses the word itself.
            assert!(
                vlie_xtask_verify::codegen::reformat(&root, &method(keyword)).is_err(),
                "{keyword}"
            );
        }
        let methods: String = KEYWORDS
            .split_whitespace()
            .map(|keyword| method(&child_method(keyword, false)))
            .collect();
        let source = format!("impl N {{\n{methods}}}\n");
        vlie_xtask_verify::codegen::reformat(&root, &source).expect("legal names");
        assert_eq!(child_method("union", false), "union");
    }

    #[test]
    fn strip_lang_prefix_only_strips_kt() {
        assert_eq!(strip_lang_prefix("kt_name"), "name");
        assert_eq!(strip_lang_prefix("name"), "name");
        assert_eq!(strip_lang_prefix("kotlin"), "kotlin");
    }

    #[test]
    fn child_method_reads_a_label_as_a_type() {
        assert_eq!(child_method("KtTypeArg", false), "type_arg");
        assert_eq!(child_method("then_branch", false), "then_branch");
        assert_eq!(child_method("type", false), "type_");
        assert_eq!(child_method("type", true), "types");
    }

    #[test]
    fn token_method_drops_kw_and_kt() {
        assert_eq!(token_method("CLASS_KW"), "class_token");
        assert_eq!(token_method("KT_VAL_KW"), "val_token");
        assert_eq!(token_method("STAR"), "star_token");
        assert_eq!(token_method("IDENT"), "ident_token");
        assert_eq!(word_method("record"), "record_token");
        assert_eq!(word_method("_"), "underscore_token");
    }
}
