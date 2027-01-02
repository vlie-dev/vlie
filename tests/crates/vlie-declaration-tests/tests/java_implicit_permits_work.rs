// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The work of finding whom a sealed Java class permits.

use vlie_test_support as _;

use vlie_core::{FileId, Language};
use vlie_declarations_kotlin as _;
use vlie_extension_declarations as _;
use vlie_item_tree::{extract_item_tree, implied_permits};
use vlie_name_resolution as _;
use vlie_parse_queries::{AstNode, ParseMode};
use vlie_test_support::allocations::{CountingAllocator, allocations_in};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The allocations of one search through `depth` classes, each nested in the
/// one before and naming a supertype the file doesn't declare.
fn search_cost(depth: usize) -> usize {
    let opened: String = (0..depth)
        .map(|i| format!("class C{i} extends Missing {{ "))
        .collect();
    let text = format!("{opened}{}", "}".repeat(depth));
    let parsed = vlie_parse_queries::parse_java(&text, ParseMode::Diet).tree();
    let tree = extract_item_tree(FileId::new(0), parsed.syntax(), Language::Java);
    let (permitted, cost) = allocations_in(|| implied_permits(&tree, &["C0".into()]));
    assert!(permitted.is_empty(), "{permitted:?}");
    cost
}

#[test]
fn nesting_does_not_multiply_the_supertype_search() {
    let shallow = search_cost(8);
    let deep = search_cost(16);
    // Each class looks through the classes around it, so twice the depth is
    // about four times the work.
    assert!(deep < shallow * 8, "{shallow} then {deep}");
}
