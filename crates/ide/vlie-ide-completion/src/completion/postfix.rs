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
    pub(super) owner: TypeId<'db>,
    /// The value itself, where the receiver stands for one.
    pub(super) value: Option<&'a Value<'db>>,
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
