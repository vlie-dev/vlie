// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{GreenNodeBuilder, TextRange, TextSize};
use rustc_hash::FxHashSet;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::synthetic_lowering::{raw, with_ctx};
use vlie_hir_lower_java::lower_java::field_init::{
    FieldInit, FieldInitOverrides, PluginConstructorBody, lower_field_init,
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
        synthetic_fields: &[],
    };
    with_ctx(|ctx| {
        let lowered = lower_field_init(
            ctx,
            Some(&class_body),
            FieldInit::Constructor(0),
            Some(&ctor),
            None,
            &overrides,
        );
        assert!(lowered.body.is_some());
        assert_eq!(lowered.end, Some(TextRange::empty(TextSize::from(0))));
    });
}

#[test]
fn generated_constructor_initializes_a_field_without_a_class_body() {
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::NAME));
    builder.token(raw(SyntaxKind::IDENT), "generated");
    builder.finish_node();
    let site = SyntaxNode::new_root(builder.finish());
    let name = smol_str::SmolStr::new("x");
    let empty_set = FxHashSet::default();
    let fields = [(name.clone(), site.clone())];
    let assigns = [name];
    let overrides = FieldInitOverrides {
        made_final: &empty_set,
        skipped_initializers: &empty_set,
        synthetic_fields: &fields,
    };
    let plugin = PluginConstructorBody {
        assigns: &assigns,
        site: site.clone(),
    };
    with_ctx(|ctx| {
        let lowered = lower_field_init(
            ctx,
            None,
            FieldInit::PluginConstructor(0),
            None,
            Some(&plugin),
            &overrides,
        );
        let [(binding, _)] = lowered.fields.as_slice() else {
            panic!("expected exactly one synthetic field");
        };
        let body = lowered.body.expect("generated constructor body");
        let vlie_hir_model::Expr::Block { stmts, .. } = &ctx.exprs[body] else {
            panic!("expected a block");
        };
        let [declaration, assignment] = stmts.as_ref() else {
            panic!("expected a field declaration and assignment");
        };
        assert!(matches!(
            ctx.stmts[*declaration],
            vlie_hir_model::Stmt::Let { .. }
        ));
        let vlie_hir_model::Stmt::Expr(assign) = ctx.stmts[*assignment] else {
            panic!("expected an assignment expression");
        };
        assert!(matches!(
            ctx.exprs[assign],
            vlie_hir_model::Expr::Assign { target, .. }
                if ctx.exprs[target] == vlie_hir_model::Expr::LocalRef(*binding)
        ));
        assert_eq!(lowered.end, Some(site.text_range()));
    });
}
