// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Locate a body from declaration ranges without lowering unrelated functions.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_def::{ClassItem, Item, MemberItem};
use vlie_hir::{
    Annotated, ClassInitStep, FunctionLoc, InnerClass, InnerMember, InnerStep, ItemLoc,
};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

type Owners<'db> = Vec<(TextRange, FunctionLoc<'db>)>;

pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    owner_ranges::set_lru_capacity(db, cap);
}

/// The declaration around the token before a gap owns it, including a
/// missing initializer after '='. Multiple field declarators can share a span.
pub(crate) fn bodies_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    site: &SyntaxNode,
) -> Vec<FunctionLoc<'db>> {
    let ranges = owner_ranges(db, file);
    let mut owners = Vec::new();
    for ancestor in site.ancestors() {
        let span = ancestor.text_range();
        let start = u32::from(span.start());
        let first = ranges.partition_point(|(lo, _, _)| *lo < start);
        for &(lo, hi, func) in &ranges[first..] {
            if lo != start {
                break;
            }
            if hi == u32::from(span.end()) {
                owners.push(func);
            }
        }
        if !owners.is_empty() {
            break;
        }
    }
    if file.language(db) == Language::Java {
        for owner in &mut owners {
            while let Some(child) = inner_owner(db, *owner, site.text_range().start()) {
                *owner = child;
            }
        }
    }
    owners
}

/// Only the selected body's HIR knows the members of its local classes.
fn inner_owner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    at: TextSize,
) -> Option<FunctionLoc<'db>> {
    let body = vlie_hir::function_body(db, func);
    let anonymous = body
        .body
        .anonymous_classes
        .iter()
        .enumerate()
        .map(|(i, c)| (InnerClass::Anonymous(i as u32), &c.methods, &c.bodies));
    let local = body
        .body
        .local_classes
        .iter()
        .enumerate()
        .map(|(i, c)| (InnerClass::Local(i as u32), &c.methods, &c.bodies));
    for (class, methods, bodies) in anonymous.chain(local) {
        let method = methods
            .iter()
            .position(|m| m.cst_ptr.range.contains(at))
            .map(|i| InnerMember::Method(i as u32));
        let field = || {
            bodies
                .fields
                .iter()
                .position(|f| f.cst_ptr.range.contains(at))
                .map(|i| InnerMember::Field(i as u32))
        };
        let init = || {
            bodies
                .initializers
                .iter()
                .position(|p| p.range.contains(at))
                .map(|i| InnerMember::Initializer(i as u32))
        };
        if let Some(member) = method.or_else(field).or_else(init) {
            return Some(func.child(db, InnerStep { class, member }));
        }
    }
    None
}

#[salsa::tracked(lru = 128, returns(clone))]
fn owner_ranges<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[(u32, u32, FunctionLoc<'db>)]> {
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let nodes = vlie_def::declaration_nodes(&root, file.language(db));
    let tree = vlie_def::queries::item_tree(db, file);
    let mut index = Index {
        db,
        file,
        nodes: &nodes,
        entries: Vec::new(),
    };
    for (i, item) in tree.items.iter().enumerate() {
        let loc = ItemLoc::top_level(i as u32);
        match item {
            Item::Class(class) => index.class(class, &loc),
            Item::Function(f) => index.member(f.ast_id.0, loc, 0),
            _ => {}
        }
    }
    for func in vlie_hir::file_annotation_bodies(db, file) {
        let node = match func.annotated(db) {
            Some(Annotated::Package) => root
                .children()
                .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL),
            Some(Annotated::RecordComponents) => func
                .item_loc(db)
                .and_then(|loc| vlie_def::navigate_class_item(tree, loc))
                .and_then(|class| nodes.get(class.ast_id.0 as usize))
                .cloned(),
            Some(Annotated::Member(i)) => {
                let ast = if let Some(loc) = func.item_loc(db) {
                    vlie_def::class_member(tree, loc, i).and_then(member_id)
                } else if let Some(Item::Class(class)) = tree.items.get(i as usize) {
                    Some(class.ast_id.0)
                } else {
                    None
                };
                ast.and_then(|id| nodes.get(id as usize)).cloned()
            }
            None => None,
        };
        if let Some(node) = node {
            index.entries.push((node.text_range(), func));
        }
    }
    index.entries.sort_by_key(|(range, _)| range.start());
    index
        .entries
        .into_iter()
        .map(|(range, func)| (range.start().into(), range.end().into(), func))
        .collect()
}

fn member_id(member: &MemberItem) -> Option<u32> {
    Some(match member {
        MemberItem::Method(m) => m.ast_id.0,
        MemberItem::Constructor(c) => c.ast_id.0,
        MemberItem::Initializer(i) => i.ast_id.0,
        MemberItem::Field(f) => f.ast_id.0,
        MemberItem::EnumConstant(c) => c.ast_id.0,
        MemberItem::Nested(c) => c.ast_id.0,
        _ => return None,
    })
}

struct Index<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    nodes: &'a [SyntaxNode],
    entries: Owners<'db>,
}

impl Index<'_, '_> {
    fn member(&mut self, id: u32, loc: ItemLoc, member: u32) {
        if let Some(node) = self.nodes.get(id as usize) {
            let func = FunctionLoc::of_member(self.db, self.file.file_id(self.db), loc, member);
            self.entries.push((node.text_range(), func));
        }
    }

    fn class(&mut self, class: &ClassItem, loc: &ItemLoc) {
        let java = self.file.language(self.db) == Language::Java;
        if !java
            && let Some(body) = self.nodes.get(class.ast_id.0 as usize).and_then(|node| {
                node.children()
                    .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            })
        {
            let init = FunctionLoc::class_init(self.db, self.file.file_id(self.db), loc.clone());
            for step in vlie_hir::class_init_sequence(&body) {
                let node = match step {
                    ClassInitStep::InitBlock(block) => block,
                    ClassInitStep::Property {
                        decl,
                        has_initializer: true,
                    } => decl,
                    ClassInitStep::Property { .. } => continue,
                };
                self.entries.push((node.text_range(), init));
            }
        }
        for (i, member) in class.members.iter().enumerate() {
            if let MemberItem::Nested(inner) = member {
                self.class(inner, &loc.clone().nested(i as u32));
            } else if (java || matches!(member, MemberItem::Method(_) | MemberItem::Constructor(_)))
                && let Some(id) = member_id(member)
                && id != class.ast_id.0
            {
                self.member(id, loc.clone(), i as u32);
            }
        }
    }
}
