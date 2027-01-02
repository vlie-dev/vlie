// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `postfix.rs`: exhaustive matrix of all 7 postfix templates,
//! exact `remove` and `replace` ranges, snippet tab stops vs plain text,
//! prefix filtering, complex receiver expressions, and edit application.

use rowan::{TextRange, TextSize};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::TestDb;

fn at_cursor(others: &[&str], text: &str) -> (String, Completions) {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    for other in others {
        db.add_kotlin(other);
    }
    let file = db.add_kotlin(&cleaned).0;
    db.seal_workspace();
    let found = completion(db.db(), file, offset);
    (cleaned, found)
}

fn snippets(found: &Completions) -> Vec<&CompletionItem> {
    found
        .items
        .iter()
        .filter(|i| i.kind == CompletionKind::Snippet)
        .collect()
}

fn snippet_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    snippets(found)
        .into_iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| {
            let names: Vec<_> = snippets(found).iter().map(|i| i.label.as_str()).collect();
            panic!("expected snippet {label:?} in {names:?}")
        })
}

fn apply_plain(source: &str, found: &Completions, label: &str) -> String {
    let item = snippet_named(found, label);
    let remove = item
        .remove
        .expect("postfix template must carry remove range");
    assert_eq!(
        remove.end(),
        found.replace.start(),
        "remove range must end where replace starts"
    );
    let mut out = source.to_owned();
    let insert = item.insert.as_deref().expect("plain insert text");
    out.replace_range(
        usize::from(remove.start())..usize::from(found.replace.end()),
        insert,
    );
    out
}

const KT_BUILTINS: &str = "package kotlin\n\
    class Boolean\n\
    class Int\n\
    interface Iterator<out T> { operator fun hasNext(): Boolean; operator fun next(): T }\n\
    interface Iterable<out T> { operator fun iterator(): Iterator<T> }\n\
    interface List<out T> : Iterable<T>";

#[test]
fn postfix_let_also_apply_val_return_exact_snippets_and_plain_edits() {
    let text = "class Box\nfun f(box: Box) {\n    box.|\n}";
    let (cleaned, found) = at_cursor(&[KT_BUILTINS], text);

    let expected_snippets = [
        ("let", "box.let { $0 }", "box.let {  }"),
        ("also", "box.also { $0 }", "box.also {  }"),
        ("apply", "box.apply { $0 }", "box.apply {  }"),
        ("val", "val ${1:name} = box$0", "val name = box"),
        ("return", "return box$0", "return box"),
    ];
    for (label, snip, plain) in expected_snippets {
        let item = snippet_named(&found, label);
        assert_eq!(item.snippet.as_deref(), Some(snip), "{label}");
        assert_eq!(item.insert.as_deref(), Some(plain), "{label}");
        let applied = apply_plain(&cleaned, &found, label);
        assert!(
            applied.contains(&format!("    {plain}\n")),
            "{label}: applied={applied:?}"
        );
    }
}

#[test]
fn postfix_if_template_exact_snippet_and_plain_edit_on_boolean() {
    let text = "fun f(ready: Boolean) {\n    ready.|\n}";
    let (cleaned, found) = at_cursor(&[KT_BUILTINS], text);
    let item = snippet_named(&found, "if");
    assert_eq!(item.snippet.as_deref(), Some("if (ready) {\n    $0\n}"));
    assert_eq!(item.insert.as_deref(), Some("if (ready) {\n    \n}"));
    let applied = apply_plain(&cleaned, &found, "if");
    assert!(applied.contains("if (ready) {\n    \n}"), "{applied:?}");
}

#[test]
fn postfix_for_template_exact_snippet_and_plain_edit_on_iterable() {
    let text = "class Iter {\n\
        operator fun hasNext(): Boolean = false\n\
        operator fun next(): Int = 0\n\
    }\n\
    class Bag {\n\
        operator fun iterator(): Iter = Iter()\n\
    }\n\
    fun f(bag: Bag) {\n\
        bag.|\n\
    }";
    let (cleaned, found) = at_cursor(&[KT_BUILTINS], text);
    let item = snippet_named(&found, "for");
    assert_eq!(
        item.snippet.as_deref(),
        Some("for (${1:item} in bag) {\n    $0\n}")
    );
    assert_eq!(item.insert.as_deref(), Some("for (item in bag) {\n    \n}"));
    let applied = apply_plain(&cleaned, &found, "for");
    assert!(
        applied.contains("for (item in bag) {\n    \n}"),
        "{applied:?}"
    );
}

#[test]
fn postfix_prefix_filtering_matches_only_selected_templates_and_tracks_ranges() {
    let cases = [
        ("box.le|", &["let"][..]),
        ("box.als|", &["also"][..]),
        ("box.ap|", &["apply"][..]),
        ("box.va|", &["val"][..]),
        ("box.ret|", &["return"][..]),
    ];
    for (expr, expected) in cases {
        let text = format!("class Box\nfun f(box: Box) {{\n    {expr}\n}}");
        let (cleaned, found) = at_cursor(&[KT_BUILTINS], &text);
        let got: Vec<&str> = snippets(&found).iter().map(|i| i.label.as_str()).collect();
        assert_eq!(got, expected, "{expr}");

        let item = snippet_named(&found, expected[0]);
        let remove = item.remove.expect("remove range");
        assert_eq!(
            &cleaned[usize::from(remove.start())..usize::from(remove.end())],
            "box."
        );
        let typed_suffix = expr.split('.').nth(1).unwrap().trim_end_matches('|');
        assert_eq!(
            &cleaned[usize::from(found.replace.start())..usize::from(found.replace.end())],
            typed_suffix
        );
        assert_eq!(remove.end(), found.replace.start());
    }
}

#[test]
fn postfix_handles_chained_call_and_parenthesized_receiver_expressions() {
    let chain = "class Leaf\n\
        class Node { fun next(): Leaf = Leaf() }\n\
        fun f(n: Node) {\n\
            n.next().|\n\
        }";
    let (cleaned_chain, found_chain) = at_cursor(&[KT_BUILTINS], chain);
    let applied_chain = apply_plain(&cleaned_chain, &found_chain, "val");
    assert!(
        applied_chain.contains("val name = n.next()"),
        "{applied_chain:?}"
    );

    let paren = "class Box\n\
        fun f(b: Box) {\n\
            (b).|\n\
        }";
    let (cleaned_paren, found_paren) = at_cursor(&[KT_BUILTINS], paren);
    let applied_paren = apply_plain(&cleaned_paren, &found_paren, "return");
    assert!(applied_paren.contains("return (b)"), "{applied_paren:?}");
}

#[test]
fn postfix_remove_range_excludes_leading_whitespace_on_line() {
    let text = "class Box\nfun f(box: Box) {\n        box.|\n}";
    let (cleaned, found) = at_cursor(&[KT_BUILTINS], text);
    let item = snippet_named(&found, "let");
    let remove = item.remove.expect("remove range");
    let box_start = TextSize::from(cleaned.find("box.").unwrap() as u32);
    let dot_end = box_start + TextSize::of("box.");
    assert_eq!(remove, TextRange::new(box_start, dot_end));
}

#[test]
fn postfix_if_and_for_not_offered_on_unrelated_class_receiver() {
    let text = "class Plain\nfun f(p: Plain) {\n    p.|\n}";
    let (_, found) = at_cursor(&[KT_BUILTINS], text);
    let names: Vec<&str> = snippets(&found).iter().map(|i| i.label.as_str()).collect();
    assert!(!names.contains(&"if"), "{names:?}");
    assert!(!names.contains(&"for"), "{names:?}");
    assert_eq!(names, ["let", "also", "apply", "val", "return"]);
}

#[test]
fn postfix_scores_strictly_decrease_in_template_order() {
    let text = "fun f(flag: Boolean) {\n    flag.|\n}";
    let (_, found) = at_cursor(&[KT_BUILTINS], text);
    let snips = snippets(&found);
    assert!(snips.len() >= 6);
    for pair in snips.windows(2) {
        assert!(
            pair[0].score > pair[1].score,
            "template {} ({}) must outscore {} ({})",
            pair[0].label,
            pair[0].score,
            pair[1].label,
            pair[1].score
        );
    }
}
