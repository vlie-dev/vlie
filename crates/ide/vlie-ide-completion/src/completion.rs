// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The completion engine (SPC-0300): context, candidates, scoring and
//! import on accept.
//!
//! The context comes from the tree around the cursor: a member access, a
//! method reference, an annotation, an import, a type position or a plain
//! name. Each context gathers its own candidates, which the scoring table
//! of SPC-0300 ranks. A plain name ranks by locality group first; within a
//! group, and in every other context, the expected type comes first, then
//! locality and how the name matches the typed prefix, less a deprecation or
//! `Object` penalty. A type that isn't imported carries the import edit.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::significant_token_before;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile, VlieDatabase};
use vlie_type_model::Type;

use crate::access::Access;
use crate::navigation::NavTarget;
use crate::symbol::SymbolId;

mod callables;
mod context;
mod cursor;
mod cursor_token;
mod expected;
mod implicit;
mod imports;
mod items;
mod library_types;
mod members;
mod named_arguments;
mod names;
mod overrides;
mod postfix;
mod ranking;
mod receiver;
mod request;
mod syntax;
mod top_level;
mod types;
mod unlowered;

pub use self::overrides::{OverrideInsertion, override_insertion};

use self::cursor::CursorSyntax;
use self::cursor_token::{CursorToken, cursor_token, doc_tags, typed_prefix};
use self::imports::Imports;
use self::items::{member_item, method_snippet, schema_items, simple_item};
use self::members::members;
use self::ranking::name_score;
use self::receiver::declared_class;
use self::request::{Request, Typed};

/// What a completion item inserts.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompletionKind {
    /// A method.
    Method,
    /// A top-level function.
    Function,
    /// A field.
    Field,
    /// A Kotlin property.
    Property,
    /// A local variable.
    Variable,
    /// A parameter.
    Parameter,
    /// A class or an object.
    Class,
    /// An interface.
    Interface,
    /// A Kotlin typealias.
    TypeAlias,
    /// An enum class.
    Enum,
    /// An enum constant.
    EnumMember,
    /// A package name.
    Module,
    /// A keyword.
    Keyword,
    /// A template that rewrites the expression before the cursor.
    Snippet,
}

/// One completion candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompletionItem {
    /// The name the list shows and the text it inserts.
    pub label: SmolStr,
    /// What the candidate is.
    pub kind: CompletionKind,
    /// The candidate's type or signature, short.
    pub detail: Option<String>,
    /// A snippet with a tab stop per parameter, for a client that takes
    /// snippets (REQ-8776).
    pub snippet: Option<String>,
    /// The qualified name of a type to import when the item is accepted
    /// (REQ-8355).
    pub import: Option<SmolStr>,
    /// The text to insert in place of the label, such as a qualified name
    /// when an import would clash with one the file has (REQ-1349).
    pub insert: Option<String>,
    /// Annotated `@Deprecated`.
    pub deprecated: bool,
    /// The declaration, for lazy documentation on resolve.
    pub target: Option<NavTarget>,
    /// The type or member the candidate names, for its usage counts and its
    /// lazy documentation (ADR-0455).
    pub symbol: Option<SymbolId>,
    /// The text before the typed prefix that accepting the item deletes, for
    /// a postfix template that rewrites the expression and the dot it
    /// follows (REQ-9340). It ends where `Completions::replace` starts.
    pub remove: Option<TextRange>,
    /// The declaration an override stub inserts, which [`override_insertion`]
    /// lays out; `insert` and `snippet` hold it under the default settings.
    pub stub: Option<Box<crate::member_stub::MemberStub>>,
    /// The rank, higher first.
    pub score: i32,
}

/// The completions at one position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completions {
    /// The candidates, best first.
    pub items: Vec<CompletionItem>,
    /// The typed prefix every item replaces; a postfix template also deletes
    /// its item's `remove` range before it.
    pub replace: TextRange,
    /// Whether more candidates matched than the list holds, so typing more
    /// should ask again.
    pub incomplete: bool,
}

/// What the candidates of one request are gathered for.
struct Site<'db> {
    access: Access<'db>,
    expected: Option<Type<'db>>,
    /// The members whose match with `expected` the ranking tells.
    untyped: expected::Untyped<'db>,
}

/// One inline suggestion: the text that replaces `replace`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSuggestion {
    /// The typed prefix the text replaces.
    pub replace: TextRange,
    /// The whole text, the prefix included.
    pub text: String,
}

/// The inline suggestion `found` gives: the candidate it ranks first
/// (REQ-9836), as plain text. Nothing is suggested before a prefix is typed,
/// because a suggestion at every stop of the cursor would cover the code being
/// read; when the top two candidates tie, because the first is then no better
/// a guess than the second; or when the first needs an import, which accepting
/// inline text doesn't add.
pub fn inline_suggestion(found: Completions) -> Option<InlineSuggestion> {
    if found.replace.is_empty() {
        return None;
    }
    // A template rewrites more than the typed prefix, which inline text
    // can't.
    // Nor can it lay out a declaration.
    let mut ranked = found
        .items
        .into_iter()
        .filter(|i| i.remove.is_none() && i.stub.is_none());
    let first = ranked.next()?;
    if ranked
        .next()
        .is_some_and(|second| second.score == first.score)
        || first.import.is_some()
    {
        return None;
    }
    Some(InlineSuggestion {
        replace: found.replace,
        text: first.insert.unwrap_or_else(|| first.label.to_string()),
    })
}

/// The completions at `offset` in `file`.
///
/// A panic while gathering candidates is logged and answers an empty
/// incomplete list; a Salsa cancellation still unwinds to the request.
pub fn completion(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Completions {
    guarded(db, offset, || gather(db, file, offset))
}

/// Run `work`, answering an empty incomplete list at `offset` when it
/// panics. A `salsa::Cancelled` unwinds on: a `PropagatedPanic` is a panic on
/// another thread unless the revision was cancelled, which the probe tells.
fn guarded(db: &dyn Db, offset: TextSize, work: impl FnOnce() -> Completions) -> Completions {
    // `AssertUnwindSafe`: `work` reads the database and builds a fresh value;
    // Salsa releases a query an unwind leaves and re-executes it later.
    match vlie_runtime::isolation::catch(std::panic::AssertUnwindSafe(work)) {
        Ok(found) => found,
        Err(payload) => {
            match payload.downcast_ref::<salsa::Cancelled>() {
                Some(salsa::Cancelled::PropagatedPanic) => {
                    if db.has_stale_load() {
                        std::panic::resume_unwind(payload);
                    }
                    db.unwind_if_revision_cancelled();
                }
                Some(_) => std::panic::resume_unwind(payload),
                None => {}
            }
            tracing::warn!("completion panicked and answered an empty list");
            nothing(offset, true)
        }
    }
}

/// No candidate at `offset`.
fn nothing(offset: TextSize, incomplete: bool) -> Completions {
    Completions {
        items: Vec::new(),
        replace: TextRange::empty(offset),
        incomplete,
    }
}

fn gather(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Completions {
    #[cfg(test)]
    tests::inject_panic();
    let level = db.availability();
    if level == AvailabilityLevel::Lexical {
        return nothing(offset, true);
    }
    let partial = level < AvailabilityLevel::FullSemantic;
    if !file.content(db).is_char_boundary(usize::from(offset)) {
        return nothing(offset, partial);
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let kotlin = file.language(db) != Language::Java;
    let lexed = vlie_parse_queries::queries::lexed(db, file);
    match cursor_token(&root, offset, &lexed) {
        CursorToken::Code => {}
        CursorToken::Text => return nothing(offset, partial),
        CursorToken::Tag {
            typed,
            replace,
            tags,
        } => {
            return Completions {
                incomplete: partial,
                ..doc_tags(&typed, replace, tags)
            };
        }
    }
    let (prefix, replace) = typed_prefix(&root, offset);
    let before = significant_token_before(&root, replace.start());
    if partial {
        return syntax::syntax_candidates(db, &root, before.as_ref(), kotlin, &prefix, replace);
    }
    let cursor = CursorSyntax::new(&root, &parse, &lexed, replace);
    Request::new(
        db,
        file,
        &root,
        before,
        &cursor,
        Typed::new(prefix, replace),
    )
    .completions()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use vlie_salsa::TestDb;

    use super::ranking::{GATHERED, LIMIT, rank_candidates};
    use super::*;
    use crate::implementation::class_of;

    thread_local! {
        static PANIC_IN_GATHER: Cell<bool> = const { Cell::new(false) };
    }

    /// Panics when the running test asked `gather` to, standing in for a
    /// candidate provider that breaks.
    pub(super) fn inject_panic() {
        if PANIC_IN_GATHER.with(Cell::get) {
            panic!("injected provider panic");
        }
    }

    #[test]
    fn a_panicking_provider_makes_completion_answer_an_empty_list() {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/A.java", "class A {}", Language::Java);
        db.seal_workspace();
        let offset = TextSize::from(3);
        PANIC_IN_GATHER.with(|flag| flag.set(true));
        let found = completion(db.db(), file, offset);
        PANIC_IN_GATHER.with(|flag| flag.set(false));
        assert!(found.items.is_empty());
        assert!(found.incomplete);
        assert_eq!(found.replace, TextRange::empty(offset));
    }

    #[test]
    fn a_propagated_panic_without_a_pending_write_answers_an_empty_list() {
        let db = TestDb::new();
        let found = guarded(db.db(), TextSize::from(0), || {
            std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
        });
        assert!(found.items.is_empty());
        assert!(found.incomplete);
    }

    #[test]
    fn a_propagated_panic_during_a_pending_write_unwinds() {
        use salsa::Database;

        let mut db = vlie_salsa::VlieDatabase::new();
        let snapshot = db.clone();
        let writer = std::thread::spawn(move || db.trigger_cancellation());
        // This read-only probe leaves no partial state. Holding the snapshot
        // keeps the write pending until the check finishes.
        while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            snapshot.unwind_if_revision_cancelled();
        }))
        .is_ok()
        {
            std::thread::yield_now();
        }
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            guarded(&snapshot, TextSize::from(0), || {
                std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
            })
        }));
        drop(snapshot);
        writer.join().unwrap();
        let payload = caught.expect_err("the cancelled revision unwinds");
        assert!(payload.is::<salsa::Cancelled>());
    }

    #[test]
    fn a_propagated_panic_during_a_stale_lazy_load_unwinds() {
        let db = vlie_salsa::VlieDatabase::new();
        db.mark_stale_load();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            guarded(&db, TextSize::from(0), || {
                std::panic::resume_unwind(Box::new(salsa::Cancelled::PropagatedPanic))
            })
        }));
        let payload = caught.expect_err("a stale lazy load must unwind as cancellation");
        assert!(payload.is::<salsa::Cancelled>());
    }

    pub(super) fn end_of(text: &str, needle: &str) -> TextSize {
        TextSize::from((text.find(needle).unwrap() + needle.len()) as u32)
    }

    pub(super) fn labels(found: &Completions) -> Vec<&str> {
        found.items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn a_panic_while_completing_answers_an_empty_list() {
        let db = TestDb::new();
        let offset = TextSize::from(3);
        let found = guarded(db.db(), offset, || panic!("provider broke"));
        assert!(found.items.is_empty());
        assert!(found.incomplete);
        assert_eq!(found.replace, TextRange::empty(offset));
    }

    #[test]
    fn a_cancellation_while_completing_still_unwinds() {
        let db = TestDb::new();
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            guarded(db.db(), TextSize::from(0), || {
                std::panic::resume_unwind(Box::new(salsa::Cancelled::PendingWrite))
            })
        }));
        let payload = caught.expect_err("the cancellation unwinds");
        assert!(payload.is::<salsa::Cancelled>());
    }

    #[test]
    fn a_nested_call_ranks_the_second_arguments_expected_type_first() {
        let java = "class Choice {} class Other {}
            class A {
                Choice valueGood;
                Other value;
                int first(int a, int b) { return a; }
                void choose(int first, Choice second) {}
                void run() { choose(first(0, 0), valueGood) }
            }";
        let kotlin = "class Choice
            class Other
            class A {
                val valueGood: Choice = Choice()
                val value: Other = Other()
                fun first(a: Int, b: Int): Int = a
                fun choose(first: Int, second: Choice) {}
                fun run() { choose(first(0, 0), valueGood) }
            }";
        for (language, text) in [(Language::Java, java), (Language::Kotlin, kotlin)] {
            let mut db = TestDb::new();
            let (file, _) = db.add_file_lang(text, language);
            db.seal_workspace();
            let offset = end_of(text, "first(0, 0), value");
            let parse = vlie_parse_queries::queries::full_cst(db.db(), file);
            let root = parse.cst();
            let (_, replace) = typed_prefix(&root, offset);
            let tokens = vlie_parse_queries::queries::lexed(db.db(), file);
            let syntax = CursorSyntax::new(&root, &parse, &tokens, replace);
            let access = Access::at(db.db(), file, &root, replace.start());
            let inferred = expected::expected_from_cursor(&access, &syntax, replace.start());
            let expected = inferred
                .and_then(|ty| class_of(db.db(), ty))
                .unwrap_or_else(|| {
                    panic!("{language:?}: expected the second parameter's class, got {inferred:?}")
                });
            assert_eq!(
                expected.fqn(db.db()).class_path.last().map(SmolStr::as_str),
                Some("Choice")
            );
            let found = completion(db.db(), file, offset);
            assert_eq!(
                found.replace,
                TextRange::new(offset - TextSize::of("value"), offset)
            );
            let names = labels(&found);
            assert_eq!(names.first(), Some(&"valueGood"), "{language:?}: {names:?}");
            assert!(names.contains(&"value"), "{language:?}: {names:?}");

            let unresolved = text.replace("choose(first(0, 0)", "missing(first(0, 0)");
            db.set_file_text(file, &unresolved);
            let offset = end_of(&unresolved, "first(0, 0), value");
            let found = completion(db.db(), file, offset);
            assert_eq!(labels(&found).first(), Some(&"value"), "{language:?}");
        }
    }

    #[test]
    fn nameless_kotlin_snippet_omits_platform_markers() {
        let ty = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("String"));
        assert_eq!(
            method_snippet("put", &[(None, ty)], true),
            "put(${1:String})$0"
        );
    }

    pub(super) use vlie_service_tests::test_jar::classpath_of;

    /// REQ-1347: the 1,000 gathered candidates are the best ranked, not the
    /// first enumerated. Items gathered in rising order of score lose their
    /// lowest, and the statement keywords the cut would drop stay.
    #[test]
    fn ranking_keeps_the_best_gathered_candidates_in_any_order() {
        let items = |count: i32| -> Vec<CompletionItem> {
            (0..count)
                .map(|n| CompletionItem {
                    score: n,
                    ..simple_item(format!("n{n:04}"), CompletionKind::Class)
                })
                .collect()
        };
        let (required, ranked) = rank_candidates(items(1_200), false, false);
        assert!(required.is_empty());
        assert_eq!(ranked.len(), GATHERED);
        assert_eq!(ranked[0].score, 1_199);
        assert_eq!(ranked[GATHERED - 1].score, 200);

        let mut gathered = items(1_200);
        gathered.push(simple_item("return".to_owned(), CompletionKind::Keyword));
        let (required, ranked) = rank_candidates(gathered, true, false);
        assert_eq!(required.len(), 1);
        assert_eq!(ranked.len(), GATHERED - 1);
        assert_eq!(ranked[0].score, 1_199);
    }

    /// REQ-1347: a keyword, enumerated after more than 1,000 matching
    /// classpath types, still leads the list.
    #[test]
    fn a_keyword_gathered_last_survives_a_flood_of_classpath_types() {
        let text = "package q;\nclass A { int f() { return th } }";
        let names: Vec<String> = (0..1_500).map(|n| format!("z/Th{n:04}")).collect();
        let entries: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        let _jar = classpath_of(&mut db, &entries);
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "return th"));
        assert_eq!(found.items.len(), LIMIT);
        assert!(found.incomplete);
        assert_eq!(found.items[0].label, "this");
    }
}

#[cfg(test)]
mod cursor_token_tests;
#[cfg(test)]
mod expected_tests;
#[cfg(test)]
mod library_types_tests;
