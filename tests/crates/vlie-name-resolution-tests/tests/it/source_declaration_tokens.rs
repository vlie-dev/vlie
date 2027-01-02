// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_parse_queries::SyntaxNode;
use vlie_salsa::Language;
use vlie_source_index::declaration_tokens::{
    DeclarationPart, for_each_declaration_token, walk_declarations,
};
use vlie_syntax_kind::SyntaxKind;
use vlie_test_mocks::TestDb;

fn collect_tokens(path: &str, text: &str, language: Language) -> Vec<(SyntaxKind, String)> {
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at(path, text, language);
    db.seal_workspace();
    let mut tokens = Vec::new();
    for_each_declaration_token(db.db(), file, |kind, text| {
        tokens.push((kind, text.to_owned()));
    });
    tokens
}

fn token_texts(tokens: &[(SyntaxKind, String)]) -> Vec<&str> {
    tokens.iter().map(|(_, t)| t.as_str()).collect()
}

/// Visits signature tokens of Java and Kotlin files, omits package/import/self-name
/// nodes and trivia, skips all 6 block-body parent kinds, and expands Kotlin
/// declaration stubs so nested method bodies are still excluded.
#[test]
fn declaration_walk_covers_java_and_kotlin_bodies_and_stubs() {
    // 1. Java: covers PACKAGE_DECL, IMPORT_DECL, NAME, METHOD_DECL body,
    //    CONSTRUCTOR_DECL body, INITIALIZER_BLOCK body, and field initializers.
    let java_src = "\
package com.example.pkg;
import java.util.List;
import static java.lang.Math.PI;

public class MyClass extends BaseType implements IfaceA {
    static {
        StaticInitSecret.run();
    }
    {
        InstanceInitSecret.run();
    }
    private FieldType field = FieldInitExpr.make();

    public MyClass(CtorParam p) {
        CtorBodySecret.run();
    }

    public ReturnType methodName(ParamType arg) throws CheckedEx {
        MethodBodySecret.run();
        return null;
    }
}
";
    let java_tokens = collect_tokens("com/example/pkg/MyClass.java", java_src, Language::Java);
    let java_texts = token_texts(&java_tokens);

    // No trivia tokens appear in `for_each_declaration_token`.
    assert!(java_tokens.iter().all(|(kind, _)| !kind.is_trivia()));

    // Signature and type references are visited.
    for expected in [
        "BaseType",
        "IfaceA",
        "FieldType",
        "FieldInitExpr",
        "CtorParam",
        "ReturnType",
        "ParamType",
        "CheckedEx",
    ] {
        assert!(
            java_texts.contains(&expected),
            "expected signature token {expected} in {java_texts:?}"
        );
    }

    // Package, imports, self-declared names (`MyClass`, `field`, `methodName`, `p`, `arg`),
    // and all three Java block body kinds are excluded.
    for excluded in [
        "com",
        "example",
        "pkg",
        "List",
        "Math",
        "PI",
        "MyClass",
        "methodName",
        "StaticInitSecret",
        "InstanceInitSecret",
        "CtorBodySecret",
        "MethodBodySecret",
    ] {
        assert!(
            !java_texts.contains(&excluded),
            "excluded token {excluded} leaked into {java_texts:?}"
        );
    }

    // 2. Kotlin: covers KT_PACKAGE_DIRECTIVE, KT_IMPORT_DIRECTIVE, KT_NAME,
    //    KT_FUN_DECL body, KT_INIT_BLOCK body, KT_SECONDARY_CONSTRUCTOR body,
    //    and Kotlin declaration stub expansion (property initializer with object
    //    literal and property getter/setter).
    let kt_src = "\
package com.example.kt
import foo.bar.ImportedType

class KtBox(val ctorProp: PrimaryParamType) : SuperKt() {
    init {
        InitBodySecret()
    }

    constructor(x: SecondaryParamType) : this(PrimaryParamType()) {
        SecondaryCtorBodySecret()
    }

    fun memberFun(p: FunParamType): FunReturnType {
        FunBodySecret()
        return FunReturnType()
    }

    val objProp: ObjIface = object : ObjSuper() {
        fun innerFun(): InnerRet {
            InnerFunBodySecret()
            return InnerRet()
        }
    }

    val computed: ComputedType
        get() {
            fun localHelper() {
                LocalHelperSecret()
            }
            return GetterExprRef()
        }
}
";
    let kt_tokens = collect_tokens("com/example/kt/KtBox.kt", kt_src, Language::Kotlin);
    let kt_texts = token_texts(&kt_tokens);

    assert!(kt_tokens.iter().all(|(kind, _)| !kind.is_trivia()));

    for expected in [
        "PrimaryParamType",
        "SuperKt",
        "SecondaryParamType",
        "FunParamType",
        "FunReturnType",
        "ObjIface",
        "ObjSuper",
        "InnerRet",
        "ComputedType",
        "GetterExprRef",
    ] {
        assert!(
            kt_texts.contains(&expected),
            "expected Kotlin token {expected} in {kt_texts:?}"
        );
    }

    for excluded in [
        "example",
        "ImportedType",
        "KtBox",
        "memberFun",
        "innerFun",
        "InitBodySecret",
        "SecondaryCtorBodySecret",
        "FunBodySecret",
        "InnerFunBodySecret",
        "LocalHelperSecret",
    ] {
        assert!(
            !kt_texts.contains(&excluded),
            "excluded Kotlin token {excluded} leaked into {kt_texts:?}"
        );
    }
}

/// `walk_declarations` emits `Enter`, `Leave`, `Body`, and `Token` (including
/// trivia), respects custom `left_out` predicates, and handles non-body blocks
/// without collapsing them into `Body`.
#[test]
fn walk_declarations_emits_enter_leave_body_and_honors_left_out() {
    let java_src = "\
class WalkDemo {
    static { int a = 1; }
    WalkDemo() { int b = 2; }
    void m() { int c = 3; }
    Runnable r = () -> { int d = 4; };
}
";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("WalkDemo.java", java_src, Language::Java);
    db.seal_workspace();
    let parse = vlie_parse_queries::queries::diet_cst(db.db(), file);
    let root = SyntaxNode::new_root(parse.green().clone());

    let mut enters = 0usize;
    let mut leaves = 0usize;
    let mut bodies = 0usize;
    let mut saw_trivia = false;
    let mut saw_lambda_token = false;

    walk_declarations(
        &root,
        |kind| kind == SyntaxKind::MODIFIER_LIST,
        |part| match part {
            DeclarationPart::Enter(_) => enters += 1,
            DeclarationPart::Leave(_) => leaves += 1,
            DeclarationPart::Body => bodies += 1,
            DeclarationPart::Token(tok) => {
                if tok.kind().is_trivia() {
                    saw_trivia = true;
                }
                if tok.text() == "Runnable" {
                    saw_lambda_token = true;
                }
            }
        },
    );

    // Three skipped body parents: static initializer, constructor, method.
    assert_eq!(bodies, 3, "expected 3 skipped bodies, got {bodies}");
    assert!(enters > 0);
    assert!(leaves >= enters);
    assert!(saw_trivia, "walk_declarations should include trivia tokens");
    assert!(saw_lambda_token);

    // Leaving out the whole CLASS_DECL skips all nested bodies too.
    let mut bodies_when_class_left_out = 0usize;
    walk_declarations(
        &root,
        |kind| kind == SyntaxKind::CLASS_DECL,
        |part| {
            if matches!(part, DeclarationPart::Body) {
                bodies_when_class_left_out += 1;
            }
        },
    );
    assert_eq!(bodies_when_class_left_out, 0);
}

/// Kotlin `init`, secondary constructor, and function bodies are each reported
/// as `DeclarationPart::Body`, while expression bodies (`= expr`) are expanded
/// and walked as tokens.
#[test]
fn walk_declarations_counts_all_three_kotlin_body_parents() {
    let kt_src = "\
class Bodies {
    init { val x = 1 }
    constructor(a: Int) { val y = 2 }
    fun blockFn() { val z = 3 }
    fun exprFn(): Int = ExprBodyTarget
}
";
    let mut db = TestDb::new();
    let (file, _) = db.add_file_at("Bodies.kt", kt_src, Language::Kotlin);
    db.seal_workspace();
    let parse = vlie_parse_queries::queries::diet_cst(db.db(), file);
    let root = SyntaxNode::new_root(parse.green().clone());

    let mut bodies = 0usize;
    let mut saw_expr_target = false;
    walk_declarations(
        &root,
        |_| false,
        |part| match part {
            DeclarationPart::Body => bodies += 1,
            DeclarationPart::Token(tok) if tok.text() == "ExprBodyTarget" => {
                saw_expr_target = true;
            }
            _ => {}
        },
    );
    assert_eq!(bodies, 3);
    assert!(saw_expr_target);
}

/// `for_each_declaration_token` on an unrecognized language yields no tokens.
#[test]
fn unknown_language_yields_no_declaration_tokens() {
    let tokens = collect_tokens("README.txt", "class Ignored {}", Language::Unknown);
    assert!(tokens.is_empty());
}
