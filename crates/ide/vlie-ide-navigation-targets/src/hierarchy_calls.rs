// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incoming and outgoing call hierarchy queries (REQ-9847, REQ-9848).

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use salsa::Database as _;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, InnerMember, MemberId};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use crate::navigation::{declared_here, def_target, header_name};
use crate::range_tree::RangeTree;
use crate::references::{file_references, find_references_in};

use crate::hierarchy::{HierarchyItem, is_call, is_callable};
use crate::navigation_ext::callable_item_in;

/// One call between two hierarchy entries, with the ranges of the call
/// names in the caller's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The other end of the call: the caller for an incoming call, the
    /// callee for an outgoing one.
    pub item: HierarchyItem,
    /// The calls' names, in the caller's file.
    pub from_ranges: Vec<TextRange>,
}

/// The callers of `symbol`, grouped by the declaration each call sits in,
/// method and constructor references, operators and writes through an
/// accessor included (REQ-9847).
pub fn incoming_calls(db: &VlieDatabase, symbol: &DefKind<'_>) -> Vec<Call> {
    incoming_calls_in(db, ClassViewKey::POOL, symbol)
}

/// The callers of a symbol in the class view that supplied its member index.
pub fn incoming_calls_in<'db>(
    db: &'db VlieDatabase,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Vec<Call> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    let references = find_references_in(db, view, symbol, false);
    let mut calls: Vec<Call> = Vec::new();
    let mut by_caller: FxHashMap<DefKind<'_>, usize> = FxHashMap::default();
    for group in references.chunk_by(|a, b| a.file == b.file) {
        db.unwind_if_revision_cancelled();
        let file = group[0].file;
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        let mut declarations = None;
        let caller_view = crate::navigation::symbol_view(db, source);
        for (i, reference) in group.iter().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if !is_call(symbol, reference.kind) {
                continue;
            }
            let declarations = declarations.get_or_insert_with(|| Callers::new(db, source));
            let caller = declarations.at(db, source, reference.range);
            let Some(caller) = caller else {
                continue;
            };
            if let Some(&index) = by_caller.get(&caller) {
                calls[index].from_ranges.push(reference.range);
                continue;
            }
            if let Some(item) = callable_item_in(db, caller_view, &caller) {
                let index = calls.len();
                by_caller.insert(caller, index);
                calls.push(Call {
                    item,
                    from_ranges: vec![reference.range],
                });
            }
        }
    }
    calls
}

/// The calls `symbol`'s declaration makes, grouped by callee, in source
/// order (REQ-9848). A library declaration has no body, so it makes none.
pub fn outgoing_calls(db: &VlieDatabase, symbol: &DefKind<'_>) -> Vec<Call> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let Some(target) = def_target(db, symbol) else {
        return Vec::new();
    };
    let Some(source) = db.lookup_file(target.file) else {
        return Vec::new();
    };
    let index = file_references(db, source);
    let declarations = Callers::new(db, source);
    let mut calls: Vec<(TextSize, Call)> = index
        .iter()
        .filter_map(|(callee, refs)| {
            let mut inside = refs
                .iter()
                .filter(|(range, _)| target.full_range.contains_range(*range))
                .peekable();
            if inside.peek().is_none() || !is_callable(db, callee) {
                return None;
            }
            let mut from_ranges: Vec<TextRange> = inside
                .filter(|(range, kind)| {
                    is_call(callee, *kind)
                        && declarations.at(db, source, *range).as_ref() == Some(symbol)
                })
                .map(|(range, _)| *range)
                .collect();
            from_ranges.sort_by_key(|range| (range.start(), range.end()));
            from_ranges.dedup();
            let first = from_ranges.first()?.start();
            let item = callable_item_in(db, crate::navigation::symbol_view(db, source), callee)?;
            Some((first, Call { item, from_ranges }))
        })
        .collect();
    calls.sort_by(|(a_first, a_call), (b_first, b_call)| {
        (
            *a_first,
            a_call.item.name.as_str(),
            a_call.item.detail.as_str(),
            a_call.item.symbol.as_ref().map(|s| s.key.as_str()),
        )
            .cmp(&(
                *b_first,
                b_call.item.name.as_str(),
                b_call.item.detail.as_str(),
                b_call.item.symbol.as_ref().map(|s| s.key.as_str()),
            ))
    });
    calls.into_iter().map(|(_, call)| call).collect()
}

/// The named declaration that owns a call. The diet tree omits declarations
/// inside bodies. For those, use HIR's selected body and its actual member
/// index, without lowering unrelated bodies.
struct Callers {
    root: SyntaxNode,
    declarations: RangeTree<SyntaxNode>,
}

impl Callers {
    fn new(db: &VlieDatabase, source: SourceFile) -> Self {
        let root = vlie_parse_queries::queries::full_cst(db, source).cst();
        let diet = vlie_parse_queries::queries::diet_cst(db, source).cst();
        let declarations = RangeTree::new(
            vlie_item_tree::declaration_nodes(&diet, source.language(db))
                .into_iter()
                .map(|node| (node.text_range(), node))
                .collect(),
        );
        Self { root, declarations }
    }

    fn at<'db>(
        &self,
        db: &'db VlieDatabase,
        source: SourceFile,
        range: TextRange,
    ) -> Option<DefKind<'db>> {
        let site = match self.root.covering_element(range) {
            rowan::NodeOrToken::Node(node) => node,
            rowan::NodeOrToken::Token(token) => token.parent()?,
        };
        // Local Kotlin functions have a binding in their enclosing HIR
        // body, unlike class members. A nested class body owns its own
        // calls, so stop the syntax search when crossing a class declaration
        // or class body.
        let local = site
            .ancestors()
            .take_while(|node| {
                !crate::navigation::is_type_declaration(node.kind())
                    && !vlie_analysis_symbols::body_classes::is_class_body(node.kind())
            })
            .find(|node| node.kind() == SyntaxKind::KT_FUN_DECL)
            .filter(|node| {
                node.parent().is_some_and(|parent| {
                    !matches!(
                        parent.kind(),
                        SyntaxKind::KT_SOURCE_FILE | SyntaxKind::KT_CLASS_BODY
                    )
                })
            })
            .and_then(|node| header_name(&node))
            .map(|name| name.text_range());
        for func in vlie_analysis_symbols::body_owners::bodies_at(db, source, &site) {
            if let Some(local) = local {
                let body = vlie_hir_queries::function_body(db, func);
                let base = vlie_hir_queries::body_base_offset(db, func);
                if let Some(&binding) = body.scopes.local_functions.iter().find(|&&binding| {
                    body.source_map.binding_name_range_at(binding, base) == Some(local)
                }) {
                    return Some(DefKind::Local {
                        body_owner: func,
                        binding,
                    });
                }
            }
            let Some(step) = func.inner_step(db) else {
                continue;
            };
            if let Some((owner, index)) = vlie_hir_queries::inner_method_member(db, func) {
                let member = MemberId::new(owner, index);
                return Some(match crate::navigation::body_member_item(db, member)? {
                    vlie_item_tree::MemberItem::Method(_) => DefKind::Function(member),
                    vlie_item_tree::MemberItem::Constructor(_) => DefKind::Constructor(member),
                    vlie_item_tree::MemberItem::Property(_) => DefKind::Property(member),
                    _ => return None,
                });
            }
            let owner = vlie_hir_queries::inner_class_type_id(db, func)?;
            if step.member == InnerMember::ClassInit
                && let Some(property) = site.ancestors().find(|node| {
                    node.kind() == SyntaxKind::KT_PROPERTY_DECL
                        && node
                            .parent()
                            .is_some_and(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY)
                })
                && let Some(name) = header_name(&property)
                && let Some(symbol @ DefKind::Property(member)) =
                    crate::navigation::declaration_symbol(db, source, &name)
                && member.owner == owner
            {
                return Some(symbol);
            }
            if matches!(step.member, InnerMember::Field(_)) {
                if let Some(field) = field_caller(db, source, &site) {
                    return Some(field);
                }
                let field = vlie_hir_queries::inner_field_item(db, func)?;
                let members = vlie_hir_queries::local_or_anon_members(db, owner)?;
                let index = members.iter().position(|member| {
                    matches!(member, vlie_item_tree::MemberItem::Field(f) if f.name == field.name)
                })?;
                return Some(DefKind::Field(MemberId::new(owner, index as u32)));
            }
            return Some(DefKind::Type(owner));
        }
        field_caller(db, source, &site).or_else(|| {
            self.declarations
                .enclosing(range)
                .find_map(|node| declared_here(db, source, &header_name(node)?))
        })
    }
}

/// Java declarators can share one field-declaration span. The call's own
/// declarator names its field, even when several initializer bodies have
/// that same span. Enum constants likewise own their constructor arguments.
fn field_caller<'db>(
    db: &'db VlieDatabase,
    source: SourceFile,
    site: &SyntaxNode,
) -> Option<DefKind<'db>> {
    let declaration = site.ancestors().find(|node| {
        matches!(
            node.kind(),
            SyntaxKind::ENUM_CONSTANT | SyntaxKind::KT_ENUM_ENTRY
        ) || (node.kind() == SyntaxKind::DECLARATOR
            && node
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::FIELD_DECL))
    })?;
    let name = header_name(&declaration)?;
    let symbol = declared_here(db, source, &name)
        .or_else(|| crate::navigation::declaration_symbol(db, source, &name))?;
    matches!(symbol, DefKind::Field(_)).then_some(symbol)
}
