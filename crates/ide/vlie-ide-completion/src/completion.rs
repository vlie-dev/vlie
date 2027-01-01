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
    use std::sync::Arc;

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
    fn a_parameter_type_offers_types_without_value_names() {
        let java = "class Choice {} class A {
            int ChoiceValue;
            void run(int first, Cho second) {}
        }";
        let kotlin = "class Choice
            class A {
                val ChoiceValue = 0
                fun run(first: Int, second: Cho) {}
            }";
        for (path, language, text, site) in [
            ("src/A.java", Language::Java, java, ", Cho"),
            ("src/A.kt", Language::Kotlin, kotlin, ": Cho"),
        ] {
            let mut db = TestDb::new();
            let (file, _) = db.add_file_at(path, text, language);
            db.seal_workspace();
            let offset = end_of(text, site);
            let found = completion(db.db(), file, offset);
            assert_eq!(
                found.replace,
                TextRange::new(offset - TextSize::of("Cho"), offset)
            );
            assert_eq!(labels(&found), ["Choice"], "{language:?}");
        }
    }

    #[test]
    fn broken_member_access_replaces_only_the_typed_bytes() {
        let java = "class Listing { int getCount; int size; }
            class A {
                void run(Listing list) {
                    int __VLIE_CURSOR__ = 0;
                    /* café 😀 */ list.ge
                }
                void bare(Listing list) { list.
                }
            }";
        let kotlin = "class Listing(val getCount: Int, val size: Int)
            fun run(list: Listing?) {
                val __VLIE_CURSOR__ = 0
                /* café 😀 */ list?.getCount
                list?.
            }";
        for (language, text, typed, empty, bare_expected) in [
            (
                Language::Java,
                java,
                "*/ list.ge",
                "list.\n",
                &["getCount", "size"][..],
            ),
            (
                Language::Kotlin,
                kotlin,
                "*/ list?.ge",
                "list?.\n",
                &["getCount", "size", "equals", "hashCode", "toString"][..],
            ),
            (
                Language::KotlinScript,
                kotlin,
                "*/ list?.ge",
                "list?.\n",
                &["getCount", "size", "equals", "hashCode", "toString"][..],
            ),
        ] {
            let mut db = TestDb::new();
            let (file, _) = db.add_file_lang(text, language);
            db.seal_workspace();
            let offset = end_of(text, typed);
            let replace = TextRange::new(offset - TextSize::of("ge"), offset);
            let found = completion(db.db(), file, offset);
            assert_eq!(found.replace, replace, "{language:?}");
            assert_eq!(labels(&found), ["getCount"], "{language:?}");
            assert_eq!(
                inline_suggestion(completion(db.db(), file, offset)),
                Some(InlineSuggestion {
                    replace,
                    text: "getCount".to_owned()
                }),
                "{language:?}"
            );
            let bare = end_of(text, empty) - TextSize::of('\n');
            let found = completion(db.db(), file, bare);
            assert_eq!(found.replace, TextRange::empty(bare), "{language:?}");
            assert_eq!(labels(&found), bare_expected, "{language:?}");
        }
    }

    #[test]
    fn completion_reads_current_source_and_keeps_real_diagnostics() {
        let broken = "class {} class {} class {} class {}
            class Listing { int getter; }
            class A {
                void run(Listing list) { /* é */ list.ge }
            }";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(broken);
        db.seal_workspace();
        let diagnostics = vlie_parse_queries::queries::syntax_diagnostics(db.db(), file);
        assert!(!diagnostics.is_empty());
        let offset = end_of(broken, "list.ge");
        assert_eq!(labels(&completion(db.db(), file, offset)), ["getter"]);
        assert_eq!(
            vlie_parse_queries::queries::syntax_diagnostics(db.db(), file),
            diagnostics
        );
        assert_eq!(file.content(db.db()).as_ref(), broken);

        let edited = broken.replace("getter", "getNew");
        db.set_file_text(file, &edited);
        let offset = end_of(&edited, "list.ge");
        let found = completion(db.db(), file, offset);
        assert_eq!(labels(&found), ["getNew"]);
        assert_eq!(
            found.replace,
            TextRange::new(offset - TextSize::of("ge"), offset)
        );

        let invalid = end_of(&edited, "/* é") - TextSize::from(1);
        for invalid in [invalid, TextSize::of(edited.as_str()) + TextSize::from(1)] {
            let found = completion(db.db(), file, invalid);
            assert!(found.items.is_empty(), "offset {invalid:?}");
            assert_eq!(found.replace, TextRange::empty(invalid));
        }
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

    /// REQ-9836: the inline suggestion is the first-ranked candidate after
    /// a typed prefix, and none without a prefix or when the top two tie,
    /// in Java and Kotlin.
    #[test]
    fn syntax_candidates_do_not_start_semantic_queries() {
        use vlie_salsa::AvailabilityLevel::*;
        for (language, text) in [
            (
                Language::Java,
                "class Box { void f(int arg) { int count = arg; int x = coun; count.toString(); } }",
            ),
            (
                Language::Kotlin,
                "class Box { fun f(arg: Int) { val count = arg; val x = coun; count?.toString() } }",
            ),
        ] {
            let logs = Arc::new(parking_lot::Mutex::new(None));
            let mut db = TestDb::with_logs_at(logs.clone(), Lexical);
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let at = end_of(text, "= coun");
            let empty = completion(db.db(), file, at);
            assert!(empty.items.is_empty() && empty.incomplete && empty.replace.is_empty());
            assert!(inline_suggestion(completion(db.db(), file, at)).is_none());
            *logs.lock() = Some(Vec::new());
            for level in [OpenFilesParsed, FullyParsed] {
                db.set_availability(level);
                let found = completion(db.db(), file, at);
                assert!(found.incomplete);
                assert_eq!(labels(&found), ["count"]);
                assert_eq!(
                    inline_suggestion(completion(db.db(), file, at))
                        .unwrap()
                        .text,
                    "count"
                );
                let all = completion(db.db(), file, end_of(text, "x = "));
                for name in ["Box", "arg", "count", "return"] {
                    assert!(labels(&all).contains(&name), "{name}: {all:?}");
                }
                assert!(
                    completion(db.db(), file, end_of(text, ".to"))
                        .items
                        .is_empty()
                );
            }
            let queries = logs.lock().take().unwrap().join("");
            for query in [
                "inference(",
                "classpath_types",
                "workspace_type_index",
                "file_flow_diagnostics",
            ] {
                assert!(!queries.contains(query), "{queries}");
            }
        }
    }

    // A block-local type or function in a sibling method is never in scope.
    #[test]
    fn early_completion_respects_local_declaration_scopes() {
        use vlie_salsa::AvailabilityLevel::*;
        for (language, text, cursor, local, other) in [
            (
                Language::Java,
                "class C { void f() { class Hidden {} } void g() { class Here {} new H; } }",
                "new H",
                "Here",
                "Hidden",
            ),
            (
                Language::Kotlin,
                "fun f() { fun hidden() {} }\nfun g() { fun here() {}\n h }",
                "\n h",
                "here",
                "hidden",
            ),
        ] {
            let mut db = TestDb::at_availability(OpenFilesParsed);
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let at = end_of(text, cursor);
            for level in [OpenFilesParsed, FullyParsed] {
                db.set_availability(level);
                let result = completion(db.db(), file, at);
                let names = labels(&result);
                assert!(names.contains(&local), "{level:?} {names:?}");
                assert!(!names.contains(&other), "{level:?} {names:?}");
            }
        }
    }

    /// A member of an anonymous class is in scope in that class's body only.
    #[test]
    fn early_completion_keeps_anonymous_members_in_their_class() {
        for (language, text) in [
            (
                Language::Java,
                "class C { void f() { var o = new Object() { int hiddenField; void hiddenCall() {} }; h } }",
            ),
            (
                Language::Kotlin,
                "fun f() { val o = object { val hiddenField = 1; fun hiddenCall() {} }; h }",
            ),
        ] {
            let mut db = TestDb::at_availability(vlie_salsa::AvailabilityLevel::OpenFilesParsed);
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, "; h"));
            let names = labels(&found);
            assert!(!names.iter().any(|n| n.starts_with("hidden")), "{names:?}");
        }
    }

    // At an annotation site the open tree distinguishes annotation types
    // from ordinary classes without a symbol index.
    #[test]
    fn early_completion_at_an_annotation_only_offers_annotations() {
        use vlie_salsa::AvailabilityLevel::*;
        for (language, text) in [
            (
                Language::Java,
                "@interface Marker {}\nclass Plain {}\n@Marker class C {}",
            ),
            (
                Language::Kotlin,
                "annotation class Marker\nclass Plain\n@Marker class C",
            ),
        ] {
            let mut db = TestDb::at_availability(OpenFilesParsed);
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            for level in [OpenFilesParsed, FullyParsed] {
                db.set_availability(level);
                let result = completion(db.db(), file, end_of(text, "\n@"));
                assert_eq!(labels(&result), ["Marker"], "{language:?} {level:?}");
            }
        }
    }

    // Imports and plain names respect their context. Statement keywords
    // survive both caps, even with 1,200 competing declarations.
    #[test]
    fn syntax_candidates_follow_the_position_and_the_caps() {
        use vlie_salsa::AvailabilityLevel::*;
        let many = |kotlin: bool| -> String {
            (0..1_200)
                .map(|i| {
                    if kotlin {
                        format!("fun a{i:04}() {{}}\n")
                    } else {
                        format!("void a{i:04}() {{}}\n")
                    }
                })
                .collect()
        };
        let cases = [
            (
                Language::Java,
                "import ret\nclass Other { void helper() {} }\nclass A { void mine() {} void f() { int x = 1; } }"
                    .to_owned(),
                format!("class Many {{\n{}void AFirst() {{ int x = 1; }} }}", many(false)),
            ),
            (
                Language::Kotlin,
                "import ret\nclass Other { fun helper() {} }\nclass A { fun mine() {}\n fun f() { val x = 1 } }"
                    .to_owned(),
                format!("class Many {{\n{}fun AFirst() {{ val x = 1 }} }}", many(true)),
            ),
        ];
        for (language, text, crowded) in cases {
            for level in [OpenFilesParsed, FullyParsed] {
                let mut db = TestDb::at_availability(level);
                let file = db.add_file_lang(&text, language).0;
                let crowded_file = db.add_file_lang(&crowded, language).0;
                db.seal_workspace();
                let import = completion(db.db(), file, end_of(&text, "import ret"));
                assert!(import.items.is_empty(), "{level:?}: {:?}", labels(&import));
                let names = completion(db.db(), file, end_of(&text, "x = 1"));
                let names = labels(&names);
                assert!(names.contains(&"mine"), "{level:?}: {names:?}");
                assert!(!names.contains(&"helper"), "{level:?}: {names:?}");
                let start = completion(db.db(), crowded_file, end_of(&crowded, "AFirst() { "));
                let found = labels(&start);
                assert_eq!(found.len(), 100, "{language:?} {level:?}");
                // This member would sort first if gathered past the cap.
                assert!(!found.contains(&"AFirst"), "{language:?} {level:?}");
                for keyword in ["return", "if", "while"] {
                    assert!(found.contains(&keyword), "{level:?} {keyword}: {found:?}");
                }
            }
        }
    }

    /// REQ-9836: the inline suggestion is the first-ranked candidate after
    /// a typed prefix, and none without a prefix or when the top two tie,
    /// in Java and Kotlin.
    #[test]
    fn inline_suggestion_is_the_first_candidate_after_a_prefix() {
        let cases = [
            (
                true,
                "class A { int counter; int other; void f() { int c = coun; int d = ; } }",
                "= coun",
                "int d = ",
                "class B { int alpha1; int alpha2; void f() { int c = alph; } }",
                "= alph",
            ),
            (
                false,
                "class A {\n    val counter = 1\n    val other = 2\n    fun f() {\n        val c = coun\n        val d = \n    }\n}\n",
                "= coun",
                "val d = ",
                "class B {\n    val alpha1 = 1\n    val alpha2 = 2\n    fun f() {\n        val c = alph\n    }\n}\n",
                "= alph",
            ),
        ];
        for (java, text, typed, empty, tied, tied_at) in cases {
            let mut db = TestDb::new();
            let add = |db: &mut TestDb, text| {
                if java {
                    db.add_java(text).0
                } else {
                    db.add_kotlin(text).0
                }
            };
            let file = add(&mut db, text);
            let tie = add(&mut db, tied);
            db.seal_workspace();
            let suggested =
                inline_suggestion(completion(db.db(), file, end_of(text, typed))).map(|s| s.text);
            assert_eq!(suggested.as_deref(), Some("counter"), "java {java}");
            assert_eq!(
                inline_suggestion(completion(db.db(), file, end_of(text, empty))),
                None,
                "java {java}"
            );
            assert_eq!(
                inline_suggestion(completion(db.db(), tie, end_of(tied, tied_at))),
                None,
                "java {java}"
            );
        }
    }

    #[test]
    fn inline_javadoc_tags_replace_only_the_name() {
        let text = "/** See {@li} and {@code} */ class A {}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "{@li"));
        assert!(labels(&found).contains(&"link"));
        assert!(labels(&found).contains(&"linkplain"));
        assert_eq!(&text[found.replace], "li");
        let tags = completion(db.db(), file, end_of(text, "{@"));
        assert!(labels(&tags).contains(&"code"));
        assert!(!labels(&tags).contains(&"param"));
    }

    #[test]
    fn qualified_members_require_package_or_protected_receiver_access() {
        let mut db = TestDb::new();
        db.add_java("package p; public class A { public int pub; int pkg; protected int prot; private int priv; }");
        let text =
            "package q; import p.A; class B extends A { void f(A a, B b) { a.pub++; b.pub++; } }";
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (prefix, prot) in [("a.", false), ("b.", true)] {
            let found = completion(db.db(), file, end_of(text, prefix));
            let names = labels(&found);
            assert!(names.contains(&"pub"), "{prefix} {names:?}");
            assert_eq!(names.contains(&"prot"), prot, "{prefix} {names:?}");
            assert!(
                !names.contains(&"pkg") && !names.contains(&"priv"),
                "{prefix} {names:?}"
            );
        }
    }

    #[test]
    fn kotlin_members_respect_modules_and_static_receivers() {
        let mut db = TestDb::new();
        let (_, lib) =
            db.add_kotlin("package p\nclass A { internal fun hidden() {} fun shown() {} }");
        let (_, java) = db
            .add_java("package p; public class J { public static int global; public int local; }");
        let text =
            "package q\nimport p.A\nimport p.J\nfun f(a: A, j: J) { a.shown(); j.local; J.global }";
        let (file, user) = db.add_kotlin(text);
        db.seal_workspace();
        let modules = vlie_salsa::ModuleAssignments::new(
            db.db(),
            [
                (lib, "lib".into()),
                (java, "lib".into()),
                (user, "app".into()),
            ]
            .into(),
            [("lib".into(), vec![]), ("app".into(), vec!["lib".into()])].into(),
        );
        db.db_mut().set_module_assignments(modules);
        for (prefix, yes, no) in [
            ("a.", "shown", "hidden"),
            ("j.", "local", "global"),
            ("J.", "global", "local"),
        ] {
            let found = completion(db.db(), file, end_of(text, prefix));
            let names = labels(&found);
            assert!(
                names.contains(&yes) && !names.contains(&no),
                "{prefix} {names:?}"
            );
        }
    }

    #[test]
    fn kotlin_enclosing_classes_supply_nested_types_without_imports() {
        let text = "package test\nimport lib.Base\nclass A : Base() { fun f(x: Inn) {} }";
        let mut db = TestDb::new();
        db.add_kotlin("package lib\nopen class Base { class Inner }");
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "x: Inn"));
        let nested = found.items.iter().find(|i| i.label == "Inner").unwrap();
        assert!(nested.import.is_none() && nested.score >= 40, "{nested:?}");
    }

    /// REQ-9716: a bare assignment target is the property, not a function of
    /// its name, so its type ranks the completions of the value.
    #[test]
    fn a_kotlin_assignment_target_beside_a_function_ranks_by_the_property() {
        let text = "class Box\nclass T {\n    var filters: Box = Box()\n    \
                    fun filters() {}\n    fun f(va: Int, vb: Box) { filters = v }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "filters = v"));
        let score = |name: &str| {
            let item = found.items.iter().find(|item| item.label == name);
            item.map(|item| item.score)
        };
        assert!(score("vb") > score("va"), "{:?}", found.items);
    }

    #[test]
    fn boolean_operands_and_inferred_assignment_targets_rank_by_type() {
        for expr in [
            "do {} while (v);",
            "boolean z = !v;",
            "boolean z = true && v;",
            "boolean z = false || v;",
            "var flag = true; flag = v;",
        ] {
            let text = format!("class A {{ void f() {{ int va = 0; var vb = true; {expr} }} }}");
            let mut db = TestDb::new();
            let file = db.add_java(&text).0;
            db.seal_workspace();
            let found = completion(
                db.db(),
                file,
                end_of(&text, expr.trim_end_matches([';', ')'])),
            );
            assert_eq!(
                labels(&found).first(),
                Some(&"vb"),
                "{expr} {:?}",
                labels(&found)
            );
        }
    }

    #[test]
    fn kotlin_inferred_bindings_match_assignment_targets() {
        let text =
            "class Item\nfun f() { val va = 1; val vb = Item(); var target = Item(); target = v }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "target = v"));
        assert_eq!(labels(&found).first(), Some(&"vb"), "{:?}", labels(&found));
    }

    #[test]
    fn assignability_handles_method_results_subtypes_and_unrelated_names() {
        let text = "class Base {} class Child extends Base {} class A { int alpha; Child child() { return null; } void f() { Base b = ; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "Base b = "));
        assert_eq!(
            labels(&found).first(),
            Some(&"child"),
            "{:?}",
            labels(&found)
        );
    }

    /// REQ-8773: Int has instance members and exposes no nested types on a value.
    #[test]
    fn a_kotlin_int_receiver_offers_its_members() {
        let (Some(image), Some(stdlib)) = (
            vlie_binary_archives::detect_jdk().path().map(|p| p.to_path_buf()),
            vlie_binary_archives::detect_kotlin_stdlib(),
        ) else {
            return;
        };
        let text = "package k\nfun f(n: Int) {\n    n.\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/k/K.kt", text, Language::Kotlin);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![
            vlie_salsa::JarEntry::new(image, [3u8; 16]),
            vlie_salsa::JarEntry::new(stdlib, [4u8; 16]),
        ]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let int = completion(db.db(), file, end_of(text, "n."));
        let names = labels(&int);
        assert!(
            names.contains(&"plus") && names.contains(&"toLong"),
            "{names:?}"
        );
        assert!(
            int.items.iter().all(|i| i.kind != CompletionKind::Class),
            "{names:?}"
        );
    }

    #[test]
    fn a_member_access_offers_the_receivers_members_own_first() {
        let text = "class Base { void inherited() {} }\n\
                    class Box extends Base { int size; void put(int n, int m) {} private void hidden() {} }\n\
                    class User { void f(Box box) { box. } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "box."));
        let names = labels(&found);
        assert!(names.contains(&"inherited"), "{names:?}");
        assert!(
            !names.contains(&"hidden"),
            "a private member of another class: {names:?}"
        );
        let put = found.items.iter().find(|i| i.label == "put").unwrap();
        assert_eq!(put.snippet.as_deref(), Some("put(${1:n}, ${2:m})$0"));
        let rank = |name: &str| names.iter().position(|n| *n == name).unwrap();
        assert!(rank("put") < rank("inherited"), "{names:?}");
    }

    /// The completion of `box.` in a file importing `p.Box` from the
    /// nameless jar, beside a `-sources.jar` holding `source` when one is
    /// given.
    fn nameless_box_completion(source: Option<&str>) -> Completions {
        let text = "import p.Box;\nclass User { void f(Box box) { box. } }";
        let (mut db, file, _dir) = vlie_service_tests::test_jar::nameless_box(text, source);
        let _ = &mut db;
        completion(db.db(), file, end_of(text, "box."))
    }

    #[test]
    fn nameless_kotlin_snippet_omits_platform_markers() {
        let ty = vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("String"));
        assert_eq!(
            method_snippet("put", &[(None, ty)], true),
            "put(${1:String})$0"
        );
    }

    fn snippet_of<'a>(found: &'a Completions, label: &str) -> Vec<&'a str> {
        found
            .items
            .iter()
            .filter(|i| i.label == label)
            .filter_map(|i| i.snippet.as_deref())
            .collect()
    }

    /// REQ-8776: a library method no class file or source archive names the
    /// parameters of shows each parameter's type, not `argN`.
    #[test]
    fn a_library_method_without_parameter_names_shows_types() {
        let found = nameless_box_completion(None);
        assert_eq!(snippet_of(&found, "put"), ["put(${1:String}, ${2:int})$0"]);
        let take = snippet_of(&found, "take");
        assert!(
            take.contains(&"take(${1:Supplier}, ${2:Object})$0"),
            "{take:?}"
        );
        let detail = found.items.iter().find(|i| i.label == "put").unwrap();
        assert_eq!(detail.detail.as_deref(), Some("void (String, int)"));
    }

    /// REQ-8776: the source archive beside a library jar names the
    /// parameters its class file leaves out, each overload by its own types.
    #[test]
    fn a_library_method_takes_its_parameter_names_from_the_source_archive() {
        let found = nameless_box_completion(Some(vlie_service_tests::test_jar::BOX_SOURCE));
        assert_eq!(snippet_of(&found, "put"), ["put(${1:key}, ${2:count})$0"]);
        let mut take = snippet_of(&found, "take");
        take.sort_unstable();
        assert_eq!(
            take,
            [
                "take(${1:supplier}, ${2:other})$0",
                "take(${1:text}, ${2:value})$0"
            ]
        );
        let detail = found.items.iter().find(|i| i.label == "put").unwrap();
        assert_eq!(
            detail.detail.as_deref(),
            Some("void (String key, int count)")
        );
    }

    /// RES-1077 F5: a qualified nested type is a type, not a value, so the
    /// members after it are its static ones, an enum's constants among them.
    #[test]
    fn a_qualified_nested_type_offers_its_static_members() {
        let text = "class P { enum Kind { INT, LONG; int size() { return 0; } } }\n\
                    class U { void f() { P.Kind. } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "P.Kind."));
        let names = labels(&found);
        assert!(names.contains(&"INT"), "{names:?}");
        assert!(!names.contains(&"size"), "an instance member: {names:?}");
    }

    #[test]
    fn a_prefix_filters_and_ranks_exact_before_humps() {
        let text = "class A { int countAll; int count; int colorTint; void f() { int c = cou } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "= cou"));
        let names = labels(&found);
        assert_eq!(&names[..2], ["count", "countAll"], "{names:?}");
        assert!(!names.contains(&"colorTint"), "{names:?}");
    }

    #[test]
    fn a_local_in_scope_ranks_above_a_member_and_the_expected_type_wins() {
        let text = "class Box {}\nclass A { String label; Box stored; \
                    void f(Box given) { { int hidden = 1; } Box b = } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "Box b = "));
        let names = labels(&found);
        assert!(!names.contains(&"hidden"), "out of scope: {names:?}");
        let rank = |name: &str| names.iter().position(|n| *n == name).unwrap();
        assert!(rank("given") < rank("stored"), "{names:?}");
        assert!(
            rank("stored") < rank("label"),
            "a `Box` before a `String`: {names:?}"
        );
    }

    /// A classpath of empty class entries named `entries`, for the ranking
    /// of names that need no decoded stub, and the directory holding its jar.
    pub(super) fn classpath_of(db: &mut TestDb, entries: &[&str]) -> tempfile::TempDir {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("lib.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for entry in entries {
            zip.start_file(format!("{entry}.class"), options).unwrap();
            zip.write_all(b"").unwrap();
        }
        zip.finish().unwrap();
        let hash = *vlie_runtime::hash_archive(&jar).unwrap().as_bytes();
        let entry = vlie_salsa::JarEntry::new(jar, hash);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(classpath);
        // The jar is read when a query first asks for it, so the caller keeps
        // its directory for the test.
        dir
    }

    #[test]
    fn distinct_classpath_fixtures_keep_their_own_names() {
        let text = "package q;\nclass A { void f() { Thi } }";
        for (present, absent) in [("Thick", "Thin"), ("Thin", "Thick")] {
            let mut db = TestDb::new();
            let file = db.add_java(text).0;
            let entry = format!("q/{present}");
            let _jar = classpath_of(&mut db, &[&entry]);
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, "{ Thi"));
            let names = labels(&found);
            assert!(names.contains(&present), "{names:?}");
            assert!(!names.contains(&absent), "{names:?}");
        }
    }

    const REMOTE_TYPES: [&str; 5] = [
        "x/This",
        "x/ThisFieldRefForm",
        "x/ThreadIdPatternConverter",
        "java/lang/Thread",
        "x/imported/Thing",
    ];

    /// REQ-8775: in a plain name, a keyword, a local, a member, an imported
    /// or same-package type and an implicit type all rank before a classpath
    /// type that needs an import, whatever the numeric bonuses.
    #[test]
    fn a_plain_name_ranks_locality_before_classpath_types() {
        let text = "package q;\nimport x.imported.Thing;\nclass Third {}\n\
                    class A { int theField; void f(int theLocal) { th } }";
        let mut db = TestDb::new();
        db.add_java("package q;\npublic class Thrown {}");
        let file = db.add_java(text).0;
        let _jar = classpath_of(&mut db, &REMOTE_TYPES);
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "{ th"));
        let names = labels(&found);
        let rank = |name: &str| {
            names
                .iter()
                .position(|n| *n == name)
                .unwrap_or_else(|| panic!("{name} missing from {names:?}"))
        };
        let nearest_remote = ["This", "ThisFieldRefForm", "ThreadIdPatternConverter"]
            .map(rank)
            .into_iter()
            .min()
            .unwrap();
        for near in [
            "this", "theLocal", "theField", "Thing", "Third", "Thrown", "Thread",
        ] {
            assert!(rank(near) < nearest_remote, "{near} in {names:?}");
        }
        assert!(rank("theLocal") < rank("theField"), "{names:?}");
        assert!(rank("theField") < rank("Thing"), "{names:?}");
        assert!(rank("this") < rank("theField"), "{names:?}");
        let score = |name: &str| found.items[rank(name)].score;
        assert!(
            score("this") > score("This"),
            "the score follows the order: {:?}",
            found.items
        );
        let remote = &found.items[rank("This")];
        assert_eq!(remote.import.as_deref(), Some("x.This"));
    }

    /// REQ-8775: a remote type that the project uses often stays behind the
    /// near names.
    #[test]
    fn a_strong_remote_type_stays_behind_the_near_names() {
        let text = "package q;\nclass A { void f() { x.This t = th } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        let _jar = classpath_of(&mut db, &REMOTE_TYPES);
        db.seal_workspace();
        let this = SymbolId::of_classpath_name_in(db.db(), vlie_declaration_index::ClassViewKey::POOL, "x.This")
            .unwrap();
        let mut counts = vlie_salsa::UsageCounts::default();
        counts.overall.insert(this.index_key(), 100_000);
        let stats = vlie_salsa::CompletionStats::new(db.db(), Arc::new(counts));
        db.db_mut().set_completion_stats(stats);
        let found = completion(db.db(), file, end_of(text, "t = th"));
        let names = labels(&found);
        let this_type = names.iter().position(|n| *n == "This").unwrap();
        let keyword = names.iter().position(|n| *n == "this").unwrap();
        assert!(keyword < this_type, "{names:?}");
    }

    /// REQ-8775: a Kotlin file ranks the same way, with `kotlin` types
    /// implicit.
    #[test]
    fn a_kotlin_plain_name_ranks_locality_before_classpath_types() {
        let text = "package q\nimport x.imported.Thing\nclass A {\n    val theField = 1\n    \
                    fun f(theLocal: Int) {\n        th\n    }\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/q/A.kt", text, Language::Kotlin);
        let _jar = classpath_of(
            &mut db,
            &["x/This", "x/ThisFieldRefForm", "x/imported/Thing"],
        );
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "        th"));
        let names = labels(&found);
        let rank = |name: &str| names.iter().position(|n| *n == name).unwrap();
        assert!(rank("this") < rank("This"), "{names:?}");
        assert!(rank("theLocal") < rank("theField"), "{names:?}");
        assert!(rank("theField") < rank("Thing"), "{names:?}");
        assert!(rank("Thing") < rank("This"), "{names:?}");
    }

    /// REQ-8775: a type that would clash with an import is remote even though
    /// it carries a qualified insertion and no import, and the imported one
    /// of the same simple name ranks first.
    #[test]
    fn a_clashing_simple_name_ranks_after_the_imported_one() {
        let text = "package q;\nimport x.imported.This;\nclass A { void f() { Thi } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        let _jar = classpath_of(&mut db, &["x/imported/This", "y/This"]);
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "{ Thi"));
        let this: Vec<_> = found.items.iter().filter(|i| i.label == "This").collect();
        assert_eq!(this.len(), 2, "{:?}", labels(&found));
        assert_eq!(this[0].detail.as_deref(), Some("x.imported.This"));
        assert_eq!(this[1].insert.as_deref(), Some("y.This"));
        assert!(this[0].score > this[1].score);
    }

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

    /// REQ-8775: with no prefix typed, the keywords rank with the members, so
    /// a long classpath doesn't push them out of the list.
    #[test]
    fn keywords_lead_an_empty_prefix_ahead_of_classpath_types() {
        let text = "package q;\nclass A { Object f() { return  } }";
        let names: Vec<String> = (0..1_500).map(|n| format!("z/Ty{n:04}")).collect();
        let entries: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        let _jar = classpath_of(&mut db, &entries);
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "return "));
        let names = labels(&found);
        for keyword in ["this", "new", "null"] {
            let at = names.iter().position(|n| *n == keyword);
            assert!(at.is_some_and(|at| at < 30), "{keyword} in {names:?}");
        }
    }

    /// REQ-8775: a keyword that matches only by scattered letters ranks with
    /// the types that need an import, after a member the prefix starts.
    #[test]
    fn a_keyword_matching_by_scattered_letters_ranks_last() {
        let text = "class A { int count; void f() { int c = cou } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "= cou"));
        let names = labels(&found);
        let rank = |name: &str| names.iter().position(|n| *n == name).unwrap();
        assert!(rank("count") < rank("continue"), "{names:?}");
    }

    /// REQ-8775: a classpath type of the file's own package needs no import
    /// and ranks with the file's other near types, in Java and Kotlin.
    #[test]
    fn a_classpath_type_of_the_files_package_is_near() {
        let java = "package q;\nclass A { void f() { Thi } }";
        let kotlin = "package q\nfun f() {\n    Thi\n}\n";
        for (language, path, text, at) in [
            (Language::Java, "src/q/A.java", java, "{ Thi"),
            (Language::Kotlin, "src/q/A.kt", kotlin, "    Thi"),
        ] {
            let mut db = TestDb::new();
            let (file, _) = db.add_file_at(path, text, language);
            let _jar = classpath_of(&mut db, &["q/Thick", "x/Thin"]);
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, at));
            let names = labels(&found);
            let item = |name: &str| found.items.iter().find(|i| i.label == name).unwrap();
            assert_eq!(item("Thick").import, None, "{language:?}");
            assert_eq!(item("Thin").import.as_deref(), Some("x.Thin"));
            let rank = |name: &str| names.iter().position(|n| *n == name).unwrap();
            assert!(rank("Thick") < rank("Thin"), "{language:?}: {names:?}");
        }
    }

    /// REQ-8775: Kotlin's default imports other than `kotlin` need no import
    /// and rank before the types that do.
    #[test]
    fn kotlin_default_imports_are_near() {
        let text = "package q\nfun f() {\n    Thi\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/q/A.kt", text, Language::Kotlin);
        let _jar = classpath_of(
            &mut db,
            &[
                "kotlin/collections/ThickList",
                "kotlin/text/ThickRegex",
                "x/Thin",
            ],
        );
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "    Thi"));
        let names = labels(&found);
        let rank = |name: &str| names.iter().position(|n| *n == name).unwrap();
        for implicit in ["ThickList", "ThickRegex"] {
            let item = found.items.iter().find(|i| i.label == implicit).unwrap();
            assert_eq!(item.import, None, "{implicit}");
            assert!(rank(implicit) < rank("Thin"), "{names:?}");
        }
    }

    /// REQ-8775: a type whose simple name an import holds for another type
    /// needs its qualified name, so it ranks after the imported one: an
    /// implicit type, a type of the file's package, and a classpath type of
    /// that package.
    #[test]
    fn a_type_shadowed_by_an_import_ranks_after_the_imported_one() {
        let text = "package q;\nimport x.Thread;\nimport y.Thing;\nimport z.Thick;\n\
                    class A { void f() { Th } }";
        let mut db = TestDb::new();
        db.add_java("package q;\npublic class Thing {}");
        let file = db.add_java(text).0;
        let _jar = classpath_of(
            &mut db,
            &[
                "x/Thread",
                "java/lang/Thread",
                "y/Thing",
                "z/Thick",
                "q/Thick",
            ],
        );
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "{ Th"));
        for (label, own) in [
            ("Thread", "java.lang.Thread"),
            ("Thing", "q.Thing"),
            ("Thick", "q.Thick"),
        ] {
            let same: Vec<_> = found.items.iter().filter(|i| i.label == label).collect();
            assert_eq!(same.len(), 2, "{label}: {:?}", labels(&found));
            assert_eq!(same[1].detail.as_deref(), Some(own), "{label}");
            assert_eq!(same[1].insert.as_deref(), Some(own), "{label}");
            assert!(same[0].insert.is_none() && same[0].score > same[1].score);
        }
    }

    /// REQ-8775: the expected type's bonus orders a group and doesn't lift a
    /// candidate out of its group: a local of another type ranks before a
    /// member that matches, and that member before one that doesn't.
    #[test]
    fn the_expected_type_orders_within_a_locality_group() {
        let cases = [
            (
                "src/q/A.java",
                Language::Java,
                "package q;\nclass Box {}\nclass A { String sfoo; Box stored; \
                 void f(String sother) { Box b = s } }",
                "Box b = s",
            ),
            (
                "src/q/A.kt",
                Language::Kotlin,
                "package q\nclass Box\nclass A {\n    val sfoo: String = \"\"\n    val stored: Box = Box()\n    \
                 fun f(sother: String) {\n        val b: Box = s\n    }\n}\n",
                "val b: Box = s",
            ),
        ];
        for (path, language, text, at) in cases {
            let mut db = TestDb::new();
            let (file, _) = db.add_file_at(path, text, language);
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, at));
            let names = labels(&found);
            let rank = |name: &str| names.iter().position(|n| *n == name).unwrap();
            assert!(rank("sother") < rank("stored"), "{language:?}: {names:?}");
            assert!(rank("stored") < rank("sfoo"), "{language:?}: {names:?}");
        }
    }

    #[test]
    fn a_type_in_another_package_carries_its_import() {
        let lib = "package p.util;\npublic class Helper {}";
        let user = "package q;\nimport java.io.File;\nclass User { Hel }";
        let mut db = TestDb::new();
        db.add_java(lib);
        let file = db.add_java(user).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(user, "Hel"));
        let helper = found.items.iter().find(|i| i.label == "Helper").unwrap();
        assert_eq!(helper.import.as_deref(), Some("p.util.Helper"));
        let fix = vlie_ide_edit::import_transaction(
            db.db(),
            file,
            "p.util.Helper",
            &crate::formatting::FormatOptions::default(),
        )
        .unwrap();
        let edit = &fix.file_edits[0].edits[0];
        assert_eq!(edit.range.start(), end_of(user, "import java.io.File;"));
        assert_eq!(edit.new_text, "\nimport p.util.Helper;");
    }

    /// RES-1078 F9: a member type of another file is offered by its simple
    /// name with the import of its qualified name (REQ-9334).
    #[test]
    fn a_member_type_in_another_file_carries_its_import() {
        let lib = "package a;\npublic class JsonFormat { public enum Feature { X } }";
        let user = "package q;\nclass User { Feat }";
        let mut db = TestDb::new();
        db.add_java(lib);
        let file = db.add_java(user).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(user, "Feat"));
        let feature = found.items.iter().find(|i| i.label == "Feature");
        assert_eq!(
            feature.and_then(|i| i.import.as_deref()),
            Some("a.JsonFormat.Feature"),
            "{:?}",
            labels(&found)
        );
    }

    /// RES-1078 F10: a member type the enclosing class inherits from a
    /// superclass in another file is a simple name there (JLS 8.5), so a
    /// type position offers it without an import (REQ-9338).
    #[test]
    fn a_type_position_offers_an_inherited_member_type() {
        let base = "package b;\npublic class Base { public static class IntWrapper {} }";
        let user = "package t;\nimport b.Base;\nclass ATest extends Base {\n    \
                    void f() {\n        Object o = new Int\n    }\n    \
                    void g() {\n        Int\n    }\n}\n";
        let mut db = TestDb::new();
        db.add_java(base);
        let file = db.add_java(user).0;
        db.seal_workspace();
        for site in ["new Int", "        Int"] {
            let found = completion(db.db(), file, end_of(user, site));
            let wrapper = found.items.iter().find(|i| i.label == "IntWrapper");
            assert!(
                wrapper.is_some_and(|i| i.import.is_none() && i.insert.is_none()),
                "at {site:?}: {:?}",
                found.items
            );
        }
    }

    #[test]
    fn kotlin_imports_go_in_alphabetical_order() {
        let text = "package k\nimport a.First\nimport c.Third\nclass K";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let fix = vlie_ide_edit::import_transaction(
            db.db(),
            file,
            "b.Second",
            &crate::formatting::FormatOptions::default(),
        )
        .unwrap();
        let edit = &fix.file_edits[0].edits[0];
        assert_eq!(
            edit.range.start(),
            TextSize::from(text.find("import c").unwrap() as u32)
        );
        assert_eq!(edit.new_text, "import b.Second\n");
    }

    #[test]
    fn after_new_the_expected_class_comes_first() {
        let text =
            "class Alpha {}\nclass Box {}\nclass Crate {}\nclass A { void f() { Box b = new } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "new "));
        assert_eq!(found.items.first().map(|i| i.label.as_str()), Some("Box"));
        assert!(
            found
                .items
                .iter()
                .all(|i| i.kind != CompletionKind::Keyword)
        );
    }

    /// REQ-9314: a cursor inside a string literal, a text block or a
    /// character literal gets no item, in Java and in Kotlin.
    #[test]
    fn nothing_is_offered_inside_a_string() {
        let java = "class A { int count;\n    void f() {\n        String s = \"co\";\n        \
                    String t = \"\"\"\n            co\n            \"\"\";\n        char c = 'c';\n    }\n}\n";
        let kotlin = "class K {\n    val count = 1\n    fun f() {\n        val s = \"co\"\n        \
                      val t = \"\"\"\n            co\n        \"\"\"\n    }\n}\n";
        let cases = [
            (true, java, "\"co"),
            (true, java, "    co"),
            (true, java, "'c"),
            (false, kotlin, "\"co"),
            (false, kotlin, "    co"),
        ];
        for (is_java, text, site) in cases {
            let mut db = TestDb::new();
            let file = if is_java {
                db.add_java(text).0
            } else {
                db.add_kotlin(text).0
            };
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, site));
            assert_eq!(
                labels(&found),
                Vec::<&str>::new(),
                "java {is_java} at {site:?}"
            );
        }
    }

    /// REQ-9314: a cursor inside a line comment, at its end included, gets
    /// no item, in Java and in Kotlin.
    #[test]
    fn nothing_is_offered_inside_a_line_comment() {
        let cases = [
            (
                true,
                "class A { int count;\n    void f() {\n        // co\n    }\n}\n",
            ),
            (
                false,
                "class K {\n    val count = 1\n    fun f() {\n        // co\n    }\n}\n",
            ),
        ];
        for (is_java, text) in cases {
            let mut db = TestDb::new();
            let file = if is_java {
                db.add_java(text).0
            } else {
                db.add_kotlin(text).0
            };
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, "// co"));
            assert_eq!(labels(&found), Vec::<&str>::new(), "java {is_java}");
        }
    }

    /// REQ-9314: a cursor inside a block comment that isn't a doc comment
    /// gets no item, and one just after the comment gets the names again.
    #[test]
    fn a_backslash_before_the_end_of_a_comment_escapes_nothing() {
        let text = "class A { int size; void f() { /* C:\\*/ } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "*/"));
        assert!(labels(&found).contains(&"size"), "{:?}", labels(&found));
    }

    #[test]
    fn nothing_is_offered_inside_a_block_comment() {
        let text = "class A { int count;\n    void f() {\n        /* co */ co\n    }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let inside = completion(db.db(), file, end_of(text, "/* co"));
        assert_eq!(labels(&inside), Vec::<&str>::new());
        let after = completion(db.db(), file, end_of(text, "*/ co"));
        assert!(labels(&after).contains(&"count"), "{:?}", labels(&after));
    }

    /// REQ-9316: after `@` at the start of a line of a doc comment the list
    /// is the javadoc block tags of the JDK 25 doc-comment specification,
    /// filtered by what follows the `@`; elsewhere in the comment, and after
    /// an `@` within a line, it is empty.
    #[test]
    fn a_doc_comment_line_starting_with_at_offers_the_block_tags() {
        let text = "class A {\n    /**\n     * Sums mail@\n     * @\n     * @par\n     */\n    \
                    int sum(int a) { return a; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let tags = completion(db.db(), file, end_of(text, "     * @"));
        let mut names = labels(&tags);
        names.sort_unstable();
        assert_eq!(
            names,
            [
                "author",
                "deprecated",
                "exception",
                "hidden",
                "param",
                "provides",
                "return",
                "see",
                "serial",
                "serialData",
                "serialField",
                "since",
                "spec",
                "throws",
                "uses",
                "version"
            ]
        );
        let typed = completion(db.db(), file, end_of(text, "* @par"));
        assert_eq!(labels(&typed), ["param"]);
        assert_eq!(
            typed.replace.start(),
            end_of(text, "* @par") - TextSize::from(3)
        );
        let within = completion(db.db(), file, end_of(text, "mail@"));
        assert_eq!(labels(&within), Vec::<&str>::new());
        let prose = completion(db.db(), file, end_of(text, "Sums"));
        assert_eq!(labels(&prose), Vec::<&str>::new());
    }

    /// A database holding `text` as `src/p/A.java` with the JDK on its
    /// classpath, or `None` on a machine without a JDK, which fails the
    /// test under `CI` instead.
    pub(super) fn with_jdk(text: &str) -> Option<(TestDb, SourceFile)> {
        let image = vlie_binary_archives::detect_jdk().path().map(|p| p.to_path_buf());
        if vlie_fixtures::testing::lacks("a JDK", image.is_some()) {
            return None;
        }
        let image = image?;
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/p/A.java", text, Language::Java);
        let jars: Arc<[vlie_salsa::JarEntry]> =
            Arc::from(vec![vlie_salsa::JarEntry::new(image, [0x61u8; 16])]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        Some((db, file))
    }

    /// REQ-9318: at a statement start, with the JDK's thousands of types
    /// ranked above them, `if` and `return` stay in the capped list. Skipped
    /// on a machine without a JDK.
    #[test]
    fn a_statement_start_keeps_the_statement_keywords() {
        let text = "package p;\nclass A {\n    int f() {\n        int n = 1;\n        \n    }\n}\n";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        let found = completion(db.db(), file, end_of(text, "int n = 1;\n        "));
        let names = labels(&found);
        assert!(found.incomplete, "the cap applies: {names:?}");
        assert!(
            names.contains(&"if") && names.contains(&"return"),
            "{names:?}"
        );
    }

    /// REQ-9318: the body after a Kotlin statement's header, `else`, `do` or
    /// a `when` arrow starts a statement, as it does in Java.
    #[test]
    fn a_kotlin_statement_body_keeps_the_statement_keywords() {
        let members: String = (0..150).map(|n| format!("fun a{n:03}() {{}}\n")).collect();
        for body in [
            "if (b) ",
            "if (b) {} else ",
            "while (b) ",
            "for (i in 0..1) ",
            "do ",
            "when (b) { true -> ",
            "g { ",
            "g { x -> ",
        ] {
            let text = format!("class A {{\n{members}fun f(b: Boolean) {{ {body}\n}} }}");
            let mut db = TestDb::new();
            let file = db.add_kotlin(&text).0;
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(&text, body));
            let names = labels(&found);
            assert!(found.incomplete, "the cap applies: {names:?}");
            for keyword in ["return", "while", "throw"] {
                assert!(names.contains(&keyword), "{body}: {names:?}");
            }
        }
    }

    /// REQ-9320: after `@` a JDK annotation type is offered, and a JDK class
    /// that isn't an annotation is not. Skipped on a machine without a JDK.
    #[test]
    fn an_annotation_position_offers_jdk_annotations() {
        let text =
            "package p;\nclass A {\n    @Ove\n    public String toString() { return \"\"; }\n}\n";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        let found = completion(db.db(), file, end_of(text, "@Ove"));
        let names = labels(&found);
        assert!(names.contains(&"Override"), "{names:?}");
        let any = completion(db.db(), file, end_of(text, "@"));
        let all = labels(&any);
        assert!(all.contains(&"Deprecated"), "{all:?}");
        assert!(all.contains(&"Override"), "{all:?}");
        assert!(!all.contains(&"String"), "{all:?}");
    }

    /// RES-1078 F8: a file that imports many classes, which rank with
    /// `java.lang`'s above every type needing an import, still gets
    /// `SuppressWarnings` after `@` (REQ-9332). Skipped on a machine without
    /// a JDK.
    #[test]
    fn an_annotation_position_offers_annotations_past_many_imports() {
        let imported = [
            "java.util.ArrayDeque",
            "java.util.ArrayList",
            "java.util.Arrays",
            "java.util.BitSet",
            "java.util.Calendar",
            "java.util.Collection",
            "java.util.Collections",
            "java.util.Comparator",
            "java.util.Date",
            "java.util.Dictionary",
            "java.util.EnumMap",
            "java.util.EnumSet",
            "java.util.EventListener",
            "java.util.EventObject",
            "java.util.Formatter",
            "java.util.GregorianCalendar",
            "java.util.HashMap",
            "java.util.HashSet",
            "java.util.Hashtable",
            "java.util.IdentityHashMap",
            "java.util.Iterator",
            "java.util.LinkedHashMap",
            "java.util.LinkedHashSet",
            "java.util.LinkedList",
            "java.util.List",
            "java.util.ListIterator",
            "java.util.Locale",
            "java.util.Map",
            "java.util.NavigableMap",
            "java.util.NavigableSet",
            "java.util.Objects",
            "java.util.Optional",
            "java.util.OptionalDouble",
            "java.util.OptionalInt",
            "java.util.OptionalLong",
            "java.util.PriorityQueue",
            "java.util.Properties",
            "java.util.Queue",
            "java.util.Random",
            "java.util.concurrent.Callable",
            "java.util.concurrent.CompletableFuture",
            "java.util.concurrent.ConcurrentHashMap",
            "java.util.concurrent.ConcurrentLinkedQueue",
            "java.util.concurrent.CountDownLatch",
            "java.util.concurrent.CyclicBarrier",
            "java.util.concurrent.Executor",
            "java.util.concurrent.ExecutorService",
            "java.util.concurrent.Executors",
            "java.util.concurrent.Future",
            "java.util.concurrent.LinkedBlockingQueue",
            "java.util.concurrent.Phaser",
            "java.io.BufferedInputStream",
            "java.io.BufferedOutputStream",
            "java.io.BufferedReader",
            "java.io.BufferedWriter",
            "java.io.ByteArrayInputStream",
            "java.io.ByteArrayOutputStream",
            "java.io.CharArrayReader",
            "java.io.CharArrayWriter",
            "java.io.Closeable",
            "java.io.Console",
            "java.io.DataInput",
            "java.io.DataInputStream",
            "java.io.DataOutput",
            "java.io.DataOutputStream",
            "java.io.EOFException",
            "java.io.Externalizable",
            "java.io.File",
            "java.io.FileFilter",
            "java.io.FileInputStream",
            "java.io.FileNotFoundException",
            "java.io.FileOutputStream",
            "java.io.FileReader",
            "java.io.FileWriter",
            "java.io.FilterInputStream",
            "java.io.FilterOutputStream",
            "java.io.Flushable",
            "java.io.IOException",
            "java.io.InputStream",
            "java.io.InputStreamReader",
            "java.io.LineNumberReader",
            "java.io.ObjectInputStream",
            "java.io.ObjectOutputStream",
            "java.io.OutputStream",
            "java.io.OutputStreamWriter",
            "java.io.PipedInputStream",
            "java.io.PipedOutputStream",
            "java.io.PrintStream",
            "java.io.PrintWriter",
            "java.io.PushbackInputStream",
            "java.io.PushbackReader",
            "java.io.RandomAccessFile",
            "java.io.Reader",
            "java.nio.file.CopyOption",
            "java.nio.file.DirectoryStream",
            "java.nio.file.FileSystem",
            "java.nio.file.FileSystems",
            "java.nio.file.Files",
            "java.nio.file.LinkOption",
            "java.nio.file.OpenOption",
            "java.nio.file.Path",
            "java.nio.file.Paths",
        ];
        let imports: String = imported.iter().map(|i| format!("import {i};\n")).collect();
        let text = format!("package p;\n{imports}@\nclass A {{}}\n");
        let Some((db, file)) = with_jdk(&text) else {
            return;
        };
        let found = completion(db.db(), file, end_of(&text, "@"));
        let names = labels(&found);
        assert!(names.contains(&"SuppressWarnings"), "{names:?}");
    }

    /// REQ-9322: after a type name and `.` the type's accessible member
    /// types join its static members in an expression, and stand alone in a
    /// type position; a private member type of another top-level class is
    /// left out.
    #[test]
    fn a_type_name_and_dot_offers_its_member_types() {
        let text = "class Outer {\n    static class Inner {}\n    interface Shape {}\n    \
                    private static class Hidden {}\n    static int COUNT;\n}\n\
                    class A {\n    void f() {\n        Outer.\n    }\n    \
                    void g(Outer.Inner p) {}\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let expression = completion(db.db(), file, end_of(text, "        Outer."));
        let names = labels(&expression);
        assert!(
            names.contains(&"Inner") && names.contains(&"Shape") && names.contains(&"COUNT"),
            "{names:?}"
        );
        assert!(!names.contains(&"Hidden"), "{names:?}");
        let typed = completion(db.db(), file, end_of(text, "void g(Outer."));
        let names = labels(&typed);
        assert!(names.contains(&"Inner"), "{names:?}");
        assert!(!names.contains(&"COUNT"), "{names:?}");
    }

    /// REQ-9322: after `new` and a qualified type name and `.` the list is
    /// the type's member types, with no static or instance member, whether
    /// the name goes on after the cursor or not.
    #[test]
    fn new_and_a_qualified_type_offers_its_member_types() {
        let text = "class Outer {\n    static class Std {}\n    static int COUNT;\n    \
                    void take() {}\n}\nclass A {\n    Object a() { return new Outer. }\n    \
                    Object b() { return new Outer.Std(); }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for site in ["a() { return new Outer.", "b() { return new Outer."] {
            let found = completion(db.db(), file, end_of(text, site));
            assert_eq!(labels(&found), ["Std"], "at {site:?}");
        }
    }

    /// REQ-9324 and REQ-9322 on library classes: `Integer.` offers no
    /// static initializer nor constructor, and `java.util.Map`'s `Entry` is
    /// offered after `Map.`. Skipped on a machine without a JDK.
    #[test]
    fn a_library_type_offers_member_types_and_no_initializer() {
        let text = "package p;\nimport java.util.Map;\nclass A {\n    void f() {\n        \
                    Integer.\n    }\n    void g() {\n        Map.\n    }\n}\n";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        let integer = completion(db.db(), file, end_of(text, "Integer."));
        let names = labels(&integer);
        assert!(names.contains(&"valueOf"), "{names:?}");
        assert!(names.iter().all(|n| !n.starts_with('<')), "{names:?}");
        let map = completion(db.db(), file, end_of(text, "Map."));
        let names = labels(&map);
        assert!(names.contains(&"Entry"), "{names:?}");
    }

    /// REQ-9326: an array receiver offers `length` and `clone()`, and no
    /// member of its element type (JLS 10.7).
    #[test]
    fn an_array_receiver_offers_the_array_members() {
        let text = "class Box { int size; void put() {} }\n\
                    class A { void f(Box[] boxes) { boxes. } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "boxes."));
        let names = labels(&found);
        assert!(
            names.contains(&"length") && names.contains(&"clone"),
            "{names:?}"
        );
        assert!(
            !names.contains(&"size") && !names.contains(&"put"),
            "{names:?}"
        );
    }

    /// REQ-9328: a local whose declaration ended before the cursor is
    /// offered on the next line, and an earlier declarator's local inside a
    /// later one's initializer; a local stays hidden only inside its own
    /// initializer. In Java and Kotlin.
    #[test]
    fn a_local_declared_before_the_cursor_is_offered() {
        let java = "class A {\n    void f() {\n        int result = 1;\n        \n        \
                    int a = 1, b = \n    }\n    void g() {\n        int own = \n    }\n}\n";
        let kotlin = "fun f() {\n    val result = 1\n    \n}\nfun g() {\n    val own = \n}\n";
        let cases = [
            (
                true,
                java,
                "int result = 1;\n        ",
                &["result"][..],
                &[][..],
            ),
            (true, java, "int a = 1, b = ", &["a"][..], &["b"][..]),
            (true, java, "int own = ", &[][..], &["own"][..]),
            (
                false,
                kotlin,
                "val result = 1\n    ",
                &["result"][..],
                &[][..],
            ),
            (false, kotlin, "val own = ", &[][..], &["own"][..]),
        ];
        for (is_java, text, site, offered, hidden) in cases {
            let mut db = TestDb::new();
            let file = if is_java {
                db.add_java(text).0
            } else {
                db.add_kotlin(text).0
            };
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, site));
            let names = labels(&found);
            for name in offered {
                assert!(names.contains(name), "{name} at {site:?}: {names:?}");
            }
            for name in hidden {
                assert!(!names.contains(name), "{name} at {site:?}: {names:?}");
            }
        }
    }

    /// JLS 6.3.3 confines a pattern to its group, even in the gap before
    /// the next label. That label's pattern cannot shadow a parameter yet.
    #[test]
    fn switch_completion_uses_the_current_groups_patterns() {
        let text = "class A { void f(Object x, int value) { switch (x) { \
                    case String s: break;  case Integer value: return; default: break; } } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "s: break; "));
        let names = labels(&found);
        assert!(names.contains(&"s"), "{names:?}");
        assert!(
            found
                .items
                .iter()
                .any(|item| item.label == "value" && item.kind == CompletionKind::Parameter),
            "{names:?}"
        );
    }

    /// Only switch-block declarations carry into an empty final group
    /// (JLS 6.3 and 6.3.3), even with no statement to give its scope.
    #[test]
    fn switch_completion_carries_locals_but_no_patterns_into_default() {
        let text = "class A { void f(Object x) { switch (x) { \
                    case String s: int prior = 1; break; default:  } } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "default: "));
        let names = labels(&found);
        assert!(names.contains(&"prior"), "{names:?}");
        assert!(!names.contains(&"s"), "{names:?}");
    }

    /// Consecutive labels share a lowered group. Each label still sees
    /// locals declared by earlier groups in the same switch block.
    #[test]
    fn switch_completion_carries_locals_across_empty_labels() {
        let text = "class A { void f(int x) { switch (x) { \
                    case 1: int prior = 1; break; case 2:  default:  } } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for site in ["case 2: ", "default: "] {
            let found = completion(db.db(), file, end_of(text, site));
            assert!(
                labels(&found).contains(&"prior"),
                "{site}: {:?}",
                labels(&found)
            );
        }
    }

    /// JLS 6.3.3 makes the pattern visible from the start of the body,
    /// including when the first statement has yet to be typed.
    #[test]
    fn switch_completion_offers_the_pattern_just_after_the_label() {
        for (arms, site) in [
            ("case String s:  default: break;", "s: "),
            ("case String s ->  use(); default -> use();", "s -> "),
        ] {
            let text = format!("class A {{ void f(Object x) {{ switch (x) {{ {arms} }} }} }}");
            let mut db = TestDb::new();
            let file = db.add_java(&text).0;
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(&text, site));
            assert!(
                labels(&found).contains(&"s"),
                "{arms}: {:?}",
                labels(&found)
            );
        }
    }

    /// A rule whose body has yet to be typed stays in the pattern's scope:
    /// the stand-in for the absent body must not take over the rule's node.
    #[test]
    fn switch_completion_offers_the_pattern_in_a_bodiless_rule() {
        for (stmt, site) in [
            ("switch (x) { case String s ->  }", "s -> "),
            (
                "switch (x) { case String s ->  default -> use(); }",
                "s -> ",
            ),
            (
                "switch (x) { case String s when s.isEmpty() ->  default -> use(); }",
                "() -> ",
            ),
            (
                "switch (x) { case String s ->\n default -> use(); }",
                "s ->\n",
            ),
            (
                "int n = switch (x) { case String s ->  default -> 0; };",
                "s -> ",
            ),
        ] {
            let text = format!("class A {{ void f(Object x) {{ {stmt} }} }}");
            let mut db = TestDb::new();
            let file = db.add_java(&text).0;
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(&text, site));
            assert!(
                labels(&found).contains(&"s"),
                "{stmt}: {:?}",
                labels(&found)
            );
        }
    }

    /// The subject is visible in each Kotlin when entry, while the
    /// preceding entry's block locals end with that entry.
    #[test]
    fn when_completion_keeps_the_subject_visible_in_each_entry() {
        let text = "fun f(x: Int) { when (val subject = x) {\n\
                    1 -> { val inner = 1 }\nelse ->  subject\n}  }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for (site, visible) in [("1 -> ", true), ("else -> ", true), ("subject\n} ", false)] {
            let found = completion(db.db(), file, end_of(text, site));
            let names = labels(&found);
            assert_eq!(names.contains(&"subject"), visible, "{site:?}: {names:?}");
            assert!(!names.contains(&"inner"), "{site:?}: {names:?}");
        }
    }

    /// A pattern introduced when a basic for condition is false is in
    /// scope after the loop even without an initializer (JLS 6.3.2.5).
    #[test]
    fn completion_after_a_for_without_a_header_local_offers_the_pattern() {
        let text =
            "class A { void f(Object x) { for (; !(x instanceof String s); ) { return; }  } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "return; } "));
        assert!(labels(&found).contains(&"s"), "{:?}", labels(&found));
    }

    /// A Kotlin destructuring lambda's synthetic parameter has no source
    /// name to complete, either inside the lambda or beyond it (REQ-9328).
    #[test]
    fn completion_omits_synthetic_destructuring_parameters() {
        let text = "fun f(x: Int) {\n    { (_, _): Pair<Int, Int> -> 1 }\n    \n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for site in ["1 }\n    ", "-> "] {
            let found = completion(db.db(), file, end_of(text, site));
            let names = labels(&found);
            assert!(names.contains(&"x"), "{site:?}: {names:?}");
            assert!(!names.contains(&"$destructured0"), "{site:?}: {names:?}");
        }
    }

    /// REQ-9106: a declaration below the cursor cannot hide a parameter,
    /// even while editing a block with a duplicate name.
    #[test]
    fn a_later_java_local_keeps_the_parameter_visible() {
        let text = "class A { void f(int value) { { int prior = 1;  int value = 2; } } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "prior = 1; "));
        assert!(labels(&found).contains(&"prior"));
        assert!(
            found
                .items
                .iter()
                .any(|item| item.label == "value" && item.kind == CompletionKind::Parameter),
            "{:?}",
            labels(&found)
        );
    }

    #[test]
    fn a_completed_block_does_not_export_its_declarators() {
        let text = "class A { void f(int keep) { { int a = 1, b = 2; }  } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "2; } "));
        let names = labels(&found);
        assert!(names.contains(&"keep"), "{names:?}");
        assert!(!names.contains(&"a") && !names.contains(&"b"), "{names:?}");
    }

    #[test]
    fn plain_completion_lowers_only_the_enclosing_method() {
        let methods: String = (0..50).map(|i| format!("void m{i}() {{}}\n")).collect();
        let text = format!("class A {{ {methods} void f(int seed) {{  }} }}");
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let file = db.add_java(&text).0;
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        let found = completion(db.db(), file, end_of(&text, "seed) { "));
        assert!(labels(&found).contains(&"seed"));
        let events = logs.lock().take().unwrap();
        let bodies: Vec<_> = events
            .iter()
            .filter(|e| e.contains("function_body"))
            .collect();
        assert_eq!(bodies.len(), 1, "{bodies:?}");
    }

    #[test]
    fn a_kotlin_initializer_offers_the_constructor_parameter() {
        for (site, text) in [
            ("val n = ", "class C(seed: Int) { val n =  }"),
            ("init { ", "class C(seed: Int) { init {  } }"),
            ("extra: Int = ", "class C(seed: Int, extra: Int = 0) { }"),
            (
                " : Base(",
                "open class Base(n: Int)\nclass C(seed: Int) : Base(0) { }",
            ),
            ("init { ", "fun f() { class L(seed: Int) { init {  } } }"),
            ("m() { ", "fun f(seed: Int) { class L { fun m() {  } } }"),
            (
                "get() { ",
                "fun f(seed: Int) = object { val n: Int get() { return 1 } }",
            ),
        ] {
            let mut db = TestDb::new();
            let file = db.add_kotlin(text).0;
            db.seal_workspace();
            let found = completion(db.db(), file, end_of(text, site));
            assert!(
                labels(&found).contains(&"seed"),
                "{site}: {:?}",
                labels(&found)
            );
        }
    }

    /// A name Kotlin reads only in backticks is listed by its name and
    /// inserted with them, before a snippet's arguments too.
    #[test]
    fn a_kotlin_name_that_needs_backticks_is_inserted_in_them() {
        let text = "fun `adds two`(n: Int) {}\nclass Box { val `in` = 1 }\nfun f(plain: Int, `is`: Int, b: Box) {\n    \n    b.\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let inserted = |site: &str, label: &str| {
            let found = completion(db.db(), file, end_of(text, site));
            let item = found
                .items
                .iter()
                .find(|i| i.label == label && i.kind != CompletionKind::Keyword)
                .unwrap_or_else(|| panic!("{label}: {:?}", labels(&found)));
            (item.insert.clone(), item.snippet.clone())
        };
        let gap = "b: Box) {\n    ";
        assert_eq!(inserted(gap, "is").0.as_deref(), Some("`is`"));
        assert_eq!(inserted(gap, "plain").0, None);
        assert_eq!(inserted("    b.", "in").0.as_deref(), Some("`in`"));
    }

    /// REQ-9106: future local scopes must leave the extension receiver's
    /// method visible, including when a local function and its lambda share a range.
    #[test]
    fn a_later_kotlin_binding_keeps_the_receiver_method_visible() {
        for (next, after) in [
            ("val read = 1", CompletionKind::Variable),
            ("val (read, other) = pair", CompletionKind::Variable),
            ("for (read in items) {}", CompletionKind::Method),
            ("{ read: Int -> read }", CompletionKind::Method),
            ("fun local(read: Int) = read", CompletionKind::Method),
            ("fun read() {}", CompletionKind::Variable),
        ] {
            let text = format!(
                "class Box {{ fun read() {{}} }}\nfun Box.use() {{\n    \n    {next}\n    \n}}"
            );
            let mut db = TestDb::new();
            let file = db.add_kotlin(&text).0;
            db.seal_workspace();
            for (at, expected) in [
                (end_of(&text, "use() {\n    "), CompletionKind::Method),
                (end_of(&text, &format!("{next}\n    ")), after),
            ] {
                let found = completion(db.db(), file, at);
                let kinds: Vec<_> = found
                    .items
                    .iter()
                    .filter(|item| item.label == "read")
                    .map(|item| item.kind)
                    .collect();
                assert_eq!(kinds, [expected], "{next} at {at:?}");
            }
        }
    }

    /// REQ-9328: a destructuring declaration opens one scope for all its
    /// components even when its initializer is the block's last expression.
    #[test]
    fn trailing_kotlin_destructuring_offers_each_component() {
        let text = "fun f(pair: Pair<Int, Int>) {\n    val (left, right) = pair\n    \n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let initializer = completion(db.db(), file, end_of(text, "= "));
        let found = completion(db.db(), file, end_of(text, "= pair\n    "));
        let names = labels(&found);
        for name in ["left", "right"] {
            assert!(
                !labels(&initializer).contains(&name),
                "{name} in initializer"
            );
            assert!(names.contains(&name), "{name}: {names:?}");
        }
    }

    #[test]
    fn a_for_each_variable_is_offered_in_its_loop_only() {
        let text = "class A {\n    void f(int[] xs) {\n        for (int item : xs) {\n            \
                    \n        }\n        \n    }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "{\n            "));
        let inside = labels(&found);
        assert!(inside.contains(&"item"), "{inside:?}");
        let found = completion(db.db(), file, end_of(text, "}\n        "));
        let after = labels(&found);
        assert!(!after.contains(&"item"), "{after:?}");
    }

    /// A method of an anonymous class sees its own locals and those of the
    /// method creating the class in scope at the creation (JLS 15.9.5), and
    /// none the creating method declares after it.
    #[test]
    fn an_anonymous_class_method_offers_the_locals_it_captures() {
        let text = "interface R { void run(); }\nclass A {\n    void f(int given) {\n        \
                    int outer = 1;\n        R r = new R() {\n            \
                    public void run() {\n                \
                    int inner = 2;\n                \n            }\n        };\n        \
                    int later = 3;\n    }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(
            db.db(),
            file,
            end_of(text, "int inner = 2;\n                "),
        );
        let names = labels(&found);
        for name in ["inner", "outer", "given"] {
            assert!(names.contains(&name), "{name}: {names:?}");
        }
        assert!(!names.contains(&"later"), "{names:?}");
    }

    /// Inside an extension function a bare name reaches the receiver's
    /// members, and a Kotlin block's local declared after the cursor is not
    /// in scope yet.
    #[test]
    fn a_kotlin_extension_body_offers_its_receivers_members() {
        let text = "class Box {\n    fun open() {}\n}\nfun Box.use() {\n    \n    \
                    val later = 1\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "fun Box.use() {\n    "));
        let names = labels(&found);
        assert!(names.contains(&"open"), "{names:?}");
        assert!(!names.contains(&"later"), "{names:?}");
    }

    /// RES-1078 F3: after a member access on a value whose type is unknown
    /// no item is offered, since no type name can follow a value; a package
    /// qualifier still offers types (REQ-9330).
    #[test]
    fn an_untyped_value_offers_nothing_after_its_dot() {
        let text = "package u;\nclass A { void f(Missing m) { m. } void g() { Object o = p.q. } }";
        let mut db = TestDb::new();
        db.add_java("package p.q;\npublic class Listed {}");
        let file = db.add_java(text).0;
        db.seal_workspace();
        let untyped = completion(db.db(), file, end_of(text, "m."));
        assert_eq!(labels(&untyped), Vec::<&str>::new());
        let package = completion(db.db(), file, end_of(text, "p.q."));
        assert!(
            labels(&package).contains(&"Listed"),
            "{:?}",
            labels(&package)
        );
    }

    #[test]
    fn an_annotation_position_offers_annotation_types() {
        let text = "@interface Marker {}\nclass Plain {}\nclass A { @ void f() {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "{ @"));
        let names = labels(&found);
        assert!(names.contains(&"Marker"), "{names:?}");
        assert!(!names.contains(&"Plain"), "{names:?}");
    }

    /// REQ-8773: a boolean or null literal typed after a dot is a member
    /// prefix, as `this.true` is for `trueFlag` and `this.null` for
    /// `nullify`: the members it starts are offered, over the literal's own
    /// range, and no type, keyword or other member is.
    #[test]
    fn a_boolean_or_null_prefix_after_a_dot_offers_the_members_it_starts() {
        let text = "\
class Nullable {}
class A {
    boolean trueFlag;
    boolean falseFlag;
    void nullify() {}
    void other() {}
    void whenTrue() { this.true }
    void whenFalse() { this.false }
    void whenNull() { this.null }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (typed, member, excluded) in [
            ("this.true", "trueFlag", ["falseFlag", "nullify"]),
            ("this.false", "falseFlag", ["trueFlag", "nullify"]),
            ("this.null", "nullify", ["trueFlag", "falseFlag"]),
        ] {
            let at = end_of(text, typed);
            let found = completion(db.db(), file, at);
            let names = labels(&found);
            assert!(names.contains(&member), "{typed}: {names:?}");
            assert_eq!(
                found.replace,
                TextRange::new(at - TextSize::of(&typed[5..]), at),
                "{typed}"
            );
            for name in excluded.into_iter().chain(["other", "Nullable"]) {
                assert!(!names.contains(&name), "{typed}: {name} in {names:?}");
            }
            assert!(
                found
                    .items
                    .iter()
                    .all(|i| i.kind != CompletionKind::Keyword),
                "{typed}: {:?}",
                found.items
            );
        }
    }

    /// REQ-9330 and REQ-8773: a method reference on an array receiver offers
    /// `Object`'s methods and no type or keyword; without `java.lang.Object`
    /// on the classpath it offers nothing. The JDK run is skipped on a
    /// machine without a JDK, and fails under `CI`.
    #[test]
    fn an_array_method_reference_offers_the_methods_of_object_only_when_object_exists() {
        let text =
            "class Nullable {}\nclass A {\n    void f(int[] arr) {\n        arr::\n    }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let without = completion(db.db(), file, end_of(text, "arr::"));
        assert_eq!(labels(&without), Vec::<&str>::new(), "without a JDK");

        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        let at = end_of(text, "arr::");
        let found = completion(db.db(), file, at);
        let names = labels(&found);
        assert!(
            names.contains(&"hashCode") && names.contains(&"toString"),
            "with a JDK: {names:?}"
        );
        assert!(
            found.items.iter().all(|i| i.kind == CompletionKind::Method),
            "with a JDK: {:?}",
            found.items
        );
        assert!(!names.contains(&"Nullable"), "with a JDK: {names:?}");
        assert_eq!(found.replace, TextRange::empty(at));
    }

    /// REQ-8773: the detail of a method shows a parameter that takes any
    /// number of arguments as its language declares it, not as an array.
    #[test]
    fn a_variadic_parameter_shows_as_declared() {
        let java = "class J { static void many(int n, String... rest) {} \
                    void f() { man; J.man; } }";
        let kotlin = "fun many(n: Int, vararg rest: Int) {}\n\
                      class K { fun many(vararg own: Int) {} }\n\
                      fun f(k: K) { man; k.man; J.man; many(res) }";
        let mut db = TestDb::new();
        let java_file = db.add_java(java).0;
        let kotlin_file = db.add_kotlin(kotlin).0;
        db.seal_workspace();
        let detail = |file, text: &str, needle: &str, label: &str| {
            let found = completion(db.db(), file, end_of(text, needle));
            let item = found.items.into_iter().find(|i| i.label == label);
            item.unwrap_or_else(|| panic!("no {label} after {needle}"))
                .detail
                .unwrap()
        };
        let many = "(int n, String... rest)";
        assert_eq!(detail(java_file, java, "{ man", "many"), many);
        assert_eq!(detail(java_file, java, "J.man", "many"), many);
        let own = detail(kotlin_file, kotlin, "k.man", "many");
        assert!(own.starts_with("(vararg own: Int)"), "{own}");
        let top = detail(kotlin_file, kotlin, "{ man", "many");
        assert!(top.starts_with("(n: Int, vararg rest: Int)"), "{top}");
        let from_java = detail(kotlin_file, kotlin, "J.man", "many");
        assert!(from_java.contains("vararg rest: String"), "{from_java}");
        let named = detail(kotlin_file, kotlin, "many(res", "rest =");
        assert_eq!(named, "vararg rest: Int");
    }
}

#[cfg(test)]
mod cursor_token_tests;
#[cfg(test)]
mod expected_tests;
#[cfg(test)]
mod library_types_tests;
#[cfg(test)]
mod postfix_tests;
#[cfg(test)]
mod top_level_tests;
#[cfg(test)]
mod types_tests;
#[cfg(test)]
mod unclosed_tests;
