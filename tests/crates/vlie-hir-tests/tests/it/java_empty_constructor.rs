// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNodeBuilder, TextRange, TextSize};
use rustc_hash::FxHashSet;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{raw, with_ctx};
use vlie_hir_lower_java::lower_java::field_init::{
    FieldInit, FieldInitOverrides, lower_field_init,
};

#[test]
fn empty_constructor_block_at_offset_zero_does_not_underflow() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::CLASS_BODY));
    builder.start_node(raw(SyntaxKind::CONSTRUCTOR_DECL));
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.finish_node();
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::FIELD_DECL));
    builder.start_node(raw(SyntaxKind::MODIFIER_LIST));
    builder.token(raw(SyntaxKind::FINAL_KW), "final");
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::PRIMITIVE_TYPE));
    builder.token(raw(SyntaxKind::INT_KW), "int");
    builder.finish_node();
    builder.start_node(raw(SyntaxKind::DECLARATOR));
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "x");
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();
    builder.finish_node();

    let class_body = SyntaxNode::new_root(builder.finish());
    let ctor = class_body
        .children()
        .find(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        .expect("constructor node");
    let empty_set = FxHashSet::default();
    let overrides = FieldInitOverrides {
        made_final: &empty_set,
        skipped_initializers: &empty_set,
    };
    with_ctx(|ctx| {
        let lowered = lower_field_init(
            ctx,
            &class_body,
            FieldInit::Constructor(0),
            Some(&ctor),
            None,
            &overrides,
        );
        assert!(lowered.body.is_some());
        assert_eq!(lowered.end, Some(TextRange::empty(TextSize::from(0))));
    });
}
