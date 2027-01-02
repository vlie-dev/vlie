// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use text_size::{TextRange, TextSize};
use vlie_hir_lower_java::{FieldInit, JavaFieldInitLowering};
use vlie_hir_model::{FunctionLoc, ItemLoc};

use crate::common::JavaCase;

#[test]
fn constructor_missing_closing_brace_has_a_bounded_end_range() {
    let source = "class C { final int x; C() {";
    let case = JavaCase::new(source);
    let db = case.db.db();
    let loc = ItemLoc::top_level(0);
    let class = FunctionLoc::of_member(db, case.id, loc.clone(), 0);
    let lowering = JavaFieldInitLowering::new(db, case.file).expect("Java file");
    let index = vlie_declaration_index::navigate_class_item(lowering.tree(), &loc)
        .unwrap()
        .members
        .iter()
        .position(|member| matches!(member, vlie_item_tree::MemberItem::Constructor(_)))
        .unwrap() as u32;
    let init = lowering
        .lower(class, FieldInit::Constructor(index))
        .expect("blank final field");
    let end = TextSize::of(source);
    // The parser preserves the opening brace even when the constructor is
    // truncated. Recovery chooses the last byte of the body, while the
    // shared range primitive also preserves a zero-length block at offset zero.
    assert_eq!(init.end, Some(TextRange::new(end - TextSize::from(1), end)));
    assert!(init.body.body.body_expr.is_some());
}
