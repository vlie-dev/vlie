// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `signature/list_text.rs` (comment-preserving list
//! rewriting, multiline vs single-line formatting, trailing commas, empty
//! transitions) and `signature/imports.rs` plus `TypeWriter` import management
//! (static Java imports, Kotlin member/aliased imports, shared-name overloads,
//! duplicate avoidance, `java.lang.*`, same-package, wildcards, conflicts).

use vlie_core::Language;
use vlie_ide_change_signature::refactor_signature::list_text::{Item, replace_items};
use vlie_ide_parameter_edits::change_signature::{Refusal, edits::Edits, list::List};
use vlie_parse_queries::ParseMode;
use vlie_syntax_kind::SyntaxKind::{
    ARG_LIST, CLASS_DECL, KT_PARAM_LIST, KT_VALUE_ARG_LIST, PARAM_LIST,
};

use super::{assert_changes, assert_changes_with_absent};

/// Rewrites a Java parameter list `old` using `order` (`None` inserts `int z`).
fn relist_java_params(old: &str, order: &[Option<usize>]) -> String {
    let source = format!("class A {{ void f({old}) {{}} }}");
    let parse = vlie_parse_queries::parse_text("A.java", &source, Language::Java, ParseMode::Full);
    assert!(parse.errors.is_empty(), "{source}");
    let node = parse
        .cst()
        .descendants()
        .find(|n| n.kind() == PARAM_LIST)
        .expect("PARAM_LIST");
    let list = List::of(&node).expect("parentheses");
    let items: Vec<Item> = order
        .iter()
        .map(|&old_idx| Item {
            old: old_idx,
            text: old_idx.map_or("int z".to_owned(), |i| source[list.item(i)].to_owned()),
        })
        .collect();
    let mut edits = Edits::default();
    replace_items(&node, &source, &items, &mut edits).expect("replace_items");
    edits.into_edits().remove(0).1
}

/// Rewrites a Java argument list `old` using `order` (`None` inserts `9`).
fn relist_java_args(old: &str, order: &[Option<usize>]) -> String {
    let source = format!("class A {{ void f() {{ g({old}); }} }}");
    let parse = vlie_parse_queries::parse_text("A.java", &source, Language::Java, ParseMode::Full);
    assert!(parse.errors.is_empty(), "{source}");
    let node = parse
        .cst()
        .descendants()
        .find(|n| n.kind() == ARG_LIST)
        .expect("ARG_LIST");
    let list = List::of(&node).expect("parentheses");
    let items: Vec<Item> = order
        .iter()
        .map(|&old_idx| Item {
            old: old_idx,
            text: old_idx.map_or("9".to_owned(), |i| source[list.item(i)].to_owned()),
        })
        .collect();
    let mut edits = Edits::default();
    replace_items(&node, &source, &items, &mut edits).expect("replace_items");
    edits.into_edits().remove(0).1
}

/// Rewrites a Kotlin parameter list `old` using `order` (`None` inserts `z: Int`).
fn relist_kotlin_params(old: &str, order: &[Option<usize>]) -> String {
    let source = format!("fun f({old}) {{}}");
    let parse = vlie_parse_queries::parse_text("A.kt", &source, Language::Kotlin, ParseMode::Full);
    assert!(parse.errors.is_empty(), "{source}");
    let node = parse
        .cst()
        .descendants()
        .find(|n| n.kind() == KT_PARAM_LIST)
        .expect("KT_PARAM_LIST");
    let list = List::of(&node).expect("parentheses");
    let items: Vec<Item> = order
        .iter()
        .map(|&old_idx| Item {
            old: old_idx,
            text: old_idx.map_or("z: Int".to_owned(), |i| source[list.item(i)].to_owned()),
        })
        .collect();
    let mut edits = Edits::default();
    replace_items(&node, &source, &items, &mut edits).expect("replace_items");
    edits.into_edits().remove(0).1
}

/// Rewrites a Kotlin argument list `old` using `order` (`None` inserts `9`).
fn relist_kotlin_args(old: &str, order: &[Option<usize>]) -> String {
    let source = format!("fun f() {{ g({old}) }}");
    let parse = vlie_parse_queries::parse_text("A.kt", &source, Language::Kotlin, ParseMode::Full);
    assert!(parse.errors.is_empty(), "{source}");
    let node = parse
        .cst()
        .descendants()
        .find(|n| n.kind() == KT_VALUE_ARG_LIST)
        .expect("KT_VALUE_ARG_LIST");
    let list = List::of(&node).expect("parentheses");
    let items: Vec<Item> = order
        .iter()
        .map(|&old_idx| Item {
            old: old_idx,
            text: old_idx.map_or("9".to_owned(), |i| source[list.item(i)].to_owned()),
        })
        .collect();
    let mut edits = Edits::default();
    replace_items(&node, &source, &items, &mut edits).expect("replace_items");
    edits.into_edits().remove(0).1
}

// ---------------------------------------------------------------------------
// Part A: `list_text.rs`
// ---------------------------------------------------------------------------

#[test]
fn list_text_empty_and_non_empty_transitions() {
    // Empty -> non-empty (single and multiple).
    assert_eq!(relist_java_params("", &[None]), "int z");
    assert_eq!(relist_java_params("", &[None, None]), "int z, int z");
    assert_eq!(relist_java_params("   ", &[None]), "int z");
    assert_eq!(relist_java_params("", &[]), "");

    // Empty list with comment keeps the comment before added items, drops it when still empty.
    assert_eq!(
        relist_java_params("/* empty */", &[None, None]),
        "/* empty */ int z, int z"
    );
    assert_eq!(relist_java_params("/* empty */", &[]), "");

    // Non-empty -> empty clears whitespace-only lead and removed parameter trivia.
    assert_eq!(relist_java_params("int a, int b", &[]), "");
    assert_eq!(relist_java_params("\n    int a\n", &[]), "");
    assert_eq!(relist_java_params("/* lead */ int a", &[]), "");
}

#[test]
fn list_text_comments_with_commas_and_line_comment_hides_rest_guard() {
    // Commas inside block and line comments are ignored when locating the separator comma.
    assert_eq!(
        relist_java_params("int a /* one, two */, int b", &[Some(1), Some(0)]),
        "int b, int a /* one, two */"
    );
    assert_eq!(
        relist_java_params("int a // one, two\n, int b", &[Some(1), Some(0)]),
        "int b, int a // one, two\n"
    );

    // A line comment moved to the last slot without a trailing newline inserts a newline
    // so `)` is never commented out.
    assert_eq!(
        relist_java_params("int a, // end-a\n int b", &[Some(1), Some(0)]),
        "int b,\n int a // end-a\n"
    );

    // CRLF line endings are preserved when inserting the guard newline after a line comment.
    assert_eq!(
        relist_java_params("int a, // end-a\r\n int b", &[Some(0)]),
        "int a // end-a\r\n"
    );

    // Java argument list preserves block and line comments on reorder and addition.
    assert_eq!(
        relist_java_args("1 /* first */, 2 /* second */", &[Some(1), None, Some(0)]),
        "2 /* second */, 9, 1 /* first */"
    );
}

#[test]
fn list_text_multiline_single_item_and_kotlin_trailing_commas() {
    // Multiline single-item list uses `lead` as separator when adding another item.
    assert_eq!(
        relist_java_params("\n    int a\n", &[Some(0), None]),
        "\n    int a,\n    int z\n"
    );

    // Single-line single-item list uses `" "` as separator when adding another item.
    assert_eq!(
        relist_java_params("int a", &[Some(0), None]),
        "int a, int z"
    );

    // Kotlin multiline parameter list with trailing comma preserves the trailing comma
    // across reorder, add, and remove.
    let kt_trailing = "\n    a: Int,\n    b: String,\n";
    assert_eq!(
        relist_kotlin_params(kt_trailing, &[Some(1), Some(0)]),
        "\n    b: String,\n    a: Int,\n"
    );
    assert_eq!(
        relist_kotlin_params(kt_trailing, &[Some(0), Some(1), None]),
        "\n    a: Int,\n    b: String,\n    z: Int,\n"
    );
    assert_eq!(
        relist_kotlin_params(kt_trailing, &[Some(1)]),
        "\n    b: String,\n"
    );

    // Kotlin argument list with trailing comma and inline comments.
    let kt_args = "\n    1, // one\n    2, // two\n";
    assert_eq!(
        relist_kotlin_args(kt_args, &[Some(1), Some(0), None]),
        "\n    2, // two\n    1, // one\n    9,\n"
    );
}

#[test]
fn list_text_missing_parentheses_returns_syntax_error() {
    let source = "class A {}";
    let parse = vlie_parse_queries::parse_text("A.java", source, Language::Java, ParseMode::Full);
    let class_node = parse
        .cst()
        .descendants()
        .find(|n| n.kind() == CLASS_DECL)
        .expect("CLASS_DECL");
    let mut edits = Edits::default();
    assert_eq!(
        replace_items(&class_node, source, &[], &mut edits),
        Err(Refusal::SyntaxError)
    );
}

#[test]
fn list_text_end_to_end_preserves_multiline_comments_at_decl_and_calls() {
    let source = "\
package p;
public class Calc {
    public int sum(
        int a, // left
        int b // right
    ) {
        return a + b;
    }
    int use() {
        return sum(
            1, // one
            2 // two
        );
    }
}
// file: p/Use.kt
package p
fun useKt(c: Calc): Int = c.sum(
    10, // ten
    20, // twenty
)";
    assert_changes(
        "p/Calc.java",
        source,
        "sum(",
        &[("parameters", "#1, #0, int bias = 0")],
        &[
            "public int sum(\n        int b, // right\n        int a, // left\n        int bias\n    )",
            "return sum(\n            2, // two\n            1, // one\n            0\n        );",
            "c.sum(\n    20, // twenty\n    10, // ten\n    0,\n)",
        ],
    );
}

// ---------------------------------------------------------------------------
// Part B: `imports.rs` (static Java imports & Kotlin member imports)
// ---------------------------------------------------------------------------

#[test]
fn imports_java_static_import_rewritten_and_wildcard_or_type_import_untouched() {
    let source = "\
package p;
public class Ops {
    public static int oldName(int x) { return x; }
}
// file: q/UseSingle.java
package q;
import static p.Ops.oldName;
class UseSingle {
    int run() { return oldName(1); }
}
// file: q/UseStar.java
package q;
import static p.Ops.*;
import p.Ops;
class UseStar {
    int run() { return oldName(2) + Ops.oldName(3); }
}";
    assert_changes_with_absent(
        "p/Ops.java",
        source,
        "oldName(int",
        &[("name", "newName")],
        &[
            "import static p.Ops.newName;",
            "return newName(1);",
            "import static p.Ops.*;",
            "import p.Ops;",
            "return newName(2) + Ops.newName(3);",
        ],
        &["import static p.Ops.oldName;"],
    );
}

#[test]
fn imports_java_static_import_kept_and_duplicated_when_name_shared_with_overload_field_or_nested() {
    // Shared with another overload: keeps old import and inserts new import behind it.
    let shared_overload = "\
package p;
public class Ops {
    public static int shared(int x) { return x; }
    public static int shared(String s) { return s.length(); }
}
// file: q/Use.java
package q;
import static p.Ops.shared;
class Use {
    int run() { return shared(1) + shared(\"a\"); }
}";
    assert_changes(
        "p/Ops.java",
        shared_overload,
        "shared(int",
        &[("name", "fromInt")],
        &[
            "import static p.Ops.shared;\nimport static p.Ops.fromInt;",
            "return fromInt(1) + shared(\"a\");",
        ],
    );

    // Shared with a static field of the same name.
    let shared_field = "\
package p;
public class Ops {
    public static int shared = 5;
    public static int shared(int x) { return x; }
}
// file: q/Use.java
package q;
import static p.Ops.shared;
class Use {
    int run() { return shared + shared(1); }
}";
    assert_changes(
        "p/Ops.java",
        shared_field,
        "shared(int",
        &[("name", "compute")],
        &[
            "import static p.Ops.shared;\nimport static p.Ops.compute;",
            "return shared + compute(1);",
        ],
    );

    // Shared with a nested class of the same name.
    let shared_nested = "\
package p;
public class Ops {
    public static class shared {}
    public static int shared(int x) { return x; }
}
// file: q/Use.java
package q;
import static p.Ops.shared;
class Use {
    shared s = new shared();
    int run() { return shared(1); }
}";
    assert_changes(
        "p/Ops.java",
        shared_nested,
        "shared(int",
        &[("name", "compute")],
        &[
            "import static p.Ops.shared;\nimport static p.Ops.compute;",
            "return compute(1);",
        ],
    );

    // Shared name when the new static import ALREADY exists does not duplicate it.
    let already_imported = "\
package p;
public class Ops {
    public static int shared(int x) { return x; }
    public static int shared(String s) { return s.length(); }
    public static int target(long x) { return (int) x; }
}
// file: q/Use.java
package q;
import static p.Ops.shared;
import static p.Ops.target;
class Use {
    int run() { return shared(1) + shared(\"a\") + target(2L); }
}";
    let rendered = super::apply_answers(
        "p/Ops.java",
        already_imported,
        "shared(int",
        &[("name", "target")],
    )
    .expect("shared rename with existing target import");
    assert_eq!(
        rendered.matches("import static p.Ops.target;").count(),
        1,
        "duplicate static import inserted:\n{rendered}"
    );
    assert!(
        rendered.contains("import static p.Ops.shared;"),
        "{rendered}"
    );
    assert!(
        rendered.contains("return target(1) + shared(\"a\") + target(2L);"),
        "{rendered}"
    );
}

#[test]
fn imports_static_import_untouched_when_delegating_overload_kept() {
    let source = "\
package p;
public class Ops {
    public static int oldName(int x) { return x; }
}
// file: q/Use.java
package q;
import static p.Ops.oldName;
class Use {
    int run() { return oldName(1); }
}";
    assert_changes_with_absent(
        "p/Ops.java",
        source,
        "oldName(int",
        &[("name", "newName"), ("keep_delegating_overload", "true")],
        &[
            "import static p.Ops.oldName;",
            "return oldName(1);",
            "public static int oldName(int x) { return newName(x); }",
        ],
        &["import static p.Ops.newName;"],
    );
}

#[test]
fn imports_kotlin_member_import_plain_aliased_keyword_wildcard_and_shared() {
    // Plain, aliased, and wildcard Kotlin imports of a renamed Java static method.
    let source = "\
package p;
public class Ops {
    public static int oldName(int x) { return x; }
}
// file: q/Plain.kt
package q
import p.Ops.oldName
fun usePlain(): Int = oldName(1)
// file: q/Aliased.kt
package q
import p.Ops.oldName as aliasOp
fun useAliased(): Int = aliasOp(2)
// file: q/Star.kt
package q
import p.Ops.*
fun useStar(): Int = oldName(3)";
    assert_changes_with_absent(
        "p/Ops.java",
        source,
        "oldName(int",
        &[("name", "newName")],
        &[
            "import p.Ops.newName\nfun usePlain(): Int = newName(1)",
            "import p.Ops.newName as aliasOp\nfun useAliased(): Int = aliasOp(2)",
            "import p.Ops.*\nfun useStar(): Int = newName(3)",
        ],
        &["import p.Ops.oldName"],
    );

    // Renaming to a Kotlin hard keyword escapes the Kotlin import segment.
    let keyword_src = "\
package p;
public class Ops {
    public static int oldName(int x) { return x; }
}
// file: q/Use.kt
package q
import p.Ops.oldName
fun useKw(): Int = oldName(1)";
    assert_changes(
        "p/Ops.java",
        keyword_src,
        "oldName(int",
        &[("name", "val")],
        &["import p.Ops.`val`", "fun useKw(): Int = `val`(1)"],
    );

    // Kotlin member import when name is shared with another overload keeps old and adds new.
    let shared_kt = "\
package p;
public class Ops {
    public static int shared(int x) { return x; }
    public static int shared(String s) { return s.length(); }
}
// file: q/Use.kt
package q
import p.Ops.shared
fun useBoth(): Int = shared(1) + shared(\"hi\")";
    assert_changes(
        "p/Ops.java",
        shared_kt,
        "shared(int",
        &[("name", "fromInt")],
        &[
            "import p.Ops.shared\nimport p.Ops.fromInt",
            "fromInt(1) + shared(\"hi\")",
        ],
    );
}

// ---------------------------------------------------------------------------
// Part C: Type imports (`TypeWriter` + `import_edit`)
// ---------------------------------------------------------------------------

#[test]
fn type_imports_added_for_param_return_throws_and_default_value_types() {
    // Parameter, return, and throws types from another package each add imports.
    let source = "\
package p;
public class Service {
    public void run() { throw new RuntimeException(); }
}
// file: other/Tag.java
package other;
public class Tag {}
// file: other/Result.java
package other;
public class Result {}
// file: other/AppException.java
package other;
public class AppException extends Exception {}
// file: other/Defaults.java
package other;
public class Defaults {
    public static Tag empty() { return new Tag(); }
}
// file: q/Caller.java
package q;
import p.Service;
class Caller {
    void go(Service s) throws Exception { s.run(); }
}";
    assert_changes(
        "p/Service.java",
        source,
        "run()",
        &[
            ("return_type", "other.Result"),
            ("parameters", "other.Tag tag = other.Defaults.empty()"),
            ("throws", "other.AppException"),
        ],
        &[
            "import other.AppException;",
            "import other.Result;",
            "import other.Tag;",
            "public Result run(Tag tag) throws AppException",
            "import other.Defaults;",
            "s.run(Defaults.empty());",
        ],
    );
}

#[test]
fn type_imports_avoids_duplicates_java_lang_same_package_and_wildcards() {
    // Already imported, `java.lang.*`, same-package, and wildcard-imported types.
    let source = "\
package p;
import other.Tag;
public class Service {
    public void f() {}
}
// file: other/Tag.java
package other;
public class Tag {}
// file: other/Extra.java
package other;
public class Extra {}
// file: p/Peer.java
package p;
public class Peer {}
// file: q/WildcardSub.java
package q;
import other.*;
import p.Service;
public class WildcardSub extends Service {
    @Override
    public void f() {}
}";
    let rendered = super::apply_answers(
        "p/Service.java",
        source,
        "f()",
        &[(
            "parameters",
            "other.Tag t = null, other.Extra e = null, p.Peer peer = null, String s = \"\"",
        )],
    )
    .expect("type imports");

    // `other.Tag` was already imported in `p/Service.java` -> still imported exactly once.
    assert_eq!(
        rendered.matches("import other.Tag;").count(),
        1,
        "duplicate import other.Tag:\n{rendered}"
    );
    // `other.Extra` is newly imported in `p/Service.java`, but NOT in `q/WildcardSub.java` (wildcard).
    assert_eq!(
        rendered.matches("import other.Extra;").count(),
        1,
        "expected exactly one import other.Extra:\n{rendered}"
    );
    // `java.lang.String` is never imported.
    assert!(!rendered.contains("import java.lang.String;"), "{rendered}");
    // Same-package `p.Peer` is NOT imported in `p/Service.java`, only in `q/WildcardSub.java`.
    assert_eq!(
        rendered.matches("import p.Peer;").count(),
        1,
        "same-package type should only be imported in q/WildcardSub.java:\n{rendered}"
    );
}

#[test]
fn type_imports_qualifies_on_simple_name_conflict() {
    // `p/Service.java` already imports `a.Box`; adding `b.Box` must qualify `b.Box`
    // rather than adding a conflicting `import b.Box;`.
    let source = "\
package p;
import a.Box;
public class Service {
    Box existing;
    public void f() {}
}
// file: a/Box.java
package a;
public class Box {}
// file: b/Box.java
package b;
public class Box {}";
    assert_changes_with_absent(
        "p/Service.java",
        source,
        "f()",
        &[("parameters", "b.Box second = null")],
        &["import a.Box;", "public void f(b.Box second)"],
        &["import b.Box;"],
    );
}
