// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Postfix templates (SPC-0300): after `.` on a Kotlin expression, the items
//! that wrap the expression written before the dot, such as `expr.let { }`,
//! `if (expr) { }` and `val name = expr`.

use rowan::{TextRange, TextSize};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{TypeId, WellKnownType};
use vlie_type_model::Nullability;

use super::receiver::Value;
use super::{CompletionItem, CompletionKind, Site, simple_item};

/// The score of the first postfix item. It is below the score any member can
/// reach, so the items rank after the real members whatever the typed
/// prefix, and each later template ranks below the one before it.
const FIRST_SCORE: i32 = -1_000;

/// What a template needs of the receiver to be offered.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Needs {
    /// Any expression.
    Any,
    /// A `Boolean` that is not null.
    Boolean,
    /// A value `for` can loop over, that is not null.
    Iterable,
}

/// One postfix template. `{}` stands for the receiver expression and `$0`,
/// `${N:name}` for snippet tab stops.
struct Template {
    label: &'static str,
    needs: Needs,
    snippet: &'static str,
    /// The text for a client without snippets, where no tab stop exists.
    plain: &'static str,
}

/// The templates, in the order they rank (REQ-9340).
const TEMPLATES: [Template; 7] = [
    Template {
        label: "let",
        needs: Needs::Any,
        snippet: "{}.let { $0 }",
        plain: "{}.let {  }",
    },
    Template {
        label: "also",
        needs: Needs::Any,
        snippet: "{}.also { $0 }",
        plain: "{}.also {  }",
    },
    Template {
        label: "apply",
        needs: Needs::Any,
        snippet: "{}.apply { $0 }",
        plain: "{}.apply {  }",
    },
    Template {
        label: "if",
        needs: Needs::Boolean,
        snippet: "if ({}) {\n    $0\n}",
        plain: "if ({}) {\n    \n}",
    },
    Template {
        label: "for",
        needs: Needs::Iterable,
        snippet: "for (${1:item} in {}) {\n    $0\n}",
        plain: "for (item in {}) {\n    \n}",
    },
    Template {
        label: "val",
        needs: Needs::Any,
        snippet: "val ${1:name} = {}$0",
        plain: "val name = {}",
    },
    Template {
        label: "return",
        needs: Needs::Any,
        snippet: "return {}$0",
        plain: "return {}",
    },
];

/// What the receiver is, as far as the templates need to know.
pub(super) struct Subject<'a, 'db> {
    /// The class of the receiver's value.
    pub owner: TypeId<'db>,
    /// The value itself, where the receiver stands for one.
    pub value: Option<&'a Value<'db>>,
}

impl<'db> Subject<'_, 'db> {
    fn satisfies(&self, site: &Site<'db>, needs: Needs) -> bool {
        let db = site.access.db;
        if needs == Needs::Any {
            return true;
        }
        // A receiver without an inferred type can be null and can be of any
        // type, so `if` and `for` wait for one.
        let Some(Value {
            func: Some(func),
            expr: Some(expr),
            ty,
            ..
        }) = self.value
        else {
            return false;
        };
        ty.nullability(db) != Nullability::Nullable
            && match needs {
                Needs::Any => true,
                Needs::Boolean => self.owner.is(db, WellKnownType::KotlinBoolean),
                Needs::Iterable => {
                    let inference = vlie_inference_bodies::inference(db, *func);
                    vlie_inference_bodies::for_loop_takes(db, *func, &inference, *expr, *ty)
                }
            }
    }
}

/// The postfix items after the `.` token `dot` that `matches` accepts by
/// name, for the receiver expression before it. Accepting one deletes the
/// receiver and the dot, which end at `typed`, where the typed prefix
/// starts, and replaces the prefix with the template text, so the text edit
/// stays on the cursor's line however many lines the receiver spans.
pub(super) fn items<'db>(
    site: &Site<'db>,
    source: &str,
    dot: &SyntaxToken,
    receiver: &SyntaxNode,
    value: &Subject<'_, 'db>,
    typed: TextSize,
    matches: impl Fn(&str) -> bool,
) -> Vec<CompletionItem> {
    let Some((start, written)) = written_expression(source, receiver, dot) else {
        return Vec::new();
    };
    let remove = TextRange::new(start, typed);
    let escaped = escape(written);
    TEMPLATES
        .iter()
        .filter(|template| matches(template.label) && value.satisfies(site, template.needs))
        .zip(0..)
        .map(|(template, rank)| CompletionItem {
            snippet: Some(template.snippet.replace("{}", &escaped)),
            insert: Some(template.plain.replace("{}", written)),
            remove: Some(remove),
            stub: None,
            score: FIRST_SCORE - rank,
            ..simple_item(template.label.to_owned(), CompletionKind::Snippet)
        })
        .collect()
}

/// The start of `receiver` and its text, without the trivia around it, when
/// it ends where the dot starts or before it.
fn written_expression<'a>(
    source: &'a str,
    receiver: &SyntaxNode,
    dot: &SyntaxToken,
) -> Option<(TextSize, &'a str)> {
    let mut tokens = receiver
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| !token.kind().is_trivia());
    let first = tokens.next()?;
    let last = tokens.last().unwrap_or_else(|| first.clone());
    let start = first.text_range().start();
    let end = last.text_range().end();
    if end > dot.text_range().start() {
        return None;
    }
    let written = source.get(usize::from(start)..usize::from(end))?;
    // A receiver and its dot on different lines would swallow the lines
    // between them.
    (!source[usize::from(end)..usize::from(dot.text_range().start())].contains('\n'))
        .then_some((start, written))
}

/// `text` as snippet text, where `\`, `$` and `}` stand for themselves.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '$' | '}') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use vlie_core::Language;
    use vlie_salsa::TestDb;

    use super::super::tests::{end_of, labels};
    use super::super::{CompletionItem, CompletionKind, Completions, completion};

    const TEMPLATE_LABELS: [&str; 7] = ["let", "also", "apply", "if", "for", "val", "return"];

    fn complete_at(text: &str, site: &str) -> (Completions, String) {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/A.kt", text, Language::Kotlin);
        db.seal_workspace();
        (
            completion(db.db(), file, end_of(text, site)),
            text.to_owned(),
        )
    }

    fn postfix(found: &Completions) -> Vec<&CompletionItem> {
        found
            .items
            .iter()
            .filter(|item| item.kind == CompletionKind::Snippet)
            .collect()
    }

    /// The text `text` has once `item` is accepted at `site`.
    fn accepted(found: &Completions, text: &str, label: &str, plain: bool) -> String {
        let item = found
            .items
            .iter()
            .find(|item| item.label == label && item.kind == CompletionKind::Snippet)
            .unwrap_or_else(|| panic!("no postfix item {label}: {:?}", labels(found)));
        let remove = item.remove.expect("a postfix item deletes the expression");
        assert_eq!(remove.end(), found.replace.start());
        let inserted = if plain {
            item.insert.clone().unwrap()
        } else {
            item.snippet.clone().unwrap()
        };
        // The prefix edit comes later in the text, so it applies first.
        let mut out = text.to_owned();
        out.replace_range(
            usize::from(found.replace.start())..usize::from(found.replace.end()),
            &inserted,
        );
        out.replace_range(
            usize::from(remove.start())..usize::from(found.replace.start()),
            "",
        );
        out
    }

    /// REQ-9340: after `.` on a Boolean, each template replaces the
    /// expression, the dot and the typed prefix.
    #[test]
    fn each_template_replaces_the_expression_and_the_item() {
        let text = "class Box(val done: Boolean) {
    fun run(items: List<String>, flag: Boolean) {
        flag.
    }
}";
        let (found, text) = complete_at(text, "flag.");
        let offered: Vec<&str> = postfix(&found).iter().map(|i| i.label.as_str()).collect();
        assert_eq!(offered, ["let", "also", "apply", "if", "val", "return"]);
        let edit = |label| accepted(&found, &text, label, false);
        assert!(
            edit("let").contains("        flag.let { $0 }\n"),
            "{}",
            edit("let")
        );
        assert!(edit("also").contains("flag.also { $0 }"));
        assert!(edit("apply").contains("flag.apply { $0 }"));
        assert!(
            edit("if").contains("        if (flag) {\n    $0\n}\n"),
            "{}",
            edit("if")
        );
        assert!(edit("val").contains("        val ${1:name} = flag$0\n"));
        assert!(edit("return").contains("        return flag$0\n"));
        let plain = accepted(&found, &text, "val", true);
        assert!(plain.contains("val name = flag\n"), "{plain}");
    }

    /// REQ-9340: `for` is offered for an iterable receiver only, and `if`
    /// for a Boolean one only.
    #[test]
    fn if_and_for_follow_the_receiver_type() {
        let text = "fun first(items: Array<String>) {
    items.
}
fun second(count: Int) {
    count.
}
fun third(name: String?) {
    name.
}
fun fourth(flag: Boolean?) {
    flag.
}";
        for (site, expected) in [
            (
                "items.",
                vec!["let", "also", "apply", "for", "val", "return"],
            ),
            ("count.\n", vec!["let", "also", "apply", "val", "return"]),
            ("name.\n", vec!["let", "also", "apply", "val", "return"]),
            ("flag.\n", vec!["let", "also", "apply", "val", "return"]),
        ] {
            let (found, _) = complete_at(text, site);
            let offered: Vec<&str> = postfix(&found).iter().map(|i| i.label.as_str()).collect();
            assert_eq!(offered, expected, "{site}");
        }
        let (found, text) = complete_at(text, "items.\n");
        assert!(
            accepted(&found, &text, "for", false).contains("for (${1:item} in items) {\n    $0\n}")
        );
    }

    /// REQ-9340: the items rank after every real member, and a typed prefix
    /// keeps only the templates it matches.
    #[test]
    fn templates_rank_after_members_and_follow_the_prefix() {
        let text = "class Box(val value: Int) {
    fun run(box: Box, other: Box) {
        box.
    }
    fun second(box: Box, other: Box) {
        other.v
    }
    fun third(box: Box) {
        box.le
    }
}";
        let (found, _) = complete_at(text, "box.\n");
        let first = found
            .items
            .iter()
            .position(|item| item.kind == CompletionKind::Snippet)
            .expect("templates are offered");
        assert!(
            first > 0
                && found.items[first..]
                    .iter()
                    .all(|i| i.kind == CompletionKind::Snippet)
        );
        assert!(
            found.items[..first]
                .iter()
                .all(|i| i.score > found.items[first].score)
        );
        assert!(postfix(&found).len() == 5);

        let (found, text) = complete_at(text, "other.v");
        assert_eq!(
            postfix(&found)
                .iter()
                .map(|i| &*i.label)
                .collect::<Vec<_>>(),
            ["val"]
        );
        assert!(accepted(&found, &text, "val", false).contains("val ${1:name} = other$0\n"));

        let (found, _) = complete_at(&text, "box.le");
        assert_eq!(
            postfix(&found)
                .iter()
                .map(|i| &*i.label)
                .collect::<Vec<_>>(),
            ["let"]
        );
    }

    /// REQ-9340: templates are offered after `.` only, in Kotlin only, and
    /// a receiver text is escaped as snippet text.
    #[test]
    fn templates_stay_in_kotlin_after_a_dot() {
        let text = "class Box(val value: Int) {
    fun run(box: Box?) {
        box?.
    }
    fun second() {
        Box.
    }
    fun third() {
        val a = 1
        val s = \"$a}\".
    }
}";
        for site in ["box?.", "Box.\n"] {
            let (found, _) = complete_at(text, site);
            assert!(postfix(&found).is_empty(), "{site}");
        }
        let (found, text) = complete_at(text, "\"$a}\".");
        assert!(accepted(&found, &text, "return", false).contains("return \"\\$a\\}\"$0"));
        assert!(accepted(&found, &text, "return", true).contains("return \"$a}\"\n"));

        let java = "class A { void run(String s) { s. } }";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/A.java", java, Language::Java);
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(java, "s."));
        assert!(postfix(&found).is_empty());
        assert!(TEMPLATE_LABELS.iter().all(|l| !labels(&found).contains(l)));
    }

    /// REQ-9340: `for` follows what a Kotlin `for` loops over: a type with
    /// `operator fun iterator()`, declared or inherited, and the standard types
    /// the loop reads through an extension. The sources declare the loop
    /// protocol as the Kotlin library does, so this needs no library.
    #[test]
    fn for_is_offered_for_what_a_loop_reads() {
        let collections = "package kotlin.collections
interface Iterator<out T> { operator fun next(): T\n operator fun hasNext(): Boolean }
interface Iterable<out T> { operator fun iterator(): Iterator<T> }
interface Map<K, out V> { interface Entry<out K, out V> }
operator fun <T> Iterator<T>.iterator(): Iterator<T> = this
operator fun <K, V> Map<out K, V>.iterator(): Iterator<Map.Entry<K, V>> = TODO()
";
        let text = "package kotlin.text
operator fun CharSequence.iterator(): Iterator<Char> = TODO()
";
        let source =
            "class Bag : Iterable<String> { override fun iterator(): Iterator<String> = TODO() }
open class Own { operator fun iterator(): Iterator<Int> = TODO() }
class Child : Own()
abstract class Pairs : Map<String, Int>
abstract class Cursor : Iterator<Int>
class Plain
class Unmarked { fun iterator(): Iterator<Int> = TODO() }
class Taking { operator fun iterator(step: Int): Iterator<Int> = TODO() }
class Half { operator fun hasNext(): Boolean = true\n fun next(): Int = 1 }
class OfHalf { operator fun iterator(): Half = Half() }
class Extended
fun Extended.iterator(): Iterator<Int> = TODO()
fun f(
    items: Iterable<Int>, bag: Bag, own: Own, child: Child, map: Map<String, Int>, pairs: Pairs,
    iterator: Iterator<Int>, cursor: Cursor, text: String, plain: Plain, unmarked: Unmarked,
    taking: Taking, half: OfHalf, extended: Extended,
) {
    VALUE.
}
";
        for (name, expected) in [
            ("items", true),
            ("bag", true),
            ("own", true),
            ("child", true),
            ("map", true),
            ("pairs", true),
            ("iterator", true),
            ("cursor", true),
            ("text", true),
            ("plain", false),
            ("unmarked", false),
            ("taking", false),
            ("half", false),
            ("extended", false),
        ] {
            let source = source.replace("VALUE", name);
            let mut db = TestDb::new();
            db.add_file_at("src/Collections.kt", collections, Language::Kotlin);
            db.add_file_at("src/Strings.kt", text, Language::Kotlin);
            let (file, _) = db.add_file_at("src/A.kt", &source, Language::Kotlin);
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(&source, &format!("    {name}.\n")));
            let offered: Vec<&str> = postfix(&found).iter().map(|i| i.label.as_str()).collect();
            assert!(offered.contains(&"let"), "{name}: {offered:?}");
            assert_eq!(offered.contains(&"for"), expected, "{name}: {offered:?}");
        }
    }

    /// REQ-9340: a receiver spanning lines still gives edits on the cursor's
    /// line: the prefix edit and a removal of the whole receiver.
    #[test]
    fn a_multi_line_receiver_is_removed_by_a_separate_edit() {
        let text = "class Chain { fun map(f: (Int) -> Int): Chain = this }
fun f(chain: Chain) {
    chain.map {
        it
    }.re
}
";
        let (found, text) = complete_at(text, "}.re");
        let edited = accepted(&found, &text, "return", false);
        assert!(
            edited.contains("    return chain.map {\n        it\n    \\}$0\n"),
            "{edited}"
        );
        let line = |at: rowan::TextSize| text[..usize::from(at)].matches('\n').count();
        assert_eq!(line(found.replace.start()), line(found.replace.end()));
    }

    /// REQ-9340: `super` isn't an expression, so no template wraps it.
    #[test]
    fn super_gets_no_template() {
        let text = "open class Base { fun go() {} }
class Child : Base() {
    fun run() {
        super.
    }
}
";
        let (found, _) = complete_at(text, "super.");
        assert!(postfix(&found).is_empty(), "{:?}", labels(&found));
    }

    /// REQ-9340: the templates stay at the end of a list that members fill
    /// up to the cap.
    #[test]
    fn templates_survive_the_result_cap() {
        let fields: String = (0..150)
            .map(|n| format!("    val field{n}: Int = 0\n"))
            .collect();
        let text = format!(
            "class Wide {{\n{fields}    fun run(wide: Wide) {{\n        wide.\n    }}\n}}\n"
        );
        let (found, _) = complete_at(&text, "wide.\n");
        assert_eq!(found.items.len(), 100);
        assert!(found.incomplete);
        let tail: Vec<&str> = found.items[95..].iter().map(|i| &*i.label).collect();
        assert_eq!(tail, ["let", "also", "apply", "val", "return"]);
        assert_eq!(postfix(&found).len(), 5);
    }
}
