// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a plain name can be completed to, and the keywords of both languages.

use std::sync::Arc;

use rowan::{NodeOrToken, TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_hir::DefKind;
use vlie_parser::positioning::significant_token_before;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_resolve::CompletionCandidateKind;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_types::Type;

use crate::navigation::def_target;

use super::{
    CompletionItem, CompletionKind, Locality, Site, Wanted, collect_members,
    enclosing_member_types, expected, implicit, members, name_score, names_of, schema_items,
    simple_item, top_level, types,
};

/// What [`names`] found.
pub(super) struct Names<'db> {
    pub(super) items: Vec<CompletionItem>,
    /// The top-level candidates still to read.
    pub(super) pending: top_level::Pending<'db>,
    pub(super) cursor: Option<crate::cursor_scope::CursorScope<'db>>,
}

/// The names a plain identifier can be: the locals and parameters in
/// scope, the members of the implicit receivers and of the classes around the
/// cursor, the types, the top-level Kotlin declarations, and the language's
/// keywords, each in its [`Locality`] group for the typed `prefix`.
pub(super) fn names<'db>(
    site: &Site<'db>,
    root: &SyntaxNode,
    at: TextSize,
    prefix: &str,
) -> Names<'db> {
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
            &vlie_infer::InferredFacts,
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
    let lambdas = cursor
        .as_ref()
        .filter(|_| kotlin)
        .map_or_else(Default::default, |cursor| {
            implicit::LambdaReceivers::at(db, file, cursor)
        });
    let locals: FxHashSet<SmolStr> = out.iter().map(|item| item.label.clone()).collect();
    let mut shadowed = locals.clone();
    let mut schema_names = FxHashSet::default();
    for (depth, receiver) in lambdas.in_force.iter().enumerate() {
        let members = receiver.class.map_or_else(Vec::new, |class| {
            collect_members(db, file, class, Some(false), true, at)
        });
        for mut item in members {
            // A local shadows a property or field of its name.
            if item.kind != CompletionKind::Method && locals.contains(&item.label) {
                continue;
            }
            if matches!(item.kind, CompletionKind::Property | CompletionKind::Field) {
                shadowed.insert(item.label.clone());
            }
            item.score -= 5 * i32::try_from(depth).unwrap_or(0);
            out.push(Locality::Member.place(item));
        }
        for mut item in schema_items(site, receiver.ty) {
            if shadowed.insert(item.label.clone()) {
                schema_names.insert(item.label.clone());
                item.score -= 5 * i32::try_from(depth).unwrap_or(0);
                out.push(Locality::Member.place(item));
            }
        }
    }
    let hidden = |tid: TypeId<'db>| {
        !lambdas.markers.is_empty() && lambdas.hides(&vlie_resolve::dsl_markers_of(db, file, tid))
    };
    out.extend(
        extension_receiver_members(db, file, &visible, at)
            .into_iter()
            .map(|item| Locality::Member.place(item)),
    );
    for (depth, &tid) in site.access.classes.iter().enumerate() {
        if hidden(tid) {
            continue;
        }
        for mut item in members(site, tid, None) {
            item.score -= 5 * i32::try_from(depth).unwrap_or(0);
            out.push(Locality::Member.place(item));
        }
    }
    let in_scope = enclosing_member_types(&site.access);
    let lowered = prefix.to_lowercase();
    // A plain name's ranking gives no type a bonus for the expected one.
    let wanted = Wanted {
        score: &|name| name_score(name, prefix, &lowered),
        expected: None,
        named: &names_of(&in_scope),
    };
    out.extend(
        types(db, file, kotlin, &wanted, |_| true)
            .into_iter()
            .map(|item| Locality::of_type(&item).place(item)),
    );
    out.extend(
        in_scope
            .into_iter()
            .map(|item| Locality::Member.place(item)),
    );
    let types: Vec<Type<'db>> = lambdas.in_force.iter().map(|r| r.ty).collect();
    let (top_levels, pending) = top_level::candidates(
        site,
        top_level::Wanted::Names {
            lambdas: &types,
            schema_names: &schema_names,
        },
        &|name| prefix.is_empty() || name_score(name, prefix, &lowered).is_some(),
    );
    out.extend(top_levels);
    let keywords: &[&str] = if kotlin {
        KOTLIN_KEYWORDS
    } else {
        JAVA_KEYWORDS
    };
    // A keyword the typed prefix starts is as near as a local. With no
    // prefix typed it is a guess like a member, and ranks with the members.
    // One that matches by its scattered letters is no better a guess than a
    // type that does.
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
    Names {
        items: out,
        pending,
        cursor,
    }
}

pub(super) const JAVA_KEYWORDS: &[&str] = &[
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
pub(super) const JAVA_STATEMENT_KEYWORDS: &[&str] = &[
    "if", "for", "while", "do", "switch", "return", "break", "continue", "try", "throw", "var",
    "final", "yield",
];

/// The Kotlin keywords a statement can start with.
pub(super) const KOTLIN_STATEMENT_KEYWORDS: &[&str] = &[
    "val", "var", "fun", "if", "when", "for", "while", "do", "return", "break", "continue", "try",
    "throw", "object",
];

pub(super) const KOTLIN_KEYWORDS: &[&str] = &[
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
pub(super) fn locals<'db>(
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
        let Some(name) = body
            .source_map
            .binding_name_range_at(binding, vlie_hir::body_base_offset(db, func))
        else {
            continue;
        };
        if name.start() >= at {
            continue;
        }
        // A for-each variable has no node of its own, only its name.
        let node = match body.source_map.binding_source(binding) {
            Some(Some(ptr)) => ptr.node_in_file(root, vlie_hir::body_base_offset(db, func)),
            Some(None) | None => match root.covering_element(name) {
                NodeOrToken::Node(node) => Some(node),
                NodeOrToken::Token(token) => token.parent(),
            },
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
                | SyntaxKind::RECORD_COMPONENT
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
            stub: None,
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
pub(super) fn still_declaring(node: &SyntaxNode, last: &SyntaxToken, at: TextSize) -> bool {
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
