// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Postfix templates (SPC-0300): after `.` on a Kotlin expression, the items
//! that wrap the expression written before the dot, such as `expr.let { }`,
//! `if (expr) { }` and `val name = expr`.

use rowan::{TextRange, TextSize};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{TypeId, WellKnownType};
use vlie_types::Nullability;

use super::{CompletionItem, CompletionKind, simple_item};
use crate::access::Access;
use crate::implementation::all_supertypes;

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
pub(super) struct Subject<'db> {
    /// The class of the receiver's value.
    pub owner: TypeId<'db>,
    /// Whether the receiver's type admits `null`.
    pub nullable: bool,
}

impl Subject<'_> {
    fn satisfies(&self, access: &Access<'_>, needs: Needs) -> bool {
        match needs {
            Needs::Any => true,
            Needs::Boolean => {
                !self.nullable && self.owner.is(access.db, WellKnownType::KotlinBoolean)
            }
            Needs::Iterable => !self.nullable && is_iterable(access, self.owner),
        }
    }
}

/// Whether `for` can loop over a value of class `owner`: an array, a
/// `Sequence`, or an `Iterable`.
fn is_iterable<'db>(access: &Access<'db>, owner: TypeId<'db>) -> bool {
    let db = access.db;
    let iterable = |tid: TypeId<'db>| {
        const ITERABLES: [WellKnownType; 12] = [
            WellKnownType::KotlinIterable,
            WellKnownType::KotlinMutableIterable,
            WellKnownType::JavaLangIterable,
            WellKnownType::KotlinArray,
            WellKnownType::KotlinBooleanArray,
            WellKnownType::KotlinByteArray,
            WellKnownType::KotlinShortArray,
            WellKnownType::KotlinCharArray,
            WellKnownType::KotlinIntArray,
            WellKnownType::KotlinLongArray,
            WellKnownType::KotlinFloatArray,
            WellKnownType::KotlinDoubleArray,
        ];
        ITERABLES.iter().any(|&known| tid.is(db, known))
            || tid.fqn(db).is_named("kotlin.sequences", &["Sequence"])
    };
    iterable(owner)
        || all_supertypes(db, access.view, owner)
            .into_iter()
            .any(iterable)
}

/// The postfix items after the `.` token `dot` that the typed `prefix`
/// matches, for the receiver expression before it. Each replaces the
/// receiver, the dot and the prefix, up to `end`.
pub(super) fn items<'db>(
    access: &Access<'db>,
    source: &str,
    dot: &SyntaxToken,
    receiver: &SyntaxNode,
    value: &Subject<'db>,
    end: TextSize,
    matches: impl Fn(&str) -> bool,
) -> Vec<CompletionItem> {
    let Some((start, written)) = written_expression(source, receiver, dot) else {
        return Vec::new();
    };
    let replace = TextRange::new(start, end);
    let escaped = escape(written);
    TEMPLATES
        .iter()
        .filter(|template| matches(template.label) && value.satisfies(access, template.needs))
        .zip(0..)
        .map(|(template, rank)| CompletionItem {
            snippet: Some(template.snippet.replace("{}", &escaped)),
            insert: Some(template.plain.replace("{}", written)),
            replace: Some(replace),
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
    // A receiver on another line than the dot would swallow the lines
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

/// Whether a receiver of `nullability` admits `null`.
pub(super) fn admits_null(nullability: Nullability) -> bool {
    nullability == Nullability::Nullable
}

#[cfg(test)]
mod tests {
    use rowan::TextSize;
    use vlie_common::Language;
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
        let range = item
            .replace
            .expect("a postfix item replaces the expression");
        let inserted = if plain {
            item.insert.clone().unwrap()
        } else {
            item.snippet.clone().unwrap()
        };
        let mut out = text.to_owned();
        out.replace_range(
            usize::from(range.start())..usize::from(range.end()),
            &inserted,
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
        val s = \"x\".
    }
}";
        for site in ["box?.", "Box.\n"] {
            let (found, _) = complete_at(text, site);
            assert!(postfix(&found).is_empty(), "{site}");
        }
        let (found, text) = complete_at(text, "\"x\".");
        assert!(accepted(&found, &text, "return", false).contains("return \"x\"$0"));

        let java = "class A { void run(String s) { s. } }";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/A.java", java, Language::Java);
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(java, "s."));
        assert!(postfix(&found).is_empty());
        assert!(TEMPLATE_LABELS.iter().all(|l| !labels(&found).contains(l)));
        let _ = TextSize::from(0);
    }
}
