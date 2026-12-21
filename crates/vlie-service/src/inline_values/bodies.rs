// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Select executable declarations before lowering any of their bodies.

use rowan::TextRange;
use vlie_def::{ClassItem, FileAstId, Item, ItemLoc, MemberItem};
use vlie_hir::{FunctionLoc, InnerClass, InnerMember, InnerStep};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

/// Only descend into local and anonymous classes in a selected body.
/// The item tree omits these classes. Enumerating all file functions
/// including those classes would lower even unrelated Java methods.
pub(crate) fn executable_bodies<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    focus: Option<TextRange>,
) -> Vec<FunctionLoc<'db>> {
    let declarations = vlie_def::declaration_nodes(root, file.language(db));
    let wanted = |range: TextRange| {
        focus.is_none_or(|f| {
            f.intersect(range)
                .is_some_and(|r| !r.is_empty() || f.is_empty())
        })
    };
    let mut out = Vec::new();
    let mut add = |loc, index, id: FileAstId| {
        if declarations
            .get(id.0 as usize)
            .is_some_and(|node| wanted(crate::structure::declaration_range(node)))
        {
            out.push(FunctionLoc::of_member(db, file.file_id(db), loc, index));
        }
    };
    let tree = vlie_def::queries::item_tree(db, file);
    for (index, item) in tree.items.iter().enumerate() {
        let loc = ItemLoc::top_level(index as u32);
        match item {
            Item::Class(c) => members(c, &loc, &mut add),
            Item::Function(f) => add(loc, 0, f.ast_id),
            Item::Property(p) if p.has_initializer => add(loc, 0, p.ast_id),
            _ => {}
        }
    }

    let mut index = 0;
    while let Some(&func) = out.get(index) {
        index += 1;
        let body = vlie_hir::function_body(db, func);
        let mut visit =
            |class, methods: &[vlie_hir::AnonMethodInfo], bodies: &vlie_hir::InnerBodies| {
                let mut child = |member, range| {
                    if wanted(range) {
                        out.push(func.child(db, InnerStep { class, member }));
                    }
                };
                for (i, method) in methods.iter().enumerate() {
                    child(InnerMember::Method(i as u32), method.cst_ptr.range);
                }
                for (i, field) in bodies.fields.iter().enumerate() {
                    child(InnerMember::Field(i as u32), field.cst_ptr.range);
                }
                for (i, init) in bodies.initializers.iter().enumerate() {
                    child(InnerMember::Initializer(i as u32), init.range);
                }
            };
        for (i, c) in body.body.local_classes.iter().enumerate() {
            visit(InnerClass::Local(i as u32), &c.methods, &c.bodies);
        }
        for (i, c) in body.body.anonymous_classes.iter().enumerate() {
            visit(InnerClass::Anonymous(i as u32), &c.methods, &c.bodies);
        }
    }
    out
}

fn members(class: &ClassItem, loc: &ItemLoc, add: &mut impl FnMut(ItemLoc, u32, FileAstId)) {
    for (index, item) in class.members.iter().enumerate() {
        let index = index as u32;
        let id = match item {
            MemberItem::Nested(c) => {
                members(c, &loc.clone().nested(index), add);
                continue;
            }
            MemberItem::Method(f) => f.ast_id,
            MemberItem::Constructor(c) => c.ast_id,
            MemberItem::Initializer(i) => i.ast_id,
            MemberItem::Field(f) => f.ast_id,
            MemberItem::Property(p) if p.has_initializer => p.ast_id,
            MemberItem::EnumConstant(c) => c.ast_id,
            _ => continue,
        };
        add(loc.clone(), index, id);
    }
}
