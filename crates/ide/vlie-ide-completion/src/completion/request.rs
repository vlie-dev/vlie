// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One request at `FullSemantic` (SPC-0300): what the cursor asks for, the
//! candidates of that, their scores and the list they are cut to.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId, UsageCounts};
use vlie_syntax_kind::SyntaxKind;

use super::context::{Context, context, statement_start};
use super::cursor::CursorSyntax;
use super::imports::imports;
use super::items::{array_members, simple_item};
use super::library_types::Wanted;
use super::members::members;
use super::names::{Names, names};
use super::ranking::{
    DEPRECATED_PENALTY, LIMIT, Locality, capped, name_score, rank_candidates, usage_points,
};
use super::receiver::receiver_before;
use super::types::{
    annotation_types, classpath_type_is_annotation, enclosing_member_types, is_library_type,
    member_types, names_of, type_is_nameable, types,
};
use super::{
    CompletionItem, CompletionKind, Completions, Site, callables, expected, named_arguments,
    overrides, postfix, receiver, top_level,
};
use crate::access::Access;
use crate::implementation::class_of;
use crate::symbol::SymbolId;

/// The name typed before the cursor.
pub(super) struct Typed {
    prefix: String,
    lowered: String,
    replace: TextRange,
}

impl Typed {
    /// The typed `prefix`, which `replace` spans.
    pub(super) fn new(prefix: String, replace: TextRange) -> Self {
        Typed {
            lowered: prefix.to_lowercase(),
            prefix,
            replace,
        }
    }

    /// How `name` matches it, or `None` when it doesn't.
    fn score(&self, name: &str) -> Option<i32> {
        name_score(name, &self.prefix, &self.lowered)
    }

    fn matches(&self, name: &str) -> bool {
        self.score(name).is_some()
    }
}

/// A request and what its position in the file says about the candidates.
pub(super) struct Request<'a, 'db> {
    site: Site<'db>,
    root: &'a SyntaxNode,
    /// The significant token before the typed name.
    before: Option<SyntaxToken>,
    context: Context<'db>,
    typed: Typed,
    kotlin: bool,
    /// The class of the type expected at the cursor.
    expected: Option<SymbolId>,
}

impl<'a, 'db> Request<'a, 'db> {
    pub(super) fn new(
        db: &'db dyn Db,
        file: SourceFile,
        root: &'a SyntaxNode,
        before: Option<SyntaxToken>,
        cursor: &CursorSyntax,
        typed: Typed,
    ) -> Self {
        let kotlin = file.language(db) != Language::Java;
        let at = typed.replace.start();
        let context = cursor_context(db, file, before.as_ref(), cursor, at);
        let access = Access::at(db, file, root, at);
        let expected = expected::expected_type(&access, root, at)
            .or_else(|| expected::expected_from_cursor(&access, cursor, at));
        let site = Site {
            access,
            expected,
            untyped: expected::Untyped::default(),
        };
        let expected = expected
            .and_then(|ty| class_of(db, ty))
            .and_then(|tid| SymbolId::of_in(db, site.access.view.declared(), &DefKind::Type(tid)));
        Request {
            site,
            root,
            before,
            context,
            typed,
            kotlin,
            expected,
        }
    }

    /// The best candidates of the request, best first.
    pub(super) fn completions(self) -> Completions {
        let mut found = self.candidates();
        found.items.retain(|item| self.typed.matches(&item.label));
        let usage = self.usage();
        for item in &mut found.items {
            self.score(item, &usage);
        }
        // The statement keywords a statement start requires stay whatever the
        // cap cuts (REQ-9318), in their rank among the rest.
        let start = matches!(self.context, Context::Name)
            && statement_start(self.before.as_ref(), self.at());
        let items = std::mem::take(&mut found.items);
        let (mut required, ranked) = rank_candidates(items, start, self.kotlin);
        // The postfix templates rank after every member, and stay whatever the
        // cap cuts (REQ-9340).
        required.extend(self.postfix_templates());
        let room = LIMIT - required.len();
        let (mut kept, cut_short) = self.keep(ranked, room, &found, &usage);
        let incomplete = cut_short || kept.len() > room;
        if self.kotlin {
            kept.iter_mut().for_each(quote_name);
        }
        Completions {
            items: capped(kept, required),
            replace: self.typed.replace,
            incomplete,
        }
    }

    /// Where the typed name starts.
    fn at(&self) -> TextSize {
        self.typed.replace.start()
    }

    /// Every candidate the position offers, the ones the typed name doesn't
    /// match among them.
    fn candidates(&self) -> Names<'db> {
        let position = matches!(
            self.context,
            Context::Name | Context::Type | Context::Untyped
        )
        .then(|| overrides::override_position(self.root, self.at(), self.kotlin))
        .flatten();
        let mut found = match &position {
            // Only a declaration goes after `override`.
            Some(position) if self.kotlin => {
                let mut items = overrides::items(&self.site, position, self.typed.replace);
                if !position.declares() {
                    items.extend(
                        ["fun", "val", "var"]
                            .map(|k| simple_item(k.to_owned(), CompletionKind::Keyword)),
                    );
                }
                Names::of(items)
            }
            _ => self.context_candidates(),
        };
        if !self.kotlin
            && let Some(position) = &position
        {
            let stubs = overrides::items(&self.site, position, self.typed.replace);
            // A member start takes no expression, so the stub stands for the
            // member of its name.
            let names: FxHashSet<SmolStr> = stubs.iter().map(|i| i.label.clone()).collect();
            found
                .items
                .retain(|i| i.kind != CompletionKind::Method || !names.contains(&i.label));
            found
                .items
                .extend(stubs.into_iter().map(|item| Locality::Member.place(item)));
        }
        if self.kotlin && matches!(self.context, Context::Name | Context::Type) {
            found.items.extend(
                named_arguments::items(&self.site.access, self.root, self.typed.replace)
                    .into_iter()
                    .map(|item| Locality::Scope.place(item)),
            );
        }
        found
    }

    /// The candidates of the context alone.
    fn context_candidates(&self) -> Names<'db> {
        let site = &self.site;
        let (db, file) = (site.access.db, site.access.file);
        let prefix = self.typed.prefix.as_str();
        let items = match &self.context {
            Context::Members {
                owner: Some(owner),
                statics: true,
                value,
            } => {
                let mut found = members(site, *owner, Some(true));
                found.extend(member_types(&site.access, *owner));
                if self.kotlin {
                    let func = value.as_ref().and_then(|value| value.func);
                    found.extend(callables::object_members(site, *owner, func, prefix));
                }
                found
            }
            Context::Members { owner, value, .. } => {
                callables::value_members(site, *owner, value.as_ref(), Some(false), prefix)
            }
            Context::MemberTypes { owner } => member_types(&site.access, *owner),
            Context::ArrayMembers => array_members(site),
            Context::Untyped => Vec::new(),
            Context::MethodReference { owner, value } => {
                let found = callables::value_members(site, *owner, value.as_ref(), None, prefix);
                callables::references_only(found, self.kotlin)
            }
            Context::CallableReference => {
                callables::callable_references(site, self.root, self.at(), prefix)
            }
            Context::Annotation => annotation_types(db, file, self.kotlin, prefix),
            Context::Import { qualifier } => {
                imports(db, file, qualifier, &|name| self.typed.matches(name))
            }
            Context::Package { qualifier, types } => {
                let matches = |name: &str| self.typed.matches(name);
                let wanted = top_level::Wanted::Package {
                    name: qualifier,
                    types: *types,
                };
                let (mut items, pending) = top_level::candidates(site, wanted, &matches);
                items.extend(imports(db, file, qualifier, &matches));
                return Names {
                    pending,
                    ..Names::of(items)
                };
            }
            Context::Type => {
                let in_scope = enclosing_member_types(&site.access);
                let wanted = Wanted {
                    score: &|name| self.typed.score(name),
                    expected: self.expected.as_ref(),
                    named: &names_of(&in_scope),
                };
                let mut found = types(db, file, self.kotlin, &wanted, |_| true);
                found.extend(in_scope);
                let wanted = top_level::Wanted::TypeAliases;
                let matches = |name: &str| self.typed.matches(name);
                found.extend(top_level::candidates(site, wanted, &matches).0);
                found
            }
            Context::Name => return names(site, self.root, self.at(), prefix),
        };
        Names::of(items)
    }

    /// The project's usage counts and what this request reads them by. They
    /// are unset until the server's first background collection ends, and
    /// then the counts of this request's own revision (ADR-0452).
    fn usage(&self) -> Usage {
        let db = self.site.access.db;
        let receiver = match &self.context {
            Context::Members { owner, .. } | Context::MethodReference { owner, .. } => *owner,
            Context::MemberTypes { owner } => Some(*owner),
            _ => None,
        };
        Usage {
            stats: db.completion_stats().map(|s| s.counts(db).clone()),
            receiver: receiver.and_then(|owner| {
                crate::symbol::type_index_key(db, self.site.access.view.declared(), owner)
            }),
            expected: self.expected.as_ref().map(SymbolId::index_key),
        }
    }

    /// Add to `item` what its name, its type and its use in the project give.
    fn score(&self, item: &mut CompletionItem, usage: &Usage) {
        item.score += self.typed.score(&item.label).unwrap_or(0);
        if matches!(self.context, Context::Type | Context::Package { .. })
            && let Some(expected) = self.site.expected
        {
            item.score += expected::type_name_match(
                &self.site.access,
                item,
                expected,
                self.expected.as_ref(),
            );
        }
        usage.score_declaration(item);
    }

    /// The postfix templates of the Kotlin value before a `.`.
    fn postfix_templates(&self) -> Vec<CompletionItem> {
        let Context::Members {
            owner,
            statics: false,
            value,
        } = &self.context
        else {
            return Vec::new();
        };
        let Some(dot) = self
            .before
            .as_ref()
            .filter(|dot| self.kotlin && dot.text() == ".")
        else {
            return Vec::new();
        };
        let Some(receiver) =
            receiver_before(dot).filter(|node| node.kind() != SyntaxKind::KT_SUPER_EXPR)
        else {
            return Vec::new();
        };
        let (db, file) = (self.site.access.db, self.site.access.file);
        let class_of_value = || -> Option<TypeId<'db>> {
            let ty = value.as_ref()?.ty;
            receiver::member_classes(db, self.site.access.view, ty)
                .first()
                .copied()
        };
        let Some(owner) = owner.or_else(class_of_value) else {
            return Vec::new();
        };
        let subject = postfix::Subject {
            owner,
            value: value.as_ref(),
        };
        postfix::items(
            &self.site,
            file.content(db),
            dot,
            &receiver,
            &subject,
            self.at(),
            |label| self.typed.matches(label),
        )
    }

    /// The first of `ranked` that the file can name, one more than `room` of
    /// them where there are more, and whether the walk stopped before that.
    ///
    /// A type the file can't name, or after `@` one that isn't an annotation,
    /// is dropped here, in rank order and only until the list is full,
    /// because asking reads its declaration. After `@` with no prefix most
    /// classpath candidates aren't annotations, so the walk also stops after
    /// `2 * LIMIT` drops and leaves the rest to the next keystroke.
    ///
    /// A member that writes no type is inferred here for the same reason: one
    /// body for each item kept.
    fn keep(
        &self,
        ranked: Vec<CompletionItem>,
        room: usize,
        found: &Names<'db>,
        usage: &Usage,
    ) -> (Vec<CompletionItem>, bool) {
        let (db, file) = (self.site.access.db, self.site.access.file);
        let annotations = matches!(self.context, Context::Annotation);
        let nameable = |item: &CompletionItem| {
            type_is_nameable(db, file, item)
                && !(annotations
                    && is_library_type(item)
                    && item
                        .detail
                        .as_deref()
                        .is_some_and(|fqn| !classpath_type_is_annotation(db, file, fqn)))
        };
        let mut kept = Vec::with_capacity(LIMIT + 1);
        let mut dropped = 0;
        for item in ranked {
            if kept.len() > room {
                break;
            }
            if dropped == 2 * LIMIT {
                return (kept, true);
            }
            db.unwind_if_revision_cancelled();
            if !nameable(&item) {
                dropped += 1;
                continue;
            }
            let unread = item.symbol.is_none();
            let resolved = found
                .pending
                .resolve(&self.site, found.cursor.as_ref(), item);
            let Some(mut item) = resolved else {
                dropped += 1;
                continue;
            };
            // What only the declaration tells ranks the item from here on.
            if unread && item.symbol.is_some() {
                usage.score_declaration(&mut item);
            }
            expected::score_untyped(&self.site, &mut item);
            kept.push(item);
        }
        (kept, false)
    }
}

/// The project's usage counts, and the classes this request looks them up by.
struct Usage {
    stats: Option<Arc<UsageCounts>>,
    receiver: Option<SmolStr>,
    expected: Option<SmolStr>,
}

impl Usage {
    /// Add to `item` what its declaration gives: its uses, less a deprecation.
    fn score_declaration(&self, item: &mut CompletionItem) {
        if item.deprecated {
            item.score -= DEPRECATED_PENALTY;
        }
        if let (Some(stats), Some(symbol)) = (&self.stats, &item.symbol) {
            item.score += usage_points(
                stats,
                self.receiver.as_ref(),
                self.expected.as_ref(),
                &symbol.index_key(),
            );
        }
    }
}

/// What the cursor at `at`, after the token `before`, asks for. Where the
/// tree of the file doesn't tell, the one recovered with a placeholder at
/// the cursor does.
fn cursor_context<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    before: Option<&SyntaxToken>,
    cursor: &CursorSyntax,
    at: TextSize,
) -> Context<'db> {
    let original = context(db, file, before, at);
    if !matches!(original, Context::Untyped | Context::Name) {
        return original;
    }
    match context(db, file, cursor.before.as_ref(), at) {
        Context::Name
            if matches!(original, Context::Name)
                && in_parameter_type(cursor, file.language(db) != Language::Java) =>
        {
            Context::Type
        }
        Context::Name => original,
        recovered => recovered,
    }
}

/// Whether the name at `cursor` is in the type of a parameter.
fn in_parameter_type(cursor: &CursorSyntax, kotlin: bool) -> bool {
    let Some(anchor) = cursor.context_anchor() else {
        return false;
    };
    let is_type = |node: &SyntaxNode| {
        let written = if kotlin {
            vlie_item_tree::kotlin_type_ref(node)
        } else {
            vlie_item_tree::java_type_ref(node)
        };
        !matches!(written, TypeRef::Error)
    };
    anchor
        .parent_ancestors()
        .filter(|node| matches!(node.kind(), SyntaxKind::PARAM | SyntaxKind::KT_PARAM))
        .flat_map(|parameter| parameter.children())
        .any(|child| child.text_range().contains_range(anchor.text_range()) && is_type(&child))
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
