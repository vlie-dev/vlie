// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-specific parser utilities.

pub(crate) mod declarations;
pub(crate) mod expressions;
pub(crate) mod newlines;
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
    fn kotlin_diet_expression_accessor_stops_at_its_sibling() {
        for src in [
            "var x: Int = 0\n get() = field\n set(v) { field = v }",
            "var x: Int = 0\n set(v) = store(v)\n get() = read()",
            "var x: Int = 0\n get() = store.\n set(1)\n set(v) { field = v }",
        ] {
            for mode in [ParseMode::Full, ParseMode::Diet] {
                let tree = parse_kotlin(src, mode);
                let root = tree.tree();
                assert_eq!(count_node_kind(root.syntax(), SyntaxKind::KT_GETTER), 1);
                assert_eq!(count_node_kind(root.syntax(), SyntaxKind::KT_SETTER), 1);
                assert_eq!(root.syntax().text().to_string(), src);
            }
        }
    }

    #[test]
    fn debug_kt_lossless() {
        let src = "val x: @Foo (@Foo () -> Unit) -> Unit = {}";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        let rec = tree.syntax().text().to_string();
        if rec != src {
            let sb = src.as_bytes();
            let rb = rec.as_bytes();
            for i in 0..sb.len().min(rb.len()) {
                if sb[i] != rb[i] {
                    let start = i.saturating_sub(40);
                    let end = src.len().min(i + 40);
                    panic!(
                        "First diff at byte {i}\n  src context: {:?}\n  rec context: {:?}",
                        &src[start..end],
                        &rec[start..rec.len().min(i + 40)]
                    );
                }
            }
            panic!("Length mismatch: src={} rec={}", src.len(), rec.len());
        }
    }

    #[test]
    fn annotation_before_function_type_emits_modifier_list() {
        // `@Foo () -> Unit` — annotation before function type in property/param context.
        // PSI: TYPE_REFERENCE(MODIFIER_LIST(@Foo), FUNCTION_TYPE).
        // Normalizer keeps MODIFIER_LIST (not flattened when followed by FUNCTION_TYPE).
        // Expected: KT_MODIFIER_LIST(KT_ANNOTATION) as sibling of KT_FUNCTION_TYPE.
        let src = "val x: @Foo () -> Unit = TODO()";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src, "lossless");
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
        let debug = format!("{:#?}", tree.syntax());
        assert!(
            debug.contains("KT_MODIFIER_LIST"),
            "Expected KT_MODIFIER_LIST wrapping annotation before function type:\n{debug}"
        );
    }

    #[test]
    fn nullable_receiver_extension_fun_simple() {
        // T?.functionName() — the `?.` is lexed as SAFE_DOT but should be parsed
        // as nullable receiver type T? + dot separator + function name
        let src = "fun <T> T?.iterator() = Unit";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        // Must be lossless
        assert_eq!(tree.syntax().text().to_string(), src);
        // Must not have errors
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
        // Should contain KT_RECEIVER_TYPE with the nullable type inside
        let debug = format!("{:#?}", tree.syntax());
        assert!(
            debug.contains("KT_RECEIVER_TYPE"),
            "Expected KT_RECEIVER_TYPE in tree:\n{debug}"
        );
    }

    #[test]
    fn nullable_receiver_extension_fun_with_type_bound() {
        let src = "operator fun <T : Any> T?.iterator() = object {}";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src);
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
        let debug = format!("{:#?}", tree.syntax());
        assert!(
            debug.contains("KT_RECEIVER_TYPE"),
            "Expected KT_RECEIVER_TYPE in tree:\n{debug}"
        );
    }

    #[test]
    fn nullable_receiver_extension_fun_generic() {
        // Generic nullable receiver: List<T>?.sum()
        let src = "fun <T> List<T>?.sum(): Int = 0";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src);
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
    }

    #[test]
    fn annotated_super_type_is_lossless() {
        // `@Ann Base()` — annotation before super type is lossless
        // PSI has TYPE_REFERENCE(MODIFIER_LIST(ANN), USER_TYPE) where MODIFIER_LIST is flattened
        // by the normalizer, producing bare KT_ANNOTATION in KT_SUPER_TYPE_LIST.
        let src = "class Foo : @Ann Base()";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src, "lossless");
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
    }

    #[test]
    fn non_nullable_receiver_still_works() {
        // Regular non-nullable receiver should still work
        let src = "fun String.hello() = println(this)";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src);
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
        let debug = format!("{:#?}", tree.syntax());
        assert!(
            debug.contains("KT_RECEIVER_TYPE"),
            "Expected KT_RECEIVER_TYPE in tree:\n{debug}"
        );
    }

    #[test]
    fn annotation_with_type_arg_no_wrapper_node() {
        // Type args on annotations wrap in KT_TYPE_ARG_LIST matching PSI structure.
        let src = "@Foo<Int> fun f() {}";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src);
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
        let debug = format!("{:#?}", tree.syntax());
        assert!(
            debug.contains("KT_TYPE_ARG_LIST"),
            "Expected KT_TYPE_ARG_LIST inside annotation:\n{debug}"
        );
        assert!(
            debug.contains("KT_ANNOTATION"),
            "Expected KT_ANNOTATION in tree:\n{debug}"
        );
    }

    #[test]
    fn annotation_qualified_with_type_arg_flat() {
        // @pkg.Sub<T>.Anno — type args on a segment should be flat tokens.
        let src = "@pkg.Sub<String>.Anno fun f() {}";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src);
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
        let debug = format!("{:#?}", tree.syntax());
        assert!(
            debug.contains("KT_TYPE_ARG_LIST"),
            "Expected KT_TYPE_ARG_LIST inside annotation:\n{debug}"
        );
    }

    #[test]
    fn annotation_multiple_type_args_flat() {
        let src = "@Anno<Int, String> class C";
        let parse = parse_kotlin(src, ParseMode::Full);
        let tree = parse.tree();
        assert_eq!(tree.syntax().text().to_string(), src);
        assert!(
            parse.errors().is_empty(),
            "Expected no parse errors, got: {:?}",
            parse.errors()
        );
        let debug = format!("{:#?}", tree.syntax());
        assert!(
            debug.contains("KT_TYPE_ARG_LIST"),
            "Expected KT_TYPE_ARG_LIST inside annotation:\n{debug}"
        );
    }

    #[test]
    fn kotlin_diet_fun_block_body_becomes_stub() {
        let src = "fun foo() { val x = 1 }";
        let full = parse_kotlin(src, ParseMode::Full);
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(full.tree().syntax(), SyntaxKind::KT_BLOCK));
        assert!(!has_node_kind(full.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert!(!has_node_kind(diet.tree().syntax(), SyntaxKind::KT_BLOCK));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_fun_expression_body_becomes_stub() {
        let src = "fun foo() = 1 + 2\nfun bar() = 42";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(
            diet.tree().syntax(),
            SyntaxKind::EXPRESSION_BODY_STUB
        ));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_keeps_class_literals_in_expression_stubs() {
        let src = "fun literal() = String::class\nval delegated by String::class\n";
        let diet = parse_kotlin(src, ParseMode::Diet);
        let root = diet.tree();
        let stubs: Vec<_> = root
            .syntax()
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::EXPRESSION_BODY_STUB)
            .map(|node| node.text().to_string())
            .collect();
        assert_eq!(stubs, [" = String::class", " String::class"]);
        assert!(diet.ok(), "{:?}", diet.errors());
    }

    #[test]
    fn kotlin_diet_inline_fun_body_is_kept() {
        let src = "inline fun foo(block: () -> Int): Int { return block() }";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(!has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::KT_BLOCK));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_init_block_becomes_stub() {
        let src = "class Foo { init { println(\"init\") } }";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_secondary_constructor_body_becomes_stub() {
        let src = "class Foo { constructor(x: Int) { this.x = x } }";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_property_getter_becomes_stub() {
        let src = "val x: Int\n    get() { return _x }\n";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_property_setter_becomes_stub() {
        let src = "var x: Int = 0\n    set(value) { field = value }\n";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_preserves_class_structure() {
        let src = "class Foo(val name: String) {\n    fun greet(): String { return name }\n}";
        let full = parse_kotlin(src, ParseMode::Full);
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(
            full.tree().syntax(),
            SyntaxKind::KT_CLASS_DECL
        ));
        assert!(has_node_kind(
            diet.tree().syntax(),
            SyntaxKind::KT_CLASS_DECL
        ));
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert!(!has_node_kind(full.tree().syntax(), SyntaxKind::BLOCK_STUB));
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    #[test]
    fn kotlin_diet_lossless_round_trip() {
        let src = "package com.example\n\ndata class Person(val name: String, val age: Int)\n\nfun greet(person: Person): String {\n    return \"Hello, ${person.name}!\"\n}\n";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert_eq!(diet.tree().syntax().text().to_string(), src);
        assert!(has_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB));
    }

    #[test]
    fn kotlin_diet_multiple_funs() {
        let src = "fun a() { 1 }\nfun b() { 2 }\nfun c() { 3 }";
        let diet = parse_kotlin(src, ParseMode::Diet);
        assert_eq!(
            count_node_kind(diet.tree().syntax(), SyntaxKind::BLOCK_STUB),
            3
        );
        assert_eq!(diet.tree().syntax().text().to_string(), src);
    }

    /// The text of every `EXPRESSION_BODY_STUB` in `src`, in source order.
    fn expression_stubs(src: &str, mode: ParseMode) -> Vec<String> {
        let parse = parse_kotlin(src, mode);
        assert_eq!(parse.tree().syntax().text().to_string(), src);
        parse
            .tree()
            .syntax()
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::EXPRESSION_BODY_STUB)
            .map(|node| node.text().to_string())
            .collect()
    }

    /// Whether the only `=` of the first property is a direct child token, i.e. the
    /// initializer is parsed rather than stubbed.
    fn property_keeps_initializer(src: &str) -> bool {
        let parse = parse_kotlin(src, ParseMode::Diet);
        let tree = parse.tree();
        let prop = tree
            .syntax()
            .descendants()
            .find(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
            .expect("property");
        let has_eq = prop
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::EQ);
        let has_stub = prop
            .children()
            .any(|n| n.kind() == SyntaxKind::EXPRESSION_BODY_STUB);
        assert_ne!(has_eq, has_stub, "initializer is stubbed xor kept: {src}");
        has_eq
    }

    #[test]
    fn kotlin_diet_property_initializer_becomes_stub() {
        let src = "val a: Int = 1 + 2\nvar b = listOf(1, 2)\nval c = \"x\"\n";
        assert_eq!(
            expression_stubs(src, ParseMode::Diet),
            [" = 1 + 2", " = listOf(1, 2)", " = \"x\""]
        );
        assert!(expression_stubs(src, ParseMode::Full).is_empty());
    }

    #[test]
    fn kotlin_diet_const_val_initializer_is_kept() {
        for src in [
            "const val A = 1 + 2",
            "const val A: Int = 1",
            "private const val A = \"x\"",
            "@Suppress(\"x\") const val A = 1",
            "@field:Ann const val A = 1",
            "@[A B(1)] const val A = 1",
            "context(c: Ctx) const val A = 1",
            "companion object { const val A = 1 }",
        ] {
            let parse = parse_kotlin(src, ParseMode::Diet);
            assert!(
                !has_node_kind(parse.tree().syntax(), SyntaxKind::EXPRESSION_BODY_STUB),
                "{src}"
            );
            assert_eq!(parse.tree().syntax().text().to_string(), src);
        }
        assert!(property_keeps_initializer("const val A = 1 + 2"));
        assert!(!property_keeps_initializer("val A = 1 + 2"));
        assert!(!property_keeps_initializer("@Ann(const) val A = 1"));
    }

    #[test]
    fn kotlin_diet_property_initializer_object_literal_spans_lines() {
        let src = "val a: Any =\n    object : Runnable {\n        override fun run() { val x = 1 }\n    }\nfun next() {}\n";
        assert_eq!(
            expression_stubs(src, ParseMode::Diet),
            [" =\n    object : Runnable {\n        override fun run() { val x = 1 }\n    }"]
        );
        let parse = parse_kotlin(src, ParseMode::Diet);
        assert!(has_node_kind(
            parse.tree().syntax(),
            SyntaxKind::KT_FUN_DECL
        ));
        assert!(parse.ok(), "{:?}", parse.errors());
    }

    #[test]
    fn kotlin_diet_property_initializer_balances_delimiters_and_strings() {
        let src = "val a = foo(\"}\", ')', mapOf(1 to listOf(2)), { it; it })[0]; val b = 2\nval c = \"\"\"\n  val ;\n\"\"\"\n";
        assert_eq!(
            expression_stubs(src, ParseMode::Diet),
            [
                " = foo(\"}\", ')', mapOf(1 to listOf(2)), { it; it })[0]",
                " = 2",
                " = \"\"\"\n  val ;\n\"\"\""
            ]
        );
    }

    #[test]
    fn kotlin_diet_property_initializer_stops_before_accessor() {
        let src = "class C {\n    var x: Int = compute()\n        get() = field + 1\n        set(v) { field = v }\n    val y = 1\n}\n";
        let stubs = expression_stubs(src, ParseMode::Diet);
        assert_eq!(stubs, [" = compute()", " = field + 1", " = 1"]);
        let parse = parse_kotlin(src, ParseMode::Diet);
        assert_eq!(
            count_node_kind(parse.tree().syntax(), SyntaxKind::KT_GETTER),
            1
        );
        assert_eq!(
            count_node_kind(parse.tree().syntax(), SyntaxKind::KT_SETTER),
            1
        );
        assert_eq!(
            count_node_kind(parse.tree().syntax(), SyntaxKind::KT_PROPERTY_DECL),
            2
        );
    }

    #[test]
    fn kotlin_diet_property_initializer_stops_before_following_declaration() {
        for next in [
            "fun f() {}",
            "val v = 1",
            "class K",
            "private val p = 1",
            "@Ann val p = 1",
            "init {}",
        ] {
            let src = format!("class C {{\n    val a = 1 + 2\n    {next}\n}}\n");
            let diet = expression_stubs(&src, ParseMode::Diet);
            assert_eq!(diet[0], " = 1 + 2", "{next}");
        }
    }

    #[test]
    fn kotlin_diet_property_delegate_stays_a_stub() {
        let src = "val a by lazy {\n    compute()\n}\nvar b: Int by Delegates.observable(0) { _, _, _ -> }\n    private set\n";
        assert_eq!(
            expression_stubs(src, ParseMode::Diet),
            [
                " lazy {\n    compute()\n}",
                " Delegates.observable(0) { _, _, _ -> }"
            ]
        );
        let parse = parse_kotlin(src, ParseMode::Diet);
        assert_eq!(
            count_node_kind(parse.tree().syntax(), SyntaxKind::KT_PROPERTY_DELEGATE),
            2
        );
        assert_eq!(
            count_node_kind(parse.tree().syntax(), SyntaxKind::KT_SETTER),
            1
        );
    }

    #[test]
    fn kotlin_diet_property_initializer_malformed_input_makes_progress() {
        for src in [
            "val a =",
            "val a = (1 +",
            "val a = foo(\nfun f() {}",
            "val a = {\nval b = 2",
            "class C { val a = [1, 2 }\nval z = 1",
            "val a = ;\nval b = 1",
        ] {
            let parse = parse_kotlin(src, ParseMode::Diet);
            assert_eq!(parse.tree().syntax().text().to_string(), src);
        }
        // An empty initializer before a declaration keyword leaves the next declaration intact.
        let src = "val a =\nval b = 1\n";
        assert_eq!(expression_stubs(src, ParseMode::Diet), [" =", " = 1"]);
    }
}
