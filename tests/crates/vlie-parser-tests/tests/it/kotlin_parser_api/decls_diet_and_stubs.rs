// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `vlie-parser-kotlin` covering entry points, source file
//! headers, modifiers, declarations, diet skipping, and stub expansion.

use std::collections::BTreeSet;

use vlie_ast_kotlin::{KtClassDecl, KtExpr, KtSourceFile, KtType};
use vlie_diagnostics::DiagnosticKind;
use vlie_lexing::lexer::{self, Lexed};
use vlie_parser_kotlin::{
    declarations, expand_kotlin_declaration_stub, parse_block, parse_kotlin_as,
    parse_kotlin_expr_as, parse_kotlin_lexed_raw, parse_kotlin_raw, parse_kotlin_script_as,
    parse_kotlin_script_lexed_raw, parse_kotlin_script_raw, parse_kotlin_type_as,
};
use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::token_source::TokenSource;
use vlie_syntax::parser::{AstNode, Entry, KOTLIN_FILE_KIND, ParseMode, SyntaxNode, run_raw};
use vlie_syntax_kind::SyntaxKind;

fn parse_full(src: &str) -> (SyntaxNode, Vec<DiagnosticKind>) {
    let parsed = parse_kotlin_raw(src, ParseMode::Full);
    let root = parsed.cst();
    assert_eq!(root.text().to_string(), src);
    let errors = parsed.errors.iter().map(|d| d.kind).collect();
    (root, errors)
}

fn parse_diet(src: &str) -> (SyntaxNode, Vec<DiagnosticKind>) {
    let parsed = parse_kotlin_raw(src, ParseMode::Diet);
    let root = parsed.cst();
    assert_eq!(root.text().to_string(), src);
    let errors = parsed.errors.iter().map(|d| d.kind).collect();
    (root, errors)
}

fn count_kind(root: &SyntaxNode, kind: SyntaxKind) -> usize {
    root.descendants().filter(|n| n.kind() == kind).count()
}

fn first_kind(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    root.descendants()
        .find(|n| n.kind() == kind)
        .unwrap_or_else(|| panic!("expected {kind:?} in `{}`", root.text()))
}

#[test]
fn public_raw_and_lexed_entry_points_match_across_modes() {
    let file_src = "package demo\nclass Box(val n: Int) { fun get() = n }\n";
    let file_lexed: Lexed = lexer::kotlin::token_stream(file_src).into();
    for mode in [ParseMode::Full, ParseMode::Diet] {
        let raw = parse_kotlin_raw(file_src, mode);
        let prelexed = parse_kotlin_lexed_raw(file_src, &file_lexed, mode);
        assert!(raw.errors.is_empty(), "{mode:?}: {:?}", raw.errors);
        assert_eq!(raw.green(), prelexed.green(), "{mode:?}");
        assert_eq!(raw.errors, prelexed.errors, "{mode:?}");
        assert_eq!(raw.cst().text().to_string(), file_src);
    }

    let script_src =
        "package demo\nimport kotlin.math.abs\nval x = abs(-3)\nx + 1\nval y: Int\n    get() = x\n";
    let script_lexed: Lexed = lexer::kotlin::token_stream(script_src).into();
    for mode in [ParseMode::Full, ParseMode::Diet] {
        let raw = parse_kotlin_script_raw(script_src, mode);
        let prelexed = parse_kotlin_script_lexed_raw(script_src, &script_lexed, mode);
        assert!(raw.errors.is_empty(), "{mode:?}: {:?}", raw.errors);
        assert_eq!(raw.green(), prelexed.green(), "{mode:?}");
        assert_eq!(raw.cst().text().to_string(), script_src);
        assert_eq!(count_kind(&raw.cst(), SyntaxKind::KT_PROPERTY_DECL), 2);
        assert_eq!(count_kind(&raw.cst(), SyntaxKind::KT_GETTER), 1);
    }

    let bad_script = "val a = 1\n}\nval b = 2\n";
    let parsed = parse_kotlin_script_raw(bad_script, ParseMode::Full);
    assert_eq!(parsed.cst().text().to_string(), bad_script);
    let kinds: Vec<_> = parsed.errors.iter().map(|d| d.kind).collect();
    assert_eq!(kinds, [DiagnosticKind::KUnexpectedInStatement]);
    assert_eq!(count_kind(&parsed.cst(), SyntaxKind::KT_PROPERTY_DECL), 2);
}

#[test]
fn typed_entry_points_and_parse_block_from_raw() {
    let file = parse_kotlin_as::<KtSourceFile>("class Alpha", ParseMode::Full);
    assert!(file.ok());
    assert_eq!(file.tree().syntax().kind(), SyntaxKind::KT_SOURCE_FILE);
    assert!(
        file.tree()
            .syntax()
            .descendants()
            .any(|n| KtClassDecl::can_cast(n.kind()))
    );

    let script = parse_kotlin_script_as::<KtSourceFile>("val a = 1\na + 2", ParseMode::Full);
    assert!(script.ok());
    assert_eq!(script.tree().syntax().kind(), SyntaxKind::KT_SOURCE_FILE);

    let ty = parse_kotlin_type_as::<KtSourceFile>("Map<String, List<Int>?>");
    assert!(ty.ok());
    assert!(
        ty.tree()
            .syntax()
            .children()
            .any(|c| KtType::can_cast(c.kind()))
    );

    let expr = parse_kotlin_expr_as::<KtSourceFile>("a + b * c");
    assert!(expr.ok());
    assert!(
        expr.tree()
            .syntax()
            .children()
            .any(|c| KtExpr::can_cast(c.kind()))
    );

    let block_src = "{ val x = 1\n x + 2 }";
    let lexed: Lexed = lexer::kotlin::token_stream(block_src).into();
    let strict_block = Entry {
        grammar: parse_block,
        unread: Some(DiagnosticKind::KUnexpectedInStatement),
    };
    let res = run_raw(
        Parser::new(TokenSource::from_lexed(&lexed, block_src), ParseMode::Full),
        block_src,
        &lexed,
        KOTLIN_FILE_KIND,
        strict_block,
        &[],
    );
    assert!(res.errors.is_empty());
    assert_eq!(res.cst().text().to_string(), block_src);
    assert_eq!(count_kind(&res.cst(), SyntaxKind::KT_BLOCK), 1);

    let trailing = "{ val x = 1 } extra";
    let trailing_lexed: Lexed = lexer::kotlin::token_stream(trailing).into();
    let rejected = run_raw(
        Parser::new(
            TokenSource::from_lexed(&trailing_lexed, trailing),
            ParseMode::Full,
        ),
        trailing,
        &trailing_lexed,
        KOTLIN_FILE_KIND,
        strict_block,
        &[],
    );
    assert_eq!(rejected.cst().text().to_string(), trailing);
    assert_eq!(
        rejected.errors.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [DiagnosticKind::KUnexpectedInStatement]
    );

    let kept = run_raw(
        Parser::new(
            TokenSource::from_lexed(&trailing_lexed, trailing),
            ParseMode::Full,
        ),
        trailing,
        &trailing_lexed,
        KOTLIN_FILE_KIND,
        Entry {
            grammar: parse_block,
            unread: None,
        },
        &[],
    );
    assert!(kept.errors.is_empty());
    assert_eq!(kept.cst().text().to_string(), trailing);
}

#[test]
fn source_file_header_shebang_file_annotations_package_and_imports() {
    let src = "\
#!/usr/bin/env kotlin
@file:Suppress(\"UNUSED\")
@file:JvmName(\"App\")
package com.example.app;
import kotlin.collections.List
import kotlin.collections.Map as KtMap;
import kotlin.math.*
;
class App
";
    let (root, errors) = parse_full(src);
    assert_eq!(errors, []);
    assert!(
        root.children_with_tokens()
            .filter_map(|el| el.into_token())
            .any(|tok| tok.kind() == SyntaxKind::SHEBANG)
    );
    assert_eq!(
        root.children()
            .filter(|n| n.kind() == SyntaxKind::KT_ANNOTATION)
            .count(),
        2
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_PACKAGE_DIRECTIVE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_IMPORT_DIRECTIVE), 3);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);
}

#[test]
fn source_file_header_package_and_import_diagnostics() {
    for src in ["@Ann package foo\n", "public package foo\n"] {
        let (root, errors) = parse_full(src);
        assert_eq!(errors, [DiagnosticKind::KUnexpectedInDeclaration], "{src}");
        assert_eq!(count_kind(&root, SyntaxKind::KT_PACKAGE_DIRECTIVE), 1);
    }

    for src in ["package\nclass C\n", "package foo.\nclass C\n"] {
        let (root, errors) = parse_full(src);
        assert_eq!(errors, [DiagnosticKind::KExpectedPackageName], "{src}");
        assert_eq!(count_kind(&root, SyntaxKind::KT_PACKAGE_DIRECTIVE), 1);
        assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);
    }

    let (root, errors) = parse_full("import\nclass C\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedImportPath]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_IMPORT_DIRECTIVE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);

    let (root, errors) = parse_full("import foo.* as Alias\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInImport]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_IMPORT_DIRECTIVE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ERROR), 1);

    let (root, errors) = parse_full("import foo.Bar as\nclass C\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInImport]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_IMPORT_DIRECTIVE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);

    let (root, errors) = parse_full("class C\nimport foo.Bar\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInImport]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_IMPORT_DIRECTIVE), 1);

    let (root, errors) = parse_full("class C\n@Ann import foo.Bar\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInImport]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ERROR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_IMPORT_DIRECTIVE), 1);
}

#[test]
fn modifier_keywords_table_and_non_modifiers() {
    let modifiers = [
        "public",
        "private",
        "protected",
        "internal",
        "open",
        "abstract",
        "final",
        "override",
        "lateinit",
        "tailrec",
        "inline",
        "noinline",
        "crossinline",
        "reified",
        "suspend",
        "external",
        "actual",
        "expect",
        "inner",
        "const",
        "vararg",
        "operator",
        "infix",
        "data",
        "sealed",
        "value",
        "annotation",
        "enum",
        "companion",
        "out",
    ];
    let unique: BTreeSet<&str> = modifiers.into_iter().collect();
    assert_eq!(unique.len(), 30);
    for kw in unique {
        assert!(declarations::is_modifier_keyword(kw), "expected {kw}");
    }

    for non_modifier in [
        "in",
        "fun",
        "class",
        "interface",
        "val",
        "var",
        "package",
        "import",
        "where",
        "constructor",
        "init",
        "by",
        "get",
        "set",
        "field",
        "context",
        "contract",
        "PUBLIC",
        "foo",
        "",
    ] {
        assert!(
            !declarations::is_modifier_keyword(non_modifier),
            "unexpected modifier: {non_modifier}"
        );
    }
}

#[test]
fn annotations_use_site_targets_bracket_lists_and_context_receivers() {
    let src = "\
@[A B(1) pkg.C<Int>]
class Annotated(@param:P val p: Int) {
    @field:F @get:G @set:S @setparam:SP
    var x: Int = p
    @delegate:D
    val d: Int by lazy { p }
    @property:PR
    val @receiver:R String.ext: Int
        get() = length
}
context(logger: Logger, Scope<Int>)
fun work() {}
public context(a: Int) inline fun withMods() {}
";
    let (root, errors) = parse_full(src);
    assert_eq!(errors, []);
    assert_eq!(count_kind(&root, SyntaxKind::KT_ANNOTATION), 9);
    assert_eq!(count_kind(&root, SyntaxKind::KT_ANNOTATION_ENTRY), 11);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CONTEXT_RECEIVER_LIST), 2);

    let (root, errors) = parse_full("@ class Bad\n");
    assert_eq!(errors, [DiagnosticKind::KAnnotationWithoutName]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);

    let (root, errors) = parse_full("@[A, B] class Bad\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedRBracket]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_ANNOTATION_ENTRY), 2);

    let (root, errors) = parse_full("context() fun f() {}\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInParameterList]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CONTEXT_RECEIVER_LIST), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 1);
}

#[test]
fn classes_interfaces_objects_primary_constructors_supertypes_and_where() {
    let src = "\
class Sub<T> private @Inject constructor(
    val x: Int,
    var y: String = \"hi\",
    z: Boolean,
) : Base(x), Iface by delegate
where T : Comparable<T>, T : Any {
    companion object Named : Base(0) {}
}
fun interface Predicate<T> {
    fun test(value: T): Boolean
}
";
    let (root, errors) = parse_full(src);
    assert_eq!(errors, []);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_PRIMARY_CONSTRUCTOR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_PARAM_LIST), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_PARAM), 3);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SUPER_TYPE_LIST), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_DELEGATION_SPECIFIER), 3);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPE_CONSTRAINT_LIST), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPE_CONSTRAINT), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_OBJECT_DECL), 1);

    let (root, errors) = parse_full("class MissingParen constructor { fun f() {} }\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedLParen]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_PRIMARY_CONSTRUCTOR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 1);

    let (root, errors) = parse_full("class {}\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedClassName]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_BODY), 1);

    let (root, errors) = parse_full("class NoParams where T : Any {}\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInTypeConstraintList]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPE_CONSTRAINT_LIST), 1);
}

#[test]
fn nested_class_primary_constructor_error_stays_in_class_parameter_list() {
    let (root, errors) = parse_full("class Outer { class Inner(val x: Int, +) }");
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .all(|k| *k == DiagnosticKind::KUnexpectedInClassParameterList),
        "unexpected diagnostics: {errors:?}"
    );
    assert!(!errors.contains(&DiagnosticKind::KUnexpectedInClassBody));
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_PRIMARY_CONSTRUCTOR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_PARAM_LIST), 1);

    // Enclosing class body error context is restored after the nested primary constructor.
    let (_, after_errors) = parse_full("class Outer { class Inner(val x: Int, +)\n + }");
    assert!(after_errors.contains(&DiagnosticKind::KUnexpectedInClassParameterList));
    assert!(after_errors.contains(&DiagnosticKind::KUnexpectedInClassBody));
}

#[test]
fn enum_classes_modifier_named_entries_semicolon_and_recovery() {
    let src = "\
enum class KeywordEntries(val n: Int) {
    inline,
    open(2),
    data { fun extra() = 1 };
    fun common() = n
}
";
    let (root, errors) = parse_full(src);
    assert_eq!(errors, []);
    assert_eq!(count_kind(&root, SyntaxKind::KT_ENUM_ENTRY), 3);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 2);

    let (root, errors) =
        parse_full("enum class Broken {\n    A,\n    +,\n    B;\n    fun ok() {}\n}\n");
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .all(|k| *k == DiagnosticKind::KUnexpectedInClassBody)
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_ENUM_ENTRY), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 1);

    let (root, errors) = parse_full("enum class MissingSep { A B }\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInClassBody]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_ENUM_ENTRY), 2);
}

#[test]
fn functions_contracts_expression_bodies_and_missing_body_diagnostics() {
    let src = "\
fun <T> List<T>?.headOr(default: T): T where T : Any contract [returns() implies (default != null)] = default
fun <T> beforeWhere(x: T) contract [returns()] where T : Any {
    contract { returns() }
}
abstract class Abs { abstract fun a() }
external fun ext()
expect fun exp()
interface Iface { fun ifaceFun() }
";
    let (root, errors) = parse_full(src);
    assert_eq!(errors, []);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 6);
    assert_eq!(count_kind(&root, SyntaxKind::KT_RECEIVER_TYPE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPE_CONSTRAINT_LIST), 2);

    let (root, errors) = parse_full("fun f() contract [1 2 { }\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedRBracket]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_BLOCK), 1);

    for src in [
        "fun noBody(): Int\n",
        "class C { fun noBody() }\n",
        "interface I { class Nested { fun noBody() } }\n",
    ] {
        let (root, errors) = parse_full(src);
        assert_eq!(
            errors,
            [DiagnosticKind::KConcreteFunctionWithoutBody],
            "{src}"
        );
        assert_eq!(count_kind(&root, SyntaxKind::ERROR), 1, "{src}");
    }

    let (root, errors) = parse_full("fun bad() = @Ann class Foo {}\n");
    assert_eq!(errors, [DiagnosticKind::KExpressionBodyIsDeclaration]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);
}

#[test]
fn secondary_constructors_init_blocks_properties_accessors_and_destructuring() {
    let src = "\
class Props(val a: Int) {
    init { val b = a }
    constructor(s: String) : this(s.length) {}
    constructor() : super()
    var count: Int = 0
        get() = field
        set(value) { field = value }
    val backing: List<String>
        field = mutableListOf<String>()
        get() = field
    val lazyVal: Int by lazy { 42 }
    val (String).ext: Int
        get() = length
}
fun localDestructuring(pair: Pair<Int, Int>) {
    val (x, y) = pair
    (val first, var second) = pair
}
";
    let (root, errors) = parse_full(src);
    assert_eq!(errors, []);
    assert_eq!(count_kind(&root, SyntaxKind::KT_INIT_BLOCK), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SECONDARY_CONSTRUCTOR), 2);
    assert_eq!(
        count_kind(&root, SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL),
        2
    );
    assert_eq!(count_kind(&root, SyntaxKind::KT_GETTER), 3);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SETTER), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_BACKING_FIELD), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_PROPERTY_DELEGATE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_RECEIVER_TYPE), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_DESTRUCTURING_DECL), 2);
    assert_eq!(count_kind(&root, SyntaxKind::KT_DESTRUCTURING_COMPONENT), 4);

    let (root, errors) = parse_full("class C { constructor() : {} }\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedConstructorDelegation]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SECONDARY_CONSTRUCTOR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_BLOCK), 1);

    let (root, errors) = parse_full("class C { constructor {} }\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedLParen]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_SECONDARY_CONSTRUCTOR), 1);

    let (root, errors) = parse_full("class C { init\nfun f() {} }\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedLBrace]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_INIT_BLOCK), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_FUN_DECL), 1);

    let (root, errors) = parse_full("val (a, b) = pair\nval ok = 1\n");
    assert_eq!(errors, [DiagnosticKind::KUnexpectedInDeclaration]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_PROPERTY_DECL), 2);
}

#[test]
fn typealias_declarations_diagnostics_and_annotated_class_recovery() {
    let (root, errors) = parse_full("typealias Foo<T> = List<T>\n");
    assert_eq!(errors, []);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPEALIAS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPE_PARAM_LIST), 1);

    let (root, errors) = parse_full("typealias = Int\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedTypeAliasName]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPEALIAS_DECL), 1);

    let (root, errors) = parse_full("typealias Bad<T> where T : Any = List<T>\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedEq]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPEALIAS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ERROR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_USER_TYPE), 2);

    let (root, errors) = parse_full("typealias Missing List<Int>\nclass After\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedEq]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPEALIAS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ERROR), 1);
    assert_eq!(count_kind(&root, SyntaxKind::KT_CLASS_DECL), 1);

    // Regression: missing `=` before a newline-separated annotated declaration must not swallow `@Ann`.
    let (root, errors) = parse_full("typealias Foo\n@Ann class Bar\n");
    assert_eq!(errors, [DiagnosticKind::KExpectedEq]);
    assert_eq!(count_kind(&root, SyntaxKind::KT_TYPEALIAS_DECL), 1);
    assert_eq!(count_kind(&root, SyntaxKind::ERROR), 0);
    let class_decl = first_kind(&root, SyntaxKind::KT_CLASS_DECL);
    assert_eq!(class_decl.text().to_string().trim(), "@Ann class Bar");
    assert_eq!(
        class_decl.first_child().map(|n| n.kind()),
        Some(SyntaxKind::KT_MODIFIER_LIST)
    );
}

#[test]
fn diet_mode_stubs_const_inline_bodies_and_package_boundary_regression() {
    let src = "\
const val MAX = 1 + 2
inline fun inlinedBlock() { val a = 1 }
inline fun inlinedExpr() = 1 + 2
fun normalBlock() { val b = 2 }
fun normalExpr() = 3 + 4
val normalProp = 5 + 6
val delegatedProp by lazy { 7 }
class C {
    init { val i = 1 }
    constructor() { val c = 2 }
    var acc: Int
        get() { return 1 }
        set(v) { }
    val exprAcc: Int
        get() = 8
}
";
    let (full, full_errors) = parse_full(src);
    assert_eq!(full_errors, []);
    assert_eq!(count_kind(&full, SyntaxKind::BLOCK_STUB), 0);
    assert_eq!(count_kind(&full, SyntaxKind::EXPRESSION_BODY_STUB), 0);

    let (diet, diet_errors) = parse_diet(src);
    assert_eq!(diet_errors, []);
    // normalBlock, init, secondary constructor, getter block, setter block -> 5 BLOCK_STUB.
    assert_eq!(count_kind(&diet, SyntaxKind::BLOCK_STUB), 5);
    // inlinedBlock stays a full KT_BLOCK in diet mode.
    assert_eq!(count_kind(&diet, SyntaxKind::KT_BLOCK), 1);
    // normalExpr, normalProp, delegatedProp, exprAcc getter -> 4 EXPRESSION_BODY_STUB;
    // const val MAX and inline fun inlinedExpr stay full.
    assert_eq!(count_kind(&diet, SyntaxKind::EXPRESSION_BODY_STUB), 4);

    // Multiline continuation and infix operators stay inside the expression stub.
    let multiline = "val a = 1 +\n2\nval b = 1 and\n2\nval c = 3\n";
    let (diet_multi, diet_multi_errors) = parse_diet(multiline);
    assert_eq!(diet_multi_errors, []);
    assert_eq!(count_kind(&diet_multi, SyntaxKind::KT_PROPERTY_DECL), 3);
    assert_eq!(count_kind(&diet_multi, SyntaxKind::EXPRESSION_BODY_STUB), 3);

    // Regression: `package` after `val x =\n` ends EXPRESSION_BODY_STUB in diet mode, matching full mode.
    let pkg_src = "val x =\npackage foo\n";
    let (full_pkg, _) = parse_full(pkg_src);
    let (diet_pkg, _) = parse_diet(pkg_src);
    let full_prop = first_kind(&full_pkg, SyntaxKind::KT_PROPERTY_DECL);
    let diet_prop = first_kind(&diet_pkg, SyntaxKind::KT_PROPERTY_DECL);
    let stub = first_kind(&diet_pkg, SyntaxKind::EXPRESSION_BODY_STUB);
    assert_eq!(full_prop.text().to_string().trim(), "val x =");
    assert_eq!(diet_prop.text().to_string().trim(), "val x =");
    assert!(!stub.text().to_string().contains("package"));

    // Regression: `package` after a trailing dot (`val x = a.\npackage foo\n`)
    // also ends EXPRESSION_BODY_STUB in diet mode, matching full mode.
    let dot_pkg_src = "val x = a.\npackage foo\n";
    let (full_dot_pkg, full_dot_pkg_errors) = parse_full(dot_pkg_src);
    let (diet_dot_pkg, _) = parse_diet(dot_pkg_src);
    let full_dot_prop = first_kind(&full_dot_pkg, SyntaxKind::KT_PROPERTY_DECL);
    let diet_dot_prop = first_kind(&diet_dot_pkg, SyntaxKind::KT_PROPERTY_DECL);
    let dot_stub = first_kind(&diet_dot_pkg, SyntaxKind::EXPRESSION_BODY_STUB);
    assert_eq!(full_dot_prop.text().to_string().trim(), "val x = a.");
    assert_eq!(diet_dot_prop.text().to_string().trim(), "val x = a.");
    assert_eq!(dot_stub.text().to_string().trim(), "= a.");
    assert!(!dot_stub.text().to_string().contains("package"));
    assert!(full_dot_pkg_errors.contains(&DiagnosticKind::KExpectedIdentAfterDot));

    // A trailing dot before `val y = 1` keeps `val y = 1` separate in both modes.
    let dot_val_src = "val x = a.\nval y = 1\n";
    let (full_dot_val, full_dot_val_errors) = parse_full(dot_val_src);
    let (diet_dot_val, diet_dot_val_errors) = parse_diet(dot_val_src);
    assert_eq!(
        full_dot_val_errors,
        [DiagnosticKind::KExpectedIdentAfterDot]
    );
    assert_eq!(diet_dot_val_errors, []);
    assert_eq!(count_kind(&full_dot_val, SyntaxKind::KT_PROPERTY_DECL), 2);
    assert_eq!(count_kind(&diet_dot_val, SyntaxKind::KT_PROPERTY_DECL), 2);
    assert_eq!(
        count_kind(&diet_dot_val, SyntaxKind::EXPRESSION_BODY_STUB),
        2
    );
    let full_props: Vec<String> = full_dot_val
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .map(|n| n.text().to_string().trim().to_owned())
        .collect();
    let diet_props: Vec<String> = diet_dot_val
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .map(|n| n.text().to_string().trim().to_owned())
        .collect();
    assert_eq!(full_props, ["val x = a.", "val y = 1"]);
    assert_eq!(diet_props, ["val x = a.", "val y = 1"]);

    // Soft keyword `import` is a valid expression identifier and remains inside the stub.
    let import_src = "val x = import\n";
    let (_, full_imp_errors) = parse_full(import_src);
    let (diet_imp, diet_imp_errors) = parse_diet(import_src);
    assert_eq!(full_imp_errors, []);
    assert_eq!(diet_imp_errors, []);
    let imp_stub = first_kind(&diet_imp, SyntaxKind::EXPRESSION_BODY_STUB);
    assert_eq!(imp_stub.text().to_string().trim(), "= import");
}

#[test]
fn expand_kotlin_declaration_stub_supported_and_rejected_cases() {
    for (src, parent_kind, expected_nested) in [
        (
            "fun make() = object { fun inner() {} }",
            SyntaxKind::KT_FUN_DECL,
            SyntaxKind::KT_FUN_DECL,
        ),
        (
            "val v = object { class Local {} }",
            SyntaxKind::KT_PROPERTY_DECL,
            SyntaxKind::KT_CLASS_DECL,
        ),
        (
            "val d by lazy { object { fun g() {} } }",
            SyntaxKind::KT_PROPERTY_DELEGATE,
            SyntaxKind::KT_FUN_DECL,
        ),
        (
            "val g: Int\n    get() = run { fun h() = 1; h() }",
            SyntaxKind::KT_GETTER,
            SyntaxKind::KT_FUN_DECL,
        ),
        (
            "var s: Int\n    get() = 0\n    set(v) = run { fun h() {} }",
            SyntaxKind::KT_SETTER,
            SyntaxKind::KT_FUN_DECL,
        ),
    ] {
        let (diet, errors) = parse_diet(src);
        assert_eq!(errors, [], "{src}");
        let stub = diet
            .descendants()
            .find(|n| {
                n.kind() == SyntaxKind::EXPRESSION_BODY_STUB
                    && n.parent().is_some_and(|p| p.kind() == parent_kind)
            })
            .unwrap_or_else(|| panic!("missing EXPRESSION_BODY_STUB under {parent_kind:?}: {src}"));
        let expanded = expand_kotlin_declaration_stub(&stub)
            .unwrap_or_else(|| panic!("expected stub expansion for `{src}`"));
        assert_eq!(
            expanded.text().to_string(),
            stub.text().to_string(),
            "{src}"
        );
        assert!(count_kind(&expanded, expected_nested) >= 1, "{src}");
    }

    for (src, parent_kind, expected_nested) in [
        (
            "val g: Int\n    get() { class Local; return 1 }",
            SyntaxKind::KT_GETTER,
            SyntaxKind::KT_CLASS_DECL,
        ),
        (
            "var s: Int\n    get() = 0\n    set(v) { fun helper() {} }",
            SyntaxKind::KT_SETTER,
            SyntaxKind::KT_FUN_DECL,
        ),
    ] {
        let (diet, errors) = parse_diet(src);
        assert_eq!(errors, [], "{src}");
        let stub = diet
            .descendants()
            .find(|n| {
                n.kind() == SyntaxKind::BLOCK_STUB
                    && n.parent().is_some_and(|p| p.kind() == parent_kind)
            })
            .unwrap_or_else(|| panic!("missing BLOCK_STUB under {parent_kind:?}: {src}"));
        let expanded = expand_kotlin_declaration_stub(&stub)
            .unwrap_or_else(|| panic!("expected BLOCK_STUB expansion for `{src}`"));
        assert_eq!(
            expanded.text().to_string(),
            stub.text().to_string(),
            "{src}"
        );
        assert!(count_kind(&expanded, SyntaxKind::KT_BLOCK) >= 1, "{src}");
        assert_eq!(count_kind(&expanded, expected_nested), 1, "{src}");
    }

    // Unsupported BLOCK_STUB parents return None even when they contain declarations.
    for (src, parent_kind) in [
        ("fun f() { fun local() {} }", SyntaxKind::KT_FUN_DECL),
        (
            "class C { init { class Local } }",
            SyntaxKind::KT_INIT_BLOCK,
        ),
        (
            "class C { constructor() { object Local {} } }",
            SyntaxKind::KT_SECONDARY_CONSTRUCTOR,
        ),
    ] {
        let (diet, errors) = parse_diet(src);
        assert_eq!(errors, [], "{src}");
        let stub = first_kind(&diet, SyntaxKind::BLOCK_STUB);
        assert_eq!(stub.parent().map(|p| p.kind()), Some(parent_kind), "{src}");
        assert!(expand_kotlin_declaration_stub(&stub).is_none(), "{src}");
    }

    // Stubs without declaration keywords return None.
    for src in [
        "fun f() = 1 + 2",
        "val x = 1 + 2",
        "val g: Int\n    get() { return 1 }",
        "var s: Int\n    get() = 0\n    set(v) { v }",
    ] {
        let (diet, errors) = parse_diet(src);
        assert_eq!(errors, [], "{src}");
        for stub in diet.descendants().filter(|n| {
            matches!(
                n.kind(),
                SyntaxKind::EXPRESSION_BODY_STUB | SyntaxKind::BLOCK_STUB
            )
        }) {
            assert!(expand_kotlin_declaration_stub(&stub).is_none(), "{src}");
        }
    }

    // Non-stub nodes always return None.
    let (full, errors) = parse_full("class C { fun f() { fun local() {} } }\nval x = 1\n");
    assert_eq!(errors, []);
    assert!(expand_kotlin_declaration_stub(&full).is_none());
    for kind in [
        SyntaxKind::KT_CLASS_DECL,
        SyntaxKind::KT_FUN_DECL,
        SyntaxKind::KT_PROPERTY_DECL,
        SyntaxKind::KT_BLOCK,
    ] {
        let node = first_kind(&full, kind);
        assert!(expand_kotlin_declaration_stub(&node).is_none(), "{kind:?}");
    }
}
