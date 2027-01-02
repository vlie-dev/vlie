// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Test case construction and item-tree index lookup helpers.

use vlie_core::FileId;
use vlie_hir_queries::{FunctionLoc, ItemLoc};
use vlie_test_mocks::TestDb;

pub struct LoweringTestCase {
    pub db: TestDb,
    pub file_id: FileId,
    pub top_idx: u32,
    pub member_idx: u32,
}

impl LoweringTestCase {
    /// Build a test case from Java source with a named method.
    pub fn java(source: &str, method_name: &str) -> Self {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_java(source);

        let item_tree = vlie_item_tree::queries::item_tree(&*db, sf);
        let tree = item_tree.as_ref();

        let (top_idx, member_idx) = find_method_indices(tree, method_name);

        Self {
            db,
            file_id,
            top_idx,
            member_idx,
        }
    }

    /// Build a test case from Kotlin source with a named function.
    pub fn kotlin(source: &str, function_name: &str) -> Self {
        let mut db = TestDb::new();
        let (sf, file_id) = db.add_kotlin(source);

        let item_tree = vlie_item_tree::queries::item_tree(&*db, sf);
        let tree = item_tree.as_ref();

        let (top_idx, member_idx) = find_kotlin_function_indices(tree, function_name);

        Self {
            db,
            file_id,
            top_idx,
            member_idx,
        }
    }

    /// Reconstruct the FunctionLoc for this test case.
    pub fn func(&self) -> FunctionLoc<'_> {
        FunctionLoc::of_member(
            &*self.db,
            self.file_id,
            ItemLoc::top_level(self.top_idx),
            self.member_idx,
        )
    }
}

fn find_method_indices(tree: &vlie_item_tree::ItemTree, method_name: &str) -> (u32, u32) {
    for (top_idx, item) in tree.items.iter().enumerate() {
        if let vlie_item_tree::Item::Class(c) = item {
            for (member_idx, member) in c.members.iter().enumerate() {
                if let vlie_item_tree::MemberItem::Method(m) = member {
                    let name = m.name.as_str();
                    if name == method_name {
                        return (top_idx as u32, member_idx as u32);
                    }
                }
            }
        }
    }
    (0, 0)
}

fn find_kotlin_function_indices(
    tree: &vlie_item_tree::ItemTree,
    function_name: &str,
) -> (u32, u32) {
    for (top_idx, item) in tree.items.iter().enumerate() {
        match item {
            vlie_item_tree::Item::Class(c) => {
                for (member_idx, member) in c.members.iter().enumerate() {
                    if let vlie_item_tree::MemberItem::Method(m) = member {
                        let name = m.name.as_str();
                        if name == function_name {
                            return (top_idx as u32, member_idx as u32);
                        }
                    }
                }
            }
            vlie_item_tree::Item::Function(f) => {
                let name = f.name.as_str();
                if name == function_name {
                    return (top_idx as u32, 0);
                }
            }
            _ => {}
        }
    }
    (0, 0)
}
