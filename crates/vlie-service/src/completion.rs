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

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_def::{ImportItem, MemberDeclKind, MemberItem, TypeRef};
use vlie_hir::{DefKind, MemberId};
use vlie_parser::positioning::significant_token_before;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_resolve::CompletionCandidateKind;
use vlie_salsa::{AvailabilityLevel, Db, DeclOrigin, SourceFile, TypeId};
use vlie_types::{Type, TypeKind};

use crate::access::Access;

use crate::hover::{param_text, parameters, type_ref_text};
use crate::implementation::{all_supertypes, class_of};
use crate::importable::{
    classpath_type_is_nameable, classpath_types, workspace_type_is_importable,
};
use crate::navigation::{NavTarget, def_target, file_package, type_decl};
use crate::symbol::SymbolId;

mod callables;
mod cursor;
mod members;
mod postfix;
mod receiver;
mod syntax;
mod unlowered;

use self::cursor::CursorSyntax;
use self::members::members as collect_members;
use self::receiver::{
    Receiver, Value, named_type, receiver_before, receiver_class, receiver_value, type_qualifier,
};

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

/// The most items a list holds (REQ-1347).
const LIMIT: usize = 100;

/// The most candidates a list is chosen from (REQ-1347).
const GATHERED: usize = 1_000;

/// How near a name is to the cursor where a plain name is completed
/// (REQ-8775). A nearer group ranks above every candidate of a farther one,
/// whatever the numeric bonuses of its members.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Locality {
    /// A keyword, or a local or parameter in scope.
    Scope,
    /// A member of an enclosing class, or a member type the cursor sees
    /// without an import.
    Member,
    /// A type the file names without an import: its own, its package's, an
    /// imported one or an implicit one.
    Near,
    /// A type that needs an import or a qualified name.
    Remote,
}

impl Locality {
    /// The score a candidate of this group gains. The bands are wider than
    /// the spread of every other bonus and penalty, and the score is what
    /// orders the list, so the group holds wherever the list is sorted again.
    const fn band(self) -> i32 {
        match self {
            Locality::Scope => 3_000,
            Locality::Member => 2_000,
            Locality::Near => 1_000,
            Locality::Remote => 0,
        }
    }

    /// The group of the type `item` that `types` offers: one that carries an
    /// import, or the qualified name its import would clash on, is remote.
    fn of_type(item: &CompletionItem) -> Locality {
        if item.import.is_some() || item.insert.is_some() {
            Locality::Remote
        } else {
            Locality::Near
        }
    }

    /// Move `item` into this group.
    fn place(self, mut item: CompletionItem) -> CompletionItem {
        item.score += self.band();
        item
    }
}

/// Where the cursor is.
enum Context<'db> {
    /// After `receiver.` or `receiver?.`, or after `Type.` for statics and
    /// member types.
    Members {
        owner: TypeId<'db>,
        statics: bool,
        value: Value<'db>,
    },
    /// After `Type.` where only a type can go: in a type, or after `new`.
    MemberTypes { owner: TypeId<'db> },
    /// After `array.`, in Java.
    ArrayMembers,
    /// After `value.` where the value's type is unknown, which nothing can
    /// follow that completion could name (REQ-9330).
    Untyped,
    /// After `receiver::`, with the value extensions are read for.
    MethodReference {
        owner: TypeId<'db>,
        value: Option<Value<'db>>,
    },
    /// After a Kotlin `::` with no qualifier.
    CallableReference,
    /// After `@`.
    Annotation,
    /// In an import, after the qualifier written so far.
    Import { qualifier: String },
    /// Where only a type can go.
    Type,
    /// Anywhere else.
    Name,
}

mod expected;

struct Site<'db> {
    access: Access<'db>,
    offset: TextSize,
    expected: Option<Type<'db>>,
}

/// One inline suggestion: the text that replaces `replace`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSuggestion {
    /// The typed prefix the text replaces.
    pub replace: TextRange,
    /// The whole text, the prefix included.
    pub text: String,
}

/// The inline suggestion at `offset` in `file`: the candidate completion
/// ranks first (REQ-9836), as plain text. Nothing is suggested before a
/// prefix is typed, because a suggestion at every stop of the cursor
/// would cover the code being read; when the top two candidates tie,
/// because the first is then no better a guess than the second; or when
/// the first needs an import, which accepting inline text doesn't add.
pub fn inline_completion(
    db: &dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<InlineSuggestion> {
    inline_suggestion(completion(db, file, offset))
}

/// The inline suggestion `found` gives, under the rules of
/// [`inline_completion`]. A caller that re-ranks `found` first, such as the
/// language server adding session recency, suggests the candidate its own
/// list ranks first.
pub fn inline_suggestion(found: Completions) -> Option<InlineSuggestion> {
    if found.replace.is_empty() {
        return None;
    }
    // A template rewrites more than the typed prefix, which inline text
    // can't.
    let mut ranked = found.items.into_iter().filter(|i| i.remove.is_none());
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
pub fn completion(db: &dyn Db, file: SourceFile, offset: TextSize) -> Completions {
    guarded(db, offset, || gather(db, file, offset))
}

/// Run `work`, answering an empty incomplete list at `offset` when it
/// panics. A `salsa::Cancelled` unwinds on: a `PropagatedPanic` is a panic on
/// another thread unless the revision was cancelled, which the probe tells.
fn guarded(db: &dyn Db, offset: TextSize, work: impl FnOnce() -> Completions) -> Completions {
    // `AssertUnwindSafe`: `work` reads the database and builds a fresh value;
    // Salsa releases a query an unwind leaves and re-executes it later.
    match vlie_common::isolation::catch(std::panic::AssertUnwindSafe(work)) {
        Ok(found) => found,
        Err(payload) => {
            match payload.downcast_ref::<salsa::Cancelled>() {
                Some(salsa::Cancelled::PropagatedPanic) => db.unwind_if_revision_cancelled(),
                Some(_) => std::panic::resume_unwind(payload),
                None => {}
            }
            tracing::warn!("completion panicked and answered an empty list");
            Completions {
                items: Vec::new(),
                replace: TextRange::empty(offset),
                incomplete: true,
            }
        }
    }
}

fn gather(db: &dyn Db, file: SourceFile, offset: TextSize) -> Completions {
    #[cfg(test)]
    tests::inject_panic();
    let level = db.availability();
    let partial = level < AvailabilityLevel::FullSemantic;
    if level == AvailabilityLevel::Lexical {
        return Completions {
            items: Vec::new(),
            replace: TextRange::empty(offset),
            incomplete: true,
        };
    }
    let source = file.content(db);
    if !source.is_char_boundary(usize::from(offset)) {
        return Completions {
            items: Vec::new(),
            replace: TextRange::empty(offset),
            incomplete: partial,
        };
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let kotlin = file.language(db) != Language::Java;
    match cursor_token(&root, offset, kotlin) {
        CursorToken::Code => {}
        CursorToken::Text => {
            return Completions {
                items: Vec::new(),
                replace: TextRange::empty(offset),
                incomplete: partial,
            };
        }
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
        return syntax::syntax_candidates(&root, before.as_ref(), kotlin, &prefix, replace);
    }
    let cursor = CursorSyntax::new(&root, source, replace, file.language(db));
    let context = if cursor.context_anchor().is_some_and(|anchor| {
        anchor.parent_ancestors().any(|node| {
            matches!(node.kind(), SyntaxKind::PARAM | SyntaxKind::KT_PARAM)
                && node.children().any(|child| {
                    if !child.text_range().contains_range(anchor.text_range()) {
                        return false;
                    }
                    let written = if kotlin {
                        vlie_def::kotlin_type_ref(&child)
                    } else {
                        vlie_def::java_type_ref(&child)
                    };
                    !matches!(written, TypeRef::Error)
                })
        })
    }) {
        Context::Type
    } else {
        let original = context(db, file, before.as_ref(), replace.start());
        if matches!(original, Context::Untyped | Context::Name) {
            let recovered = context(db, file, cursor.before.as_ref(), replace.start());
            if matches!(recovered, Context::Name) {
                original
            } else {
                recovered
            }
        } else {
            original
        }
    };
    let access = Access::at(db, file, &root, replace.start());
    let expected = expected::expected_type(&access, &root, replace.start())
        .or_else(|| expected::expected_from_cursor(&access, &cursor, replace.start()));
    let site = Site {
        access,
        expected,
        offset: replace.start(),
    };
    let mut gathered: Vec<CompletionItem> = match &context {
        Context::Members {
            owner,
            statics,
            value,
        } => {
            let mut found = members(&site, *owner, Some(*statics));
            if *statics {
                found.extend(member_types(&site.access, *owner));
                if kotlin {
                    found.extend(object_members(&site, *owner, value, &prefix));
                }
            } else {
                // A smart cast can narrow a value to several classes.
                for class in receiver::intersected_classes(db, value.ty) {
                    if class != *owner {
                        found.extend(members(&site, class, Some(false)));
                    }
                }
                if kotlin && !value.is_super {
                    let extensions = callables::extensions(&site, value, &prefix);
                    callables::add_unhidden(&mut found, extensions);
                }
            }
            found
        }
        Context::MemberTypes { owner } => member_types(&site.access, *owner),
        Context::ArrayMembers => array_members(&site),
        Context::Untyped => Vec::new(),
        Context::MethodReference { owner, value } => {
            let mut found = members(&site, *owner, None);
            if kotlin && let Some(value) = value {
                let extensions = callables::extensions(&site, value, &prefix);
                callables::add_unhidden(&mut found, extensions);
            }
            references_only(found, kotlin)
        }
        Context::CallableReference => callable_references(&site, &root, replace.start(), &prefix),
        Context::Annotation => annotation_types(db, file, kotlin, &prefix),
        Context::Import { qualifier } => imports(db, qualifier),
        Context::Type => {
            let mut found = types(db, file, kotlin, |_| true);
            let in_scope = enclosing_member_types(&site.access);
            drop_named(&mut found, &in_scope);
            found.extend(in_scope);
            found
        }
        Context::Name => names(&site, &root, replace.start(), &prefix),
    };
    let lowered = prefix.to_lowercase();
    gathered
        .retain(|item| prefix.is_empty() || name_score(&item.label, &prefix, &lowered).is_some());
    // Unset until the server's first background collection ends, and then
    // the counts of this request's own revision (ADR-0452).
    let stats = db.completion_stats().map(|s| s.counts(db).clone());
    let receiver = match &context {
        Context::Members { owner, .. }
        | Context::MemberTypes { owner }
        | Context::MethodReference { owner, .. } => crate::symbol::type_index_key(db, *owner),
        _ => None,
    };
    let expected_symbol = expected
        .and_then(|ty| class_of(db, ty))
        .and_then(|tid| SymbolId::of(db, &DefKind::Type(tid)));
    let expected_key = expected_symbol.as_ref().map(SymbolId::index_key);
    for item in &mut gathered {
        item.score += name_score(&item.label, &prefix, &lowered).unwrap_or(0);
        if item.deprecated {
            item.score -= 50;
        }
        if matches!(context, Context::Type)
            && let Some(expected) = expected
        {
            item.score +=
                expected::type_name_match(&site.access, item, expected, expected_symbol.as_ref());
        }
        if let (Some(stats), Some(symbol)) = (&stats, &item.symbol) {
            let key = symbol.index_key();
            item.score += usage_points(stats, receiver.as_ref(), expected_key.as_ref(), &key);
        }
    }
    // The statement keywords a statement start requires stay whatever the
    // cap cuts (REQ-9318), in their rank among the rest.
    let start =
        matches!(context, Context::Name) && statement_start(before.as_ref(), replace.start());
    let (mut required, ranked) = rank_candidates(gathered, start, kotlin);
    // The postfix templates rank after every member, and stay whatever the
    // cap cuts (REQ-9340).
    if let (
        Context::Members {
            owner,
            statics: false,
            ..
        },
        Some(dot),
    ) = (&context, before.as_ref())
        && kotlin
        && dot.text() == "."
        && let Some(receiver) = receiver_before(dot)
        && receiver.kind() != SyntaxKind::KT_SUPER_EXPR
    {
        let subject = postfix::Subject {
            owner: *owner,
            // A receiver with no inferred type may be null, so `if` and
            // `for` wait for a known type.
            nullable: receiver::receiver_admits_null(db, file, &receiver).unwrap_or(true),
        };
        required.extend(postfix::items(
            &site,
            source,
            dot,
            &receiver,
            &subject,
            replace.start(),
            |label| name_score(label, &prefix, &lowered).is_some(),
        ));
    }
    let room = LIMIT - required.len();
    let annotations = matches!(context, Context::Annotation);
    // A classpath type the file can't name, or after `@` one that isn't an
    // annotation, is dropped here, in rank order and only until the list is
    // full, because asking decodes its stub. After `@` with no prefix most
    // classpath candidates aren't annotations, so the walk also stops after
    // `2 * LIMIT` drops and leaves the rest to the next keystroke.
    let mut kept = Vec::with_capacity(LIMIT + 1);
    let mut dropped = 0;
    let mut cut_short = false;
    for item in ranked {
        if kept.len() > room {
            break;
        }
        if dropped == 2 * LIMIT {
            cut_short = true;
            break;
        }
        let library_type = item.target.is_none()
            && matches!(
                item.kind,
                CompletionKind::Class | CompletionKind::Interface | CompletionKind::Enum
            );
        if library_type
            && let Some(fqn) = &item.detail
            && (!classpath_type_is_nameable(db, file, fqn)
                || annotations && !classpath_type_is_annotation(db, fqn))
        {
            dropped += 1;
            continue;
        }
        kept.push(item);
    }
    let incomplete = cut_short || kept.len() > room;
    if kotlin {
        kept.iter_mut().for_each(quote_name);
    }
    Completions {
        items: capped(kept, required),
        replace,
        incomplete,
    }
}

/// Have `item` insert its name in backticks when Kotlin reads it as a name
/// only so: a function named by a sentence, or a Java member named `in`.
fn quote_name(item: &mut CompletionItem) {
    if item.kind == CompletionKind::Keyword || item.insert.is_some() {
        return;
    }
    let Some(quoted) = crate::rename::kotlin_quoted(&item.label) else {
        return;
    };
    if let Some(arguments) = item
        .snippet
        .as_deref()
        .and_then(|snippet| snippet.strip_prefix(item.label.as_str()))
    {
        item.snippet = Some(format!("{quoted}{arguments}"));
    }
    item.insert = Some(quoted);
}

/// Rank distinct candidates, keep the best `GATHERED` of them whatever order
/// they were gathered in (REQ-1347), and reserve matching statement keywords
/// before the result cap or classpath checks drop lower-ranked items
/// (REQ-9318).
fn rank_candidates(
    mut gathered: Vec<CompletionItem>,
    statement_start: bool,
    kotlin: bool,
) -> (Vec<CompletionItem>, Vec<CompletionItem>) {
    let mut seen = FxHashSet::default();
    gathered.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    gathered.retain(|i| seen.insert((i.label.clone(), i.kind, i.detail.clone(), i.import.clone())));
    if !statement_start {
        gathered.truncate(GATHERED);
        return (Vec::new(), gathered);
    }
    let keywords = if kotlin {
        KOTLIN_STATEMENT_KEYWORDS
    } else {
        JAVA_STATEMENT_KEYWORDS
    };
    let (required, mut rest): (Vec<_>, Vec<_>) = gathered
        .into_iter()
        .partition(|i| i.kind == CompletionKind::Keyword && keywords.contains(&i.label.as_str()));
    rest.truncate(GATHERED - required.len());
    (required, rest)
}

/// Restore the reserved items, the statement keywords of a statement start
/// and the postfix templates, in rank order within the result limit.
fn capped(mut items: Vec<CompletionItem>, required: Vec<CompletionItem>) -> Vec<CompletionItem> {
    items.truncate(LIMIT - required.len());
    if !required.is_empty() {
        items.extend(required);
        items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    }
    items
}

/// Where the cursor is, as far as the syntax tree alone tells, from the
/// token `before` typed last.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Position {
    /// In an import directive, where only types and packages go (REQ-1353).
    Import,
    /// After `.`, `?.` or `::`, where the qualifier decides what follows.
    Qualified,
    /// After `@`.
    Annotation,
    /// Where only a type can go.
    Type,
    /// Anywhere else.
    Name,
}

fn position(before: Option<&SyntaxToken>) -> Position {
    let Some(before) = before else {
        return Position::Name;
    };
    let in_import = before.parent_ancestors().any(|n| {
        matches!(
            n.kind(),
            SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
        )
    });
    if in_import {
        return Position::Import;
    }
    match before.text() {
        "." | "?." | "::" => Position::Qualified,
        "@" => Position::Annotation,
        "new" | "extends" | "implements" | "throws" | "instanceof" | "is" | "as" | "as?" => {
            Position::Type
        }
        ":" if before.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::KT_PARAM | SyntaxKind::KT_PROPERTY_DECL | SyntaxKind::KT_FUN_DECL
            )
        }) =>
        {
            Position::Type
        }
        _ => Position::Name,
    }
}

/// Whether the cursor, after the token `before`, starts a statement: right
/// after a block's `{`, a case label, a statement header's `)`, `else` or
/// `do`, or after a statement of a block that ends there, with `;` or `}` in
/// Java and with a line break in Kotlin.
fn statement_start(before: Option<&SyntaxToken>, at: TextSize) -> bool {
    let Some(before) = before else {
        return false;
    };
    let holds_statements = |n: &SyntaxNode| {
        matches!(
            n.kind(),
            SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK | SyntaxKind::SWITCH_CASE
        )
    };
    let parent = before.parent();
    let opens = match before.text() {
        "{" | ":" => parent.as_ref().is_some_and(holds_statements),
        "->" => parent.is_some_and(|p| p.kind() == SyntaxKind::SWITCH_RULE),
        ")" | "else" | "do" => parent.is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::IF_STMT
                    | SyntaxKind::WHILE_STMT
                    | SyntaxKind::FOR_STMT
                    | SyntaxKind::FOR_EACH_STMT
                    | SyntaxKind::DO_WHILE_STMT
            )
        }),
        _ => false,
    };
    if opens {
        return true;
    }
    let end = before.text_range().end();
    let ends_statement = before
        .parent_ancestors()
        .take_while(|n| n.text_range().end() == end)
        .any(|n| n.parent().is_some_and(|p| holds_statements(&p)));
    if !ends_statement {
        return false;
    }
    if matches!(before.text(), ";" | "}") {
        return true;
    }
    // A Kotlin statement ends at a line break.
    std::iter::successors(before.next_token(), SyntaxToken::next_token)
        .take_while(|t| t.text_range().start() < at)
        .any(|t| t.kind() == SyntaxKind::NEWLINE)
}

/// The annotation types an `@` can name, matching `prefix` (REQ-9332): the
/// workspace's by their declaration, and the classpath types the file names
/// without an import, `java.lang`'s and the imported ones, by their stubs,
/// checked here whatever their number, so the ranking's walk never drops one
/// of them for its budget. A classpath type that needs an import is left to
/// that walk, which decodes stubs only until the list is full.
fn annotation_types(
    db: &dyn Db,
    file: SourceFile,
    kotlin: bool,
    prefix: &str,
) -> Vec<CompletionItem> {
    let lowered = prefix.to_lowercase();
    let mut found = types(db, file, kotlin, |k| {
        k == crate::structure::SymbolKind::Annotation
    });
    found.retain(|item| {
        let in_scope = item.target.is_none() && item.import.is_none() && item.insert.is_none();
        if !in_scope {
            return true;
        }
        name_score(&item.label, prefix, &lowered).is_some()
            && item.detail.as_deref().is_some_and(|fqn| {
                classpath_type_is_annotation(db, fqn) && classpath_type_is_nameable(db, file, fqn)
            })
    });
    found
}

/// Whether the classpath class `fqn` is an annotation interface. It decodes
/// the class's stub, so it is asked only of the candidates a list keeps.
fn classpath_type_is_annotation(db: &dyn Db, fqn: &str) -> bool {
    let (package, name) = fqn.rsplit_once('.').unwrap_or(("", fqn));
    vlie_def::classpath_type_id(db, package, name).is_some_and(|tid| {
        vlie_def::type_decl(db, tid).kind(db) == vlie_def::DeclKind::AnnotationDecl
    })
}

/// The points a candidate's project usage gives (SPC-0300): from the first
/// count that applies, the receiver's member count in a member access, else
/// the count for the expected class, else the overall count, `n` uses give
/// `min(25, round(8 * ln(1 + n)))`, enough to reorder candidates of one
/// locality and never enough to outrank a type match.
fn usage_points(
    stats: &vlie_salsa::UsageCounts,
    receiver: Option<&SmolStr>,
    expected: Option<&SmolStr>,
    key: &SmolStr,
) -> i32 {
    let by = |table: &FxHashMap<(SmolStr, SmolStr), u32>, class: Option<&SmolStr>| {
        class.and_then(|c| table.get(&(c.clone(), key.clone())).copied())
    };
    let count = by(&stats.by_receiver, receiver)
        .or_else(|| by(&stats.by_expected, expected))
        .or_else(|| stats.overall.get(key).copied())
        .unwrap_or(0);
    let points = (8.0 * f64::from(count).ln_1p()).round();
    points.min(25.0) as i32
}

/// Whether `token` is a word token whose prefix before the cursor can be a
/// typed name or member prefix: an identifier, an alphabetic/underscore
/// keyword, or a boolean/null literal (`true`, `false`, `null`).
fn is_word_token(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::IDENT
        || ((token.kind().is_keyword()
            || matches!(
                token.kind(),
                SyntaxKind::BOOL_LITERAL | SyntaxKind::NULL_LITERAL
            ))
            && token.text().chars().all(|c| c.is_alphabetic() || c == '_'))
}

/// The word characters before the cursor and their range.
fn typed_prefix(root: &SyntaxNode, offset: TextSize) -> (String, TextRange) {
    match vlie_parser::positioning::token_at_offset(root, offset).left_biased() {
        Some(token) if is_word_token(&token) && token.text_range().start() < offset => {
            let start = token.text_range().start();
            let length = usize::from(offset - start);
            (
                token.text()[..length].trim_start_matches('`').to_owned(),
                TextRange::new(start, offset),
            )
        }
        _ => (String::new(), TextRange::empty(offset)),
    }
}

/// What the token holding the cursor makes of it.
enum CursorToken {
    /// Code, whose context the tokens before the cursor give.
    Code,
    /// Text the user writes, a string or a comment, where no name completes
    /// (REQ-9314).
    Text,
    /// A block or inline Javadoc tag, excluding the opening punctuation.
    Tag {
        typed: String,
        replace: TextRange,
        tags: &'static [&'static str],
    },
}

/// The block tags of the JDK 25 documentation comment specification, the
/// tags a doc comment's line can start with.
const BLOCK_TAGS: &[&str] = &[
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
    "version",
];

/// Reads the token that holds `offset`: one that starts before the cursor
/// and ends after it, or ends at it while still open, such as a line comment
/// or a string missing its closing quote. A cursor at a token's start is
/// before it, so the token ending there is the one asked about.
fn cursor_token(root: &SyntaxNode, offset: TextSize, kotlin: bool) -> CursorToken {
    for token in vlie_parser::positioning::token_at_offset(root, offset) {
        let range = token.text_range();
        if range.start() >= offset || (range.end() == offset && !open_at_end(&token)) {
            continue;
        }
        return match token.kind() {
            SyntaxKind::STRING_LITERAL
            | SyntaxKind::TEXT_BLOCK
            | SyntaxKind::CHAR_LITERAL
            | SyntaxKind::STRING_TEMPLATE_START
            | SyntaxKind::STRING_TEMPLATE_PART
            | SyntaxKind::STRING_TEMPLATE_END
            | SyntaxKind::LINE_COMMENT
            | SyntaxKind::BLOCK_COMMENT => CursorToken::Text,
            // KDoc tags aren't offered, so a Kotlin doc comment is text.
            SyntaxKind::DOC_COMMENT if kotlin => CursorToken::Text,
            SyntaxKind::DOC_COMMENT => doc_tag(&token, offset).unwrap_or(CursorToken::Text),
            _ => CursorToken::Code,
        };
    }
    CursorToken::Code
}

/// Whether a cursor at the end of `token` is still inside it: a line comment
/// runs to the line's end, a Kotlin string's opening quote or text part is
/// followed by more of the string, and a block comment or a literal missing
/// its closing delimiter holds the text typed after it.
fn open_at_end(token: &SyntaxToken) -> bool {
    let text = token.text();
    let closed_by = |quote: &str, shortest: usize| {
        let Some(body) = text.strip_suffix(quote) else {
            return false;
        };
        let escapes = body.chars().rev().take_while(|c| *c == '\\').count();
        text.len() >= shortest && escapes % 2 == 0
    };
    match token.kind() {
        SyntaxKind::LINE_COMMENT
        | SyntaxKind::STRING_TEMPLATE_START
        | SyntaxKind::STRING_TEMPLATE_PART => true,
        SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT => !closed_by("*/", 4),
        SyntaxKind::STRING_LITERAL => !closed_by("\"", 2),
        SyntaxKind::CHAR_LITERAL => !closed_by("'", 2),
        SyntaxKind::TEXT_BLOCK => !closed_by("\"\"\"", 6),
        _ => false,
    }
}

const INLINE_TAGS: &[&str] = &[
    "code",
    "docRoot",
    "index",
    "inheritDoc",
    "link",
    "linkplain",
    "literal",
    "return",
    "snippet",
    "summary",
    "systemProperty",
    "value",
];

fn doc_tag(comment: &SyntaxToken, offset: TextSize) -> Option<CursorToken> {
    let before = comment
        .text()
        .get(..usize::from(offset - comment.text_range().start()))?;
    let (start, typed) = before.rsplit_once('@')?;
    if !typed.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let tags = if start.ends_with('{') {
        INLINE_TAGS
    } else {
        let line = match start.rfind(['\n', '\r']) {
            Some(end) => &start[end + 1..],
            None => start.strip_prefix("/**")?,
        };
        if !line.trim_start().trim_start_matches('*').trim().is_empty() {
            return None;
        }
        BLOCK_TAGS
    };
    let replace = TextRange::new(offset - TextSize::of(typed), offset);
    Some(CursorToken::Tag {
        typed: typed.to_owned(),
        replace,
        tags,
    })
}

fn doc_tags(typed: &str, replace: TextRange, tags: &[&str]) -> Completions {
    let lowered = typed.to_lowercase();
    let mut items: Vec<CompletionItem> = tags
        .iter()
        .filter_map(|tag| {
            let score = name_score(tag, typed, &lowered)?;
            Some(CompletionItem {
                score,
                ..simple_item((*tag).to_owned(), CompletionKind::Keyword)
            })
        })
        .collect();
    items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    Completions {
        items,
        replace,
        incomplete: false,
    }
}

fn context<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    before: Option<&SyntaxToken>,
    at: TextSize,
) -> Context<'db> {
    let Some(before) = before else {
        return Context::Name;
    };
    let in_import = before.parent_ancestors().any(|n| {
        matches!(
            n.kind(),
            SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
        )
    });
    if in_import {
        let import = before.parent_ancestors().find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
            )
        });
        let qualifier: Vec<String> = import
            .into_iter()
            .flat_map(|n| crate::navigation::name_segments(&n))
            .filter(|t| t.text_range().end() <= before.text_range().end())
            .map(|t| t.text().to_owned())
            .collect();
        return Context::Import {
            qualifier: qualifier.join("."),
        };
    }
    match before.text() {
        "." | "?." | "::" => {
            if let Some(qualifier) = type_qualifier(before) {
                // `java.util.` in a type position is a package qualifier.
                return named_type(db, file, &qualifier)
                    .map_or(Context::Type, |owner| Context::MemberTypes { owner });
            }
            let kotlin = file.language(db) != Language::Java;
            let Some(receiver) = receiver_before(before) else {
                return if kotlin && unqualified_reference(before) {
                    Context::CallableReference
                } else {
                    Context::Untyped
                };
            };
            let value = |owner| receiver_value(db, file, &receiver, owner);
            match (receiver_class(db, file, &receiver, kotlin), before.text()) {
                (None, _) => Context::Untyped,
                (Some(Receiver::Package), _) => Context::Type,
                (Some(Receiver::Array), "::") => {
                    vlie_def::resolve_type_id(db, "java.lang", "Object").map_or(
                        Context::Untyped,
                        |owner| Context::MethodReference { owner, value: None },
                    )
                }
                (Some(Receiver::Array), _) => Context::ArrayMembers,
                (Some(Receiver::Type(owner) | Receiver::Value(owner)), "::") => {
                    Context::MethodReference {
                        owner,
                        value: Some(value(owner)),
                    }
                }
                (Some(Receiver::Type(owner)), _) => Context::Members {
                    owner,
                    statics: true,
                    value: value(owner),
                },
                (Some(Receiver::Value(owner)), _) => Context::Members {
                    owner,
                    statics: false,
                    value: value(owner),
                },
            }
        }
        "@" => Context::Annotation,
        "new" | "extends" | "implements" | "throws" | "instanceof" | "is" | "as" | "as?" => {
            Context::Type
        }
        ":" if before.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                SyntaxKind::KT_PARAM | SyntaxKind::KT_PROPERTY_DECL | SyntaxKind::KT_FUN_DECL
            )
        }) =>
        {
            Context::Type
        }
        _ => {
            let _ = at;
            Context::Name
        }
    }
}

/// Whether the `::` token starts its callable reference.
fn unqualified_reference(operator: &SyntaxToken) -> bool {
    operator.parent().is_some_and(|parent| {
        parent.kind() == SyntaxKind::KT_CALLABLE_REF
            && parent
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| !t.kind().is_trivia())
                .as_ref()
                == Some(operator)
    })
}

/// What a Kotlin type name reaches as a value: the members and extensions of
/// its companion object, or the extensions of the object it names.
fn object_members<'db>(
    site: &Site<'db>,
    owner: TypeId<'db>,
    value: &Value<'db>,
    prefix: &str,
) -> Vec<CompletionItem> {
    let db = site.access.db;
    let companion = vlie_def::companion_type_id(db, owner);
    let object = companion.or_else(|| {
        let kind = crate::navigation::type_decl(db, site.access.view, owner).kind(db);
        matches!(
            kind,
            vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject
        )
        .then_some(owner)
    });
    let Some(object) = object else {
        return Vec::new();
    };
    let mut found =
        companion.map_or_else(Vec::new, |companion| members(site, companion, Some(false)));
    let value = Value::of_class(db, site.access.view, value.func, object);
    let extensions = callables::extensions(site, &value, prefix);
    callables::add_unhidden(&mut found, extensions);
    found
}

/// The candidates of `found` a `::` can refer to: a Java method, or a Kotlin
/// function or property.
fn references_only(found: Vec<CompletionItem>, kotlin: bool) -> Vec<CompletionItem> {
    found
        .into_iter()
        .filter(|item| match item.kind {
            CompletionKind::Method | CompletionKind::Function => true,
            CompletionKind::Property | CompletionKind::Field => kotlin,
            _ => false,
        })
        .map(|mut item| {
            item.snippet = None;
            item
        })
        .collect()
}

/// What a Kotlin `::name` can refer to: the local functions, the functions
/// and properties of the classes around the cursor, and the top-level ones
/// in scope.
fn callable_references(
    site: &Site<'_>,
    root: &SyntaxNode,
    at: TextSize,
    prefix: &str,
) -> Vec<CompletionItem> {
    let last = significant_token_before(root, at);
    let gap = TextRange::new(last.as_ref().map_or(at, |t| t.text_range().end()), at);
    let (db, file) = (site.access.db, site.access.file);
    // A local variable has no reference, a local function has one.
    let mut found =
        crate::cursor_scope::cursor_scope(db, file, root, gap).map_or_else(Vec::new, |cursor| {
            let mut visible = vlie_resolve::visible_names_at(
                db,
                cursor.func,
                cursor.scope,
                vlie_resolve::Namespace::Value,
                None,
            );
            visible.retain(|candidate| declares_function(db, cursor.func, candidate));
            let mut functions = locals(site, root, at, last.as_ref(), &cursor, &visible);
            for function in &mut functions {
                function.kind = CompletionKind::Function;
            }
            functions
        });
    for &class in &site.access.classes {
        found.extend(members(site, class, None));
    }
    found.extend(callables::references(site, prefix));
    references_only(found, true)
}

/// Whether the local `candidate`, visible in the body of `func`, is a local
/// function.
fn declares_function<'db>(
    db: &'db dyn Db,
    func: vlie_hir::FunctionLoc<'db>,
    candidate: &vlie_resolve::CompletionCandidate<'db>,
) -> bool {
    let (func, binding) = match candidate.kind {
        CompletionCandidateKind::Local(binding) => (func, binding),
        CompletionCandidateKind::Captured { owner, binding } => (owner, binding),
        _ => return false,
    };
    vlie_hir::function_body(db, func)
        .source_map
        .binding_map_back
        .get(binding)
        .and_then(Option::as_ref)
        .is_some_and(|ptr| ptr.kind == SyntaxKind::KT_FUN_DECL)
}

fn members<'db>(
    site: &Site<'db>,
    owner: TypeId<'db>,
    statics: Option<bool>,
) -> Vec<CompletionItem> {
    let db = site.access.db;
    let file = site.access.file;
    let kotlin = file.language(db) != Language::Java;
    collect_members(db, file, owner, statics, kotlin, site.offset)
}

/// The member types of `owner` and its supertypes the cursor can reach
/// (REQ-9322): a private one inside its own top-level class only, and a
/// package-private one inside its own package only, as for members.
fn member_types<'db>(access: &Access<'db>, owner: TypeId<'db>) -> Vec<CompletionItem> {
    let db = access.db;
    let view = access.view;
    let mut out = Vec::new();
    let mut seen: FxHashSet<SmolStr> = FxHashSet::default();
    for (depth, tid) in std::iter::once(owner)
        .chain(all_supertypes(db, view, owner))
        .enumerate()
    {
        for name in declared_member_type_names(db, tid) {
            if !seen.insert(name.clone()) {
                continue;
            }
            let Some(nested) = vlie_def::declared_nested_type_id(db, tid, &name) else {
                continue;
            };
            let decl = type_decl(db, view, nested);
            let fqn = nested.fqn(db);
            if !access.visible(tid, decl.visibility(db), None) {
                continue;
            }
            let kind = match decl.kind(db) {
                vlie_def::DeclKind::Interface
                | vlie_def::DeclKind::AnnotationDecl
                | vlie_def::DeclKind::FunInterface => CompletionKind::Interface,
                vlie_def::DeclKind::Enum => CompletionKind::Enum,
                _ => CompletionKind::Class,
            };
            let symbol = DefKind::Type(nested);
            let dotted = std::iter::once(fqn.package.as_str())
                .filter(|p| !p.is_empty())
                .chain(fqn.class_path.iter().map(SmolStr::as_str))
                .collect::<Vec<_>>()
                .join(".");
            out.push(CompletionItem {
                detail: Some(dotted),
                target: def_target(db, &symbol),
                symbol: SymbolId::of(db, &symbol),
                score: if depth == 0 { 40 } else { 35 },
                ..simple_item(name.to_string(), kind)
            });
        }
    }
    out
}

/// The simple names of the member types `tid` itself declares: from its
/// item tree for a source class, and from the classpath index for a class
/// file.
fn declared_member_type_names(db: &dyn Db, tid: TypeId<'_>) -> Vec<SmolStr> {
    let fqn = tid.fqn(db);
    match tid.origin(db) {
        DeclOrigin::Source(file) => {
            let Some(source) = db.lookup_file(file) else {
                return Vec::new();
            };
            let tree = vlie_def::queries::item_tree(db, source);
            vlie_def::class_item_for_fqn(tree, &fqn)
                .into_iter()
                .flat_map(|class| class.members.iter())
                .filter_map(|member| match member {
                    MemberItem::Nested(nested) => {
                        nested.name.as_ref().map(|n| SmolStr::new(n.as_str()))
                    }
                    _ => None,
                })
                .collect()
        }
        DeclOrigin::Bytecode => {
            let classes = fqn.class_path.join("$");
            let binary = if fqn.package.is_empty() {
                classes
            } else {
                format!("{}.{classes}", fqn.package)
            };
            classpath_member_types(db)
                .get(binary.as_str())
                .cloned()
                .unwrap_or_default()
        }
        _ => Vec::new(),
    }
}

/// The members of an array (JLS 10.7): `length`, `clone()`, and the
/// instance members of `Object`, whose own `clone()` the array's replaces.
fn array_members(site: &Site<'_>) -> Vec<CompletionItem> {
    let db = site.access.db;
    let mut out = vec![
        CompletionItem {
            detail: Some("int".to_owned()),
            score: 40
                + expected::type_match(
                    &site.access,
                    Some(Type::new_primitive(db, vlie_types::PrimitiveType::Int)),
                    site.expected,
                ),
            ..simple_item("length".to_owned(), CompletionKind::Field)
        },
        CompletionItem {
            snippet: Some("clone()".to_owned()),
            score: 40,
            ..simple_item("clone".to_owned(), CompletionKind::Method)
        },
    ];
    if let Some(object) = vlie_def::resolve_type_id(db, "java.lang", "Object") {
        out.extend(
            members(site, object, Some(false))
                .into_iter()
                .filter(|item| item.label != "clone"),
        );
    }
    out
}

/// The completion item of one member, with its signature as detail and a
/// snippet for a method.
fn member_item<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
) -> Option<CompletionItem> {
    let decl = type_decl(db, view, member.owner);
    let found = decl.member(db, member.index)?;
    let (kind, detail, snippet) = match found.kind {
        MemberDeclKind::Method { .. } => {
            let params = parameters(db, view, member);
            let shown: Vec<String> = params
                .iter()
                .map(|(name, ty)| param_text(name.as_deref(), ty, kotlin))
                .collect();
            let snippet = method_snippet(found.name.as_str(), &params, kotlin);
            let kind = if decl.is_kotlin_file_facade(db) {
                CompletionKind::Function
            } else {
                CompletionKind::Method
            };
            let returns = return_type(db, view, member).map(|t| type_ref_text(&t, kotlin));
            let detail = match returns {
                Some(r) if kotlin => format!("({}): {r}", shown.join(", ")),
                Some(r) => format!("{r} ({})", shown.join(", ")),
                None => format!("({})", shown.join(", ")),
            };
            (kind, Some(detail), Some(snippet))
        }
        MemberDeclKind::Field { .. } => (
            CompletionKind::Field,
            field_type(db, view, member).map(|t| type_ref_text(&t, kotlin)),
            None,
        ),
        MemberDeclKind::Property { .. } => (
            CompletionKind::Property,
            field_type(db, view, member).map(|t| type_ref_text(&t, kotlin)),
            None,
        ),
        MemberDeclKind::EnumConstant { .. } => (CompletionKind::EnumMember, None, None),
        MemberDeclKind::Constructor { .. } => return None,
    };
    // The item leads to the declaration the member stands for, a Kotlin
    // property for its Java getter (ADR-0679).
    let symbol = crate::symbol::declared_symbol(
        db,
        view,
        &crate::symbol::member_symbol(member.owner, &found),
    );
    let target = def_target(db, &symbol);
    let id = SymbolId::of(db, &symbol);
    Some(CompletionItem {
        label: found.name.as_str().into(),
        kind,
        detail,
        snippet,
        import: None,
        insert: None,
        deprecated: found
            .annotations
            .iter()
            .any(|a| a.simple_name_is("Deprecated")),
        target,
        symbol: id,
        remove: None,
        score: 0,
    })
}

/// `name(${1:a}, ${2:b})$0`, or `name()` with no parameters. A parameter
/// no name is known for shows its type, which says more than a number.
fn method_snippet(name: &str, params: &[(Option<String>, TypeRef)], kotlin: bool) -> String {
    if params.is_empty() {
        return format!("{name}()");
    }
    let stops: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, (param, ty))| {
            let placeholder = param.clone().unwrap_or_else(|| type_ref_text(ty, kotlin));
            format!(
                "${{{}:{}}}",
                i + 1,
                placeholder.replace(['$', '}', '\\'], "")
            )
        })
        .collect();
    format!("{name}({})$0", stops.join(", "))
}

/// A source method's declared return type, or a library one's.
fn return_type<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<TypeRef> {
    match source_member(db, view, member) {
        Some(MemberItem::Method(f)) => f.return_type,
        Some(_) => None,
        None => type_decl(db, view, member.owner).member_type_ref(db, member.index),
    }
}

/// A source field's or property's declared type, or a library one's.
fn field_type<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<TypeRef> {
    match source_member(db, view, member) {
        Some(MemberItem::Field(f)) => Some(f.type_ref),
        Some(MemberItem::Property(p)) => p.type_ref,
        Some(_) => None,
        None => type_decl(db, view, member.owner).member_type_ref(db, member.index),
    }
}

/// A source member as `view`, whose members its index counts, declares it.
fn source_member(
    db: &dyn Db,
    view: vlie_def::ClassViewKey<'_>,
    member: MemberId<'_>,
) -> Option<MemberItem> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_def::declarations_in(db, view, db.lookup_file(file)?);
    let class = vlie_def::class_item_for_fqn(tree, &member.owner.fqn(db))?;
    class.members.get(member.index as usize).cloned()
}

/// The types a type position can name: the file's own and same-package
/// types, the imported ones, and every other workspace and classpath type
/// with the import it needs.
fn types(
    db: &dyn Db,
    file: SourceFile,
    kotlin: bool,
    keep: impl Fn(crate::structure::SymbolKind) -> bool,
) -> Vec<CompletionItem> {
    let package = file_package(db, file);
    let imports = Imports::of(db, file);
    let here = file.file_id(db);
    // The packages every file of its language imports.
    let implicit: &[&str] = if kotlin {
        vlie_salsa::target_platform_of(db, file.file_id(db)).kotlin_imports()
    } else {
        &["java.lang"]
    };
    let mut out = Vec::new();
    for symbol in crate::workspace_symbols::workspace_types(db) {
        if !keep(symbol.kind) {
            continue;
        }
        let Some(symbol_file) = db.lookup_file(symbol.file) else {
            continue;
        };
        let symbol_package = file_package(db, symbol_file);
        let top_level = symbol.container == symbol_package;
        let fqn: SmolStr = if symbol.container.is_empty() {
            symbol.name.clone()
        } else {
            format!("{}.{}", symbol.container, symbol.name).into()
        };
        let (score, import, insert) = if symbol.file == here {
            (40, None, None)
        } else if top_level && symbol_package == package {
            if imports.clashes(&symbol.name, &fqn) {
                imports.offer(&symbol.name, &fqn)
            } else {
                (20, None, None)
            }
        } else if imports.names(&fqn) {
            (30, None, None)
        } else if top_level
            // A member type of another file is imported by its qualified
            // name (REQ-9334).
            || workspace_type_is_importable(db, file, symbol, &symbol_package)
        {
            imports.offer(&symbol.name, &fqn)
        } else {
            continue;
        };
        out.push(CompletionItem {
            label: symbol.name.clone(),
            kind: type_kind(symbol.kind),
            detail: Some(fqn.to_string()),
            snippet: None,
            import,
            insert,
            deprecated: symbol.deprecated,
            target: Some(NavTarget {
                file: symbol.file,
                full_range: symbol.range,
                focus_range: symbol.selection_range,
            }),
            symbol: Some(SymbolId {
                key: type_key(&symbol_package, &fqn),
                archive: None,
            }),
            remove: None,
            score,
        });
    }
    // Telling a classpath annotation apart needs its stub, so the ranking
    // asks only of the candidates it keeps (REQ-9320).
    for ty in classpath_types(db).iter() {
        let (simple, fqn) = (&ty.simple, &ty.fqn);
        let (score, import, insert) = if imports.clashes(simple, fqn) {
            imports.offer(simple, fqn)
        } else if ty.is_top_level() && ty.package == package {
            (20, None, None)
        } else if imports.names(fqn) || ty.is_top_level() && implicit.contains(&ty.package.as_str())
        {
            (30, None, None)
        } else {
            imports.offer(simple, fqn)
        };
        out.push(CompletionItem {
            label: simple.clone(),
            kind: CompletionKind::Class,
            detail: Some(fqn.to_string()),
            snippet: None,
            import,
            insert,
            deprecated: false,
            target: None,
            symbol: SymbolId::of_classpath_name(db, fqn),
            remove: None,
            score,
        });
    }
    out
}

/// Enclosing and inherited member types need no import: the member types of
/// each class around the cursor, the innermost first.
fn enclosing_member_types(access: &Access<'_>) -> Vec<CompletionItem> {
    let mut in_scope = Vec::new();
    for (depth, &tid) in access.classes.iter().enumerate() {
        for mut item in member_types(access, tid) {
            item.score -= 5 * i32::try_from(depth).unwrap_or(0);
            in_scope.push(item);
        }
    }
    in_scope
}

/// Drop from `types` the types that the member types `in_scope` name, which
/// stand for them.
fn drop_named(types: &mut Vec<CompletionItem>, in_scope: &[CompletionItem]) {
    let named: FxHashSet<&str> = in_scope
        .iter()
        .filter_map(|item| item.detail.as_deref())
        .collect();
    types.retain(|item| {
        item.detail
            .as_deref()
            .is_none_or(|detail| !named.contains(detail))
    });
}

/// The `SymbolId` key of the type `fqn` names in `package`: its binary
/// name, with `/` between packages and `$` before a nested type.
fn type_key(package: &str, fqn: &str) -> SmolStr {
    let nested = fqn
        .strip_prefix(package)
        .map_or(fqn, |rest| rest.trim_start_matches('.'));
    let classes = nested.replace('.', "$");
    if package.is_empty() {
        classes.into()
    } else {
        format!("{}/{classes}", package.replace('.', "/")).into()
    }
}

fn type_kind(kind: crate::structure::SymbolKind) -> CompletionKind {
    use crate::structure::SymbolKind as S;
    match kind {
        S::Interface | S::Annotation => CompletionKind::Interface,
        S::Enum => CompletionKind::Enum,
        _ => CompletionKind::Class,
    }
}

/// The simple names of the member types each classpath class declares, by
/// the declaring class's binary name, `p.Outer$Inner` for a nested one. An
/// anonymous or local class, whose binary name goes on with a digit after
/// `$`, is no member type.
#[salsa::tracked(returns(clone))]
pub(crate) fn classpath_member_types(db: &dyn Db) -> Arc<FxHashMap<SmolStr, Vec<SmolStr>>> {
    let Some(classpath) = db.classpath() else {
        return Arc::default();
    };
    let index = vlie_stubs::classpath_class_index(db, classpath);
    let mut out: FxHashMap<SmolStr, Vec<SmolStr>> = FxHashMap::default();
    for fqn in index.classes() {
        let Some((outer, simple)) = fqn.rsplit_once('$') else {
            continue;
        };
        if simple.is_empty() || simple.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        out.entry(SmolStr::new(outer))
            .or_default()
            .push(SmolStr::new(simple));
    }
    for names in out.values_mut() {
        names.sort_unstable();
    }
    Arc::new(out)
}

/// The packages and types an import can name after `qualifier`.
fn imports(db: &dyn Db, qualifier: &str) -> Vec<CompletionItem> {
    let mut out = Vec::new();
    let mut seen = FxHashSet::default();
    let under = |name: &str| -> Option<String> {
        let rest = if qualifier.is_empty() {
            name
        } else {
            name.strip_prefix(qualifier)?.strip_prefix('.')?
        };
        (!rest.is_empty()).then(|| rest.split('.').next().unwrap_or(rest).to_owned())
    };
    if let Some(classpath) = db.classpath() {
        let index = vlie_stubs::classpath_class_index(db, classpath);
        for package in index.packages() {
            if let Some(next) = under(package)
                && seen.insert(next.clone())
            {
                out.push(simple_item(next, CompletionKind::Module));
            }
        }
        for fqn in index.classes().filter(|f| !f.contains('$')) {
            if let Some(next) = under(fqn)
                && !fqn[qualifier.len()..].trim_start_matches('.').contains('.')
                && seen.insert(next.clone())
            {
                // The qualified name lets the ranking drop a class the file
                // can't name.
                out.push(CompletionItem {
                    detail: Some(fqn.to_owned()),
                    ..simple_item(next, CompletionKind::Class)
                });
            }
        }
    }
    for symbol in crate::workspace_symbols::workspace_types(db) {
        let fqn = format!("{}.{}", symbol.container, symbol.name);
        if let Some(next) = under(&fqn)
            && seen.insert(next.clone())
        {
            let kind = if fqn[qualifier.len()..].trim_start_matches('.').contains('.') {
                CompletionKind::Module
            } else {
                type_kind(symbol.kind)
            };
            out.push(simple_item(next, kind));
        }
    }
    out
}

fn simple_item(label: String, kind: CompletionKind) -> CompletionItem {
    CompletionItem {
        label: label.into(),
        kind,
        detail: None,
        snippet: None,
        import: None,
        insert: None,
        deprecated: false,
        target: None,
        symbol: None,
        remove: None,
        score: 0,
    }
}

/// The names a plain identifier can be: the locals and parameters in
/// scope, the members of the classes around the cursor, the types, and the
/// language's keywords, each in its [`Locality`] group for the typed
/// `prefix`.
fn names(site: &Site<'_>, root: &SyntaxNode, at: TextSize, prefix: &str) -> Vec<CompletionItem> {
    let db = site.access.db;
    let file = site.access.file;
    let kotlin = file.language(db) != Language::Java;
    let last = significant_token_before(root, at);
    let gap = TextRange::new(last.as_ref().map_or(at, |t| t.text_range().end()), at);
    let cursor = crate::cursor_scope::cursor_scope(db, file, root, gap);
    let visible = cursor.as_ref().map_or_else(Vec::new, |cursor| {
        vlie_resolve::visible_names_at(
            db,
            cursor.func,
            cursor.scope,
            vlie_resolve::Namespace::Value,
            None,
        )
    });
    let mut out: Vec<CompletionItem> = cursor
        .as_ref()
        .map_or_else(Vec::new, |cursor| {
            locals(site, root, at, last.as_ref(), cursor, &visible)
        })
        .into_iter()
        .map(|item| Locality::Scope.place(item))
        .collect();
    out.extend(
        extension_receiver_members(db, file, &visible, at)
            .into_iter()
            .map(|item| Locality::Member.place(item)),
    );
    for (depth, &tid) in site.access.classes.iter().enumerate() {
        for mut item in members(site, tid, None) {
            item.score -= 5 * i32::try_from(depth).unwrap_or(0);
            out.push(Locality::Member.place(item));
        }
    }
    let mut found = types(db, file, kotlin, |_| true);
    let in_scope = enclosing_member_types(&site.access);
    drop_named(&mut found, &in_scope);
    out.extend(
        found
            .into_iter()
            .map(|item| Locality::of_type(&item).place(item)),
    );
    out.extend(
        in_scope
            .into_iter()
            .map(|item| Locality::Member.place(item)),
    );
    let keywords: &[&str] = if kotlin {
        KOTLIN_KEYWORDS
    } else {
        JAVA_KEYWORDS
    };
    // A keyword the typed prefix starts is as near as a local. With no
    // prefix typed it is a guess like a member, and ranks with the members.
    // One that matches by its scattered letters is no better a guess than a
    // type that does.
    let lowered = prefix.to_lowercase();
    out.extend(keywords.iter().map(|k| {
        let group = if prefix.is_empty() {
            Locality::Member
        } else if name_score(k, prefix, &lowered).is_some_and(|score| score >= 20) {
            Locality::Scope
        } else {
            Locality::Remote
        };
        group.place(simple_item((*k).to_owned(), CompletionKind::Keyword))
    }));
    out
}

const JAVA_KEYWORDS: &[&str] = &[
    "if",
    "else",
    "for",
    "while",
    "do",
    "switch",
    "case",
    "default",
    "return",
    "break",
    "continue",
    "new",
    "this",
    "super",
    "null",
    "true",
    "false",
    "try",
    "catch",
    "finally",
    "throw",
    "var",
    "final",
    "instanceof",
    "yield",
];

/// The Java keywords a statement can start with, which a statement start
/// keeps in its list (REQ-9318).
const JAVA_STATEMENT_KEYWORDS: &[&str] = &[
    "if", "for", "while", "do", "switch", "return", "break", "continue", "try", "throw", "var",
    "final", "yield",
];

/// The Kotlin keywords a statement can start with.
const KOTLIN_STATEMENT_KEYWORDS: &[&str] = &[
    "val", "var", "fun", "if", "when", "for", "while", "do", "return", "break", "continue", "try",
    "throw", "object",
];

const KOTLIN_KEYWORDS: &[&str] = &[
    "val", "var", "fun", "if", "else", "when", "for", "while", "do", "return", "break", "continue",
    "null", "true", "false", "this", "super", "object", "try", "catch", "finally", "throw", "is",
    "in", "as",
];

/// The members of each Kotlin extension receiver in force at the cursor, as
/// a bare name reaches them inside `fun Foo.bar() { … }`: those `visible`,
/// the value names visible at the cursor's scope, lists as an extension
/// receiver's and no local or parameter shadows.
fn extension_receiver_members(
    db: &dyn Db,
    file: SourceFile,
    visible: &[vlie_resolve::CompletionCandidate<'_>],
    at: TextSize,
) -> Vec<CompletionItem> {
    let mut receivers: Vec<TypeId<'_>> = Vec::new();
    let mut names: FxHashSet<&str> = FxHashSet::default();
    for candidate in visible {
        if let CompletionCandidateKind::Extension { receiver, .. } = candidate.kind {
            if !receivers.contains(&receiver) {
                receivers.push(receiver);
            }
            names.insert(candidate.name.as_str());
        }
    }
    receivers
        .into_iter()
        .flat_map(|receiver| collect_members(db, file, receiver, Some(false), true, at))
        .filter(|item| names.contains(item.label.as_str()))
        .collect()
}

/// The locals and parameters in scope at the cursor, as name resolution
/// sees them there: those of `visible`, the value names visible at the
/// cursor's scope (memoized per scope by `vlie_resolve::visible_names_at`),
/// less those declared at or after the cursor at `at` or whose own
/// declaration the cursor is still inside (REQ-9328).
fn locals<'db>(
    site: &Site<'db>,
    root: &SyntaxNode,
    at: TextSize,
    last: Option<&SyntaxToken>,
    cursor: &crate::cursor_scope::CursorScope<'db>,
    visible: &[vlie_resolve::CompletionCandidate<'db>],
) -> Vec<CompletionItem> {
    let db = site.access.db;
    let file = site.access.file;
    let mut out = Vec::new();
    for candidate in visible {
        let (func, binding) = match candidate.kind {
            CompletionCandidateKind::Local(binding) => (cursor.func, binding),
            CompletionCandidateKind::Captured { owner, binding } => (owner, binding),
            _ => continue,
        };
        let body = if func == cursor.func {
            Arc::clone(&cursor.body)
        } else {
            vlie_hir::function_body(db, func)
        };
        // A synthetic parameter may have a declaration node but no name.
        let Some(name) = body.source_map.binding_name_range(binding) else {
            continue;
        };
        if name.start() >= at {
            continue;
        }
        // A for-each variable has no node of its own, only its name.
        let node = match body.source_map.binding_map_back.get(binding) {
            Some(Some(ptr)) => ptr.to_node(root),
            Some(None) | None => root.covering_element(name).into_node(),
        };
        let Some(node) = node else {
            continue;
        };
        if last.is_some_and(|l| still_declaring(&node, l, at)) {
            continue;
        }
        let parameter = matches!(
            node.kind(),
            SyntaxKind::PARAM
                | SyntaxKind::KT_PARAM
                | SyntaxKind::KT_LAMBDA_PARAM
                | SyntaxKind::KT_CLASS_PARAM
        );
        let symbol = DefKind::Local {
            body_owner: func,
            binding,
        };
        let ty = vlie_infer::inference(db, func)
            .binding_types
            .get(binding)
            .copied()
            .filter(|ty| !ty.has_error(db));
        let detail = ty.map(|ty| {
            vlie_infer::TypePrinter::new(db)
                .with_kotlin_style(file.language(db) != Language::Java)
                .display_type(ty)
        });
        out.push(CompletionItem {
            label: candidate.name.clone(),
            kind: if parameter {
                CompletionKind::Parameter
            } else {
                CompletionKind::Variable
            },
            detail,
            snippet: None,
            import: None,
            insert: None,
            deprecated: false,
            target: def_target(db, &symbol),
            symbol: None,
            remove: None,
            score: 50 + expected::type_match(&site.access, ty, site.expected),
        });
    }
    out
}

/// Whether the cursor, after the token `last`, is still inside the
/// declaration `node` of a local, which doesn't offer it (REQ-9328): `Box b
/// = |` is inside `b`'s initializer. A variable declarator holds its own
/// initializer, which ends at the declarator's end in Java, where the `,` or
/// `;` after it is outside it, and at a line break in Kotlin. Any other
/// binding, such as a parameter, is declared while it or the list holding
/// it holds the token typed last.
fn still_declaring(node: &SyntaxNode, last: &SyntaxToken, at: TextSize) -> bool {
    let holds_last = |n: &SyntaxNode| n.text_range().contains_range(last.text_range());
    match node.kind() {
        // A Kotlin local function is available recursively in its body.
        SyntaxKind::KT_FUN_DECL => false,
        // A type pattern's parent can be the entire switch arm.
        // A Kotlin parameter's default value reads the parameters before it.
        SyntaxKind::DECLARATOR
        | SyntaxKind::NAME
        | SyntaxKind::TYPE_PATTERN
        | SyntaxKind::KT_PARAM
        | SyntaxKind::KT_CLASS_PARAM => holds_last(node),
        SyntaxKind::KT_PROPERTY_DECL => {
            let ended = node.text_range().end() == last.text_range().end()
                && last.kind() != SyntaxKind::EQ
                && std::iter::successors(last.next_token(), SyntaxToken::next_token)
                    .take_while(|t| t.text_range().start() < at)
                    .any(|t| t.kind() == SyntaxKind::NEWLINE);
            holds_last(node) && !ended
        }
        _ => node.ancestors().take(2).any(|n| holds_last(&n)),
    }
}

/// The file's imports, to tell an imported type from one to import and
/// from a clash.
struct Imports {
    named: Vec<String>,
    stars: Vec<String>,
    /// The names imports give under an alias, with the alias.
    aliases: Vec<(String, SmolStr)>,
}

impl Imports {
    fn of(db: &dyn Db, file: SourceFile) -> Imports {
        let tree = vlie_def::queries::item_tree(db, file);
        let dotted = |path: &[vlie_def::Name]| {
            path.iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join(".")
        };
        let mut named = Vec::new();
        let mut stars = Vec::new();
        let mut aliases = Vec::new();
        for import in tree.imports.iter() {
            match import {
                ImportItem::Named {
                    path,
                    alias: Some(alias),
                    ..
                } => {
                    aliases.push((dotted(path), alias.as_str().into()));
                    named.push(dotted(path));
                }
                ImportItem::Named { path, .. } => named.push(dotted(path)),
                ImportItem::Star { path, .. } => stars.push(dotted(path)),
                _ => {}
            }
        }
        Imports {
            named,
            stars,
            aliases,
        }
    }

    /// The alias an import gives `fqn`, which the file then calls it by.
    fn alias(&self, fqn: &str) -> Option<&SmolStr> {
        self.aliases
            .iter()
            .find_map(|(name, alias)| (name == fqn).then_some(alias))
    }

    /// The packages the imports name something of.
    fn packages(&self) -> impl Iterator<Item = SmolStr> + '_ {
        let named = self
            .named
            .iter()
            .map(|name| name.rsplit_once('.').map_or("", |(package, _)| package));
        named
            .chain(self.stars.iter().map(String::as_str))
            .map(SmolStr::new)
    }

    /// Whether an import already brings `fqn` into scope.
    fn names(&self, fqn: &str) -> bool {
        self.named.iter().any(|n| n == fqn)
            || fqn
                .rsplit_once('.')
                .is_some_and(|(package, _)| self.stars.iter().any(|s| s == package))
    }

    /// Whether another import already holds the simple name of `fqn`, which
    /// the file then can't use for `fqn`.
    fn clashes(&self, simple: &str, fqn: &str) -> bool {
        self.named
            .iter()
            .any(|n| n.rsplit('.').next() == Some(simple) && n != fqn)
    }

    /// The score, import and inserted text for a type that needs an import:
    /// the import, or the qualified name when another import already holds
    /// the simple name (REQ-1349).
    fn offer(&self, simple: &str, fqn: &str) -> (i32, Option<SmolStr>, Option<String>) {
        if self.clashes(simple, fqn) {
            (5, None, Some(fqn.to_owned()))
        } else {
            (5, Some(fqn.into()), None)
        }
    }
}

/// How `name` matches the typed prefix, as SPC-0300 scores it, or `None`
/// when it doesn't match at all.
fn name_score(name: &str, prefix: &str, lowered: &str) -> Option<i32> {
    if prefix.is_empty() {
        return Some(0);
    }
    if name == prefix {
        return Some(30);
    }
    if name.starts_with(prefix) {
        return Some(22);
    }
    let lower = name.to_lowercase();
    if lower.starts_with(lowered) {
        return Some(20);
    }
    if crate::workspace_symbols::camel_case_matches(name, prefix) {
        return Some(10);
    }
    let mut chars = lower.chars();
    lowered.chars().all(|c| chars.any(|h| h == c)).then_some(5)
}

fn in_scope(node: &SyntaxNode, at: TextSize) -> bool {
    let scope = node.ancestors().skip(1).find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::BLOCK
                | SyntaxKind::KT_BLOCK
                | SyntaxKind::METHOD_DECL
                | SyntaxKind::CONSTRUCTOR_DECL
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::LAMBDA_EXPR
                | SyntaxKind::KT_LAMBDA_EXPR
                | SyntaxKind::FOR_STMT
                | SyntaxKind::FOR_EACH_STMT
                | SyntaxKind::KT_FOR_STMT
                | SyntaxKind::CATCH_CLAUSE
        )
    });
    scope.is_some_and(|s| s.text_range().contains(at))
}

fn declared_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    declaration: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let child = declaration.children().find(|child| {
        matches!(
            child.kind(),
            SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE
        )
    })?;
    let segments = crate::navigation::name_segments(&child);
    let enclosing = segments
        .first()
        .map(crate::navigation::enclosing_class_path)
        .unwrap_or_default();
    let tid = crate::navigation::resolve_segments(db, file, &segments, &enclosing)?;
    (!tid.is(db, vlie_salsa::WellKnownType::KotlinBoolean)).then_some(tid)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use vlie_salsa::TestDb;

    use super::*;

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
        for (language, text, typed, empty) in [
            (Language::Java, java, "*/ list.ge", "list.\n"),
            (Language::Kotlin, kotlin, "*/ list?.ge", "list?.\n"),
            (Language::KotlinScript, kotlin, "*/ list?.ge", "list?.\n"),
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
                inline_completion(db.db(), file, offset),
                Some(InlineSuggestion {
                    replace,
                    text: "getCount".to_owned()
                }),
                "{language:?}"
            );
            let bare = end_of(text, empty) - TextSize::of('\n');
            let found = completion(db.db(), file, bare);
            assert_eq!(found.replace, TextRange::empty(bare), "{language:?}");
            assert_eq!(labels(&found), ["getCount", "size"], "{language:?}");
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
        let diagnostics = vlie_parser::queries::syntax_diagnostics(db.db(), file);
        assert!(!diagnostics.is_empty());
        let offset = end_of(broken, "list.ge");
        assert_eq!(labels(&completion(db.db(), file, offset)), ["getter"]);
        assert_eq!(
            vlie_parser::queries::syntax_diagnostics(db.db(), file),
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
            let root = vlie_parser::queries::full_cst(db.db(), file).cst();
            let (_, replace) = typed_prefix(&root, offset);
            let syntax = CursorSyntax::new(&root, text, replace, language);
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
            assert!(inline_completion(db.db(), file, at).is_none());
            *logs.lock() = Some(Vec::new());
            for level in [OpenFilesParsed, FullyParsed] {
                db.set_availability(level);
                let found = completion(db.db(), file, at);
                assert!(found.incomplete);
                assert_eq!(labels(&found), ["count"]);
                assert_eq!(inline_completion(db.db(), file, at).unwrap().text, "count");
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
    fn inline_completion_suggests_the_first_candidate_after_a_prefix() {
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
            let suggested = inline_completion(db.db(), file, end_of(text, typed)).map(|s| s.text);
            assert_eq!(suggested.as_deref(), Some("counter"), "java {java}");
            assert_eq!(
                inline_completion(db.db(), file, end_of(text, empty)),
                None,
                "java {java}"
            );
            assert_eq!(
                inline_completion(db.db(), tie, end_of(tied, tied_at)),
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
            vlie_stubs::detect_jdk().path().map(|p| p.to_path_buf()),
            vlie_stubs::detect_kotlin_stdlib(),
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
        let (mut db, file, _dir) = crate::test_jar::nameless_box(text, source);
        let _ = &mut db;
        completion(db.db(), file, end_of(text, "box."))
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
        let found = nameless_box_completion(Some(crate::test_jar::BOX_SOURCE));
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
    fn classpath_of(db: &mut TestDb, entries: &[&str]) -> tempfile::TempDir {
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
        let entry = vlie_salsa::JarEntry::new(jar, [0x5a; 16]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(classpath);
        // The jar is read when a query first asks for it, so the caller keeps
        // its directory for the test.
        dir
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
        let this = SymbolId::of_classpath_name(db.db(), "x.This").unwrap();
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
        let fix = crate::import_transaction(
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
        let fix = crate::import_transaction(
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
        let image = vlie_stubs::detect_jdk().path().map(|p| p.to_path_buf());
        if vlie_common::testing::lacks("a JDK", image.is_some()) {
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
}
