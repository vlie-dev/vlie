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
pub mod cursor;
pub mod cursor_token;
pub mod expected;
mod implicit;
mod imports;
pub mod items;
pub mod library_types;
mod members;
mod named_arguments;
mod names;
mod overrides;
mod postfix;
pub mod ranking;
mod receiver;
mod request;
mod syntax;
mod top_level;
pub mod types;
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
pub fn guarded(db: &dyn Db, offset: TextSize, work: impl FnOnce() -> Completions) -> Completions {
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
    #[cfg(feature = "test-utils")]
    inject_panic();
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

#[cfg(feature = "test-utils")]
thread_local! {
    pub static PANIC_IN_GATHER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Panics when the running test asked `gather` to, standing in for a
/// candidate provider that breaks.
#[cfg(feature = "test-utils")]
fn inject_panic() {
    if PANIC_IN_GATHER.get() {
        panic!("injected provider panic");
    }
}
