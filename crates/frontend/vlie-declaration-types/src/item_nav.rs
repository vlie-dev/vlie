// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Navigation and iterative depth-first walks over [`ItemTree`](vlie_item_tree::item_tree::ItemTree) class hierarchies.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_salsa::FqName;

use vlie_item_tree::item_tree::{ClassItem, FunctionItem, Item, ItemTree, MemberItem, Name};

use super::ItemLoc;

/// [`navigate_class_item`], as the shared item the tree holds.
pub fn navigate_class_item_arc<'a>(
    tree: &'a ItemTree,
    loc: &ItemLoc,
) -> Option<&'a Arc<ClassItem>> {
    let Item::Class(class) = tree.items.get(loc.top_level as usize)? else {
        return None;
    };
    let mut class = class;
    for &idx in loc.nesting.iter() {
        class = match class.members.get(idx as usize)? {
            MemberItem::Nested(c) => c,
            _ => return None,
        };
    }
    Some(class)
}

/// Navigate an [`ItemLoc`] to the [`ClassItem`] it points at.
///
/// `loc.top_level` indexes `tree.items`; each entry of `loc.nesting` is a
/// **raw index into the parent [`ClassItem::members`] array** naming a
/// [`MemberItem::Nested`] child. Any mismatch (out-of-range, or a member that
/// is not a nested type) yields `None`.
pub fn navigate_class_item<'a>(tree: &'a ItemTree, loc: &ItemLoc) -> Option<&'a ClassItem> {
    navigate_class_item_arc(tree, loc).map(|class| &**class)
}

/// Member `member_index` of the class `loc` navigates to, nested classes
/// included. `None` when `loc` names no class or the index is out of range.
pub fn class_member<'a>(
    tree: &'a ItemTree,
    loc: &ItemLoc,
    member_index: u32,
) -> Option<&'a MemberItem> {
    navigate_class_item(tree, loc)?
        .members
        .get(member_index as usize)
}

/// The function declaration a function location names: the top-level
/// function at `loc`, or the method `member_index` of the class `loc`
/// navigates to. `None` for a constructor, a field or anything else.
pub fn function_item<'a>(
    tree: &'a ItemTree,
    loc: &ItemLoc,
    member_index: u32,
) -> Option<&'a FunctionItem> {
    if loc.nesting.is_empty()
        && let Some(Item::Function(f)) = tree.items.get(loc.top_level as usize)
    {
        return Some(f);
    }
    match class_member(tree, loc, member_index)? {
        MemberItem::Method(m) => Some(m),
        _ => None,
    }
}

/// One step of an iterative depth-first walk over a [`ClassItem`] and its
/// nested classes in declaration order, yielded by [`walk_class`].
#[derive(Debug)]
pub enum ClassWalkEvent<'a> {
    /// Entering `class` at `loc`, before any of its members.
    EnterClass(&'a ClassItem, ItemLoc),
    /// One member of `class` at `loc` and raw member `index`. When `member` is
    /// [`MemberItem::Nested`], the walk descends into that nested class
    /// immediately on the next step.
    Member {
        /// The class declaring `member`.
        class: &'a ClassItem,
        /// The location of `class` in its [`ItemTree`].
        loc: ItemLoc,
        /// Raw index of `member` in `class.members`.
        index: u32,
        /// The member declaration.
        member: &'a MemberItem,
    },
    /// Leaving `class` at `loc`, after all of its members and nested classes.
    LeaveClass(&'a ClassItem, ItemLoc),
}

/// Iterative depth-first iterator over a [`ClassItem`] and its nested classes.
pub struct ClassWalk<'a> {
    stack: Vec<(&'a ClassItem, ItemLoc, Option<usize>)>,
}

impl<'a> Iterator for ClassWalk<'a> {
    type Item = ClassWalkEvent<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (class, loc, next_member) = self.stack.last_mut()?;
        let Some(index) = *next_member else {
            *next_member = Some(0);
            return Some(ClassWalkEvent::EnterClass(class, loc.clone()));
        };
        if let Some(member) = class.members.get(index) {
            *next_member = Some(index + 1);
            let event = ClassWalkEvent::Member {
                class,
                loc: loc.clone(),
                index: index as u32,
                member,
            };
            if let MemberItem::Nested(inner) = member {
                let inner_loc = loc.clone().nested(index as u32);
                self.stack.push((inner, inner_loc, None));
            }
            return Some(event);
        }
        let (class, loc, _) = self.stack.pop()?;
        Some(ClassWalkEvent::LeaveClass(class, loc))
    }
}

/// Walk `class` at `loc` and every nested class under it in declaration order
/// using an explicit stack, without call recursion (`REQ-9889`).
pub fn walk_class<'a>(class: &'a ClassItem, loc: ItemLoc) -> ClassWalk<'a> {
    ClassWalk {
        stack: vec![(class, loc, None)],
    }
}

/// Compute the fully-qualified name of the class at `loc` within `tree`: the
/// file's own package, then the top-level class name and every nested class
/// name in order (`Outer.Inner.Innermost`).
pub fn compute_fqn(_file: FileId, tree: &ItemTree, loc: &ItemLoc) -> FqName {
    let package = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();

    // Build the class-path by walking the same nesting chain `navigate_class_item`
    // follows: the top-level class name, then each nested class name in order.
    let Some(Item::Class(class)) = tree.items.get(loc.top_level as usize) else {
        return FqName::empty();
    };
    let mut class = class;

    let mut segments: Vec<SmolStr> = Vec::new();
    if let Some(name) = &class.name {
        segments.push(name.as_str().into());
    }

    for &idx in loc.nesting.iter() {
        class = match class.members.get(idx as usize) {
            Some(MemberItem::Nested(c)) => c,
            _ => return FqName::empty(),
        };
        if let Some(name) = &class.name {
            segments.push(name.as_str().into());
        }
    }

    let class_path: Box<[_]> = segments.into_boxed_slice();
    FqName::new(package.into(), class_path)
}
