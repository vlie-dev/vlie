// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::{Idx, RawIdx};
use rowan::{TextRange, TextSize};
use vlie_core::FileId;
use vlie_hir_model::lower::LoweringCtx;
use vlie_hir_model::{
    Binding, Body, BodySourceMap, ConventionSite, ConventionSiteKind, CstPtr, Expr, ExprId,
    ForEachOp, FunctionLoc, Pat, Stmt,
};
use vlie_parse_queries::{AstNode, ParseMode, parse_java};
use vlie_salsa::VlieDatabase;
use vlie_syntax_kind::SyntaxKind;

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(start.into(), end.into())
}

fn id(raw: u32) -> ExprId<'static> {
    Idx::from_raw(RawIdx::from_u32(raw))
}

#[test]
fn syntax_mappings_move_with_declaration_and_preserve_missing_entries() {
    let db = VlieDatabase::new();
    let tree = parse_java("class A { int x = 1; }", ParseMode::Full)
        .tree()
        .syntax()
        .clone();
    let field = tree
        .descendants()
        .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
        .unwrap();
    let name = field
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| token.text() == "x")
        .unwrap()
        .text_range();
    let base = field.text_range().start();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, FileId::new(1)));
    let binding = ctx.alloc_binding(
        Binding {
            name: "x".into(),
            is_mutable: false,
            annotations: Box::new([]),
        },
        Some(CstPtr::from_node(&field, 0.into())),
        Some(name),
    );
    let pat = ctx.alloc_pat_with_ptr(
        Pat::Bind {
            binding,
            subpat: None,
        },
        &field,
    );
    let expr = ctx.alloc_expr_with_ptr(Expr::LocalRef(binding), &field);
    let stmt = ctx.alloc_stmt_with_ptr(Stmt::Expr(expr), &field);
    let hidden_binding = ctx.alloc_synthetic_binding(Binding {
        name: "hidden".into(),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let hidden_pat = ctx.alloc_pat(Pat::Wild, None);
    let hidden_stmt = ctx.alloc_stmt(Stmt::Expr(expr), None);
    let mut body = ctx.finish(Box::new([]), Some(expr));
    body.make_relative(base);
    let map = &body.source_map;
    assert_eq!(
        map.binding_map.get(&CstPtr::from_node(&field, base)),
        Some(&binding)
    );
    assert_eq!(map.binding_node(binding, &tree, base), Some(field.clone()));
    assert_eq!(map.pat_for_node(&field, base), Some(pat));
    assert_eq!(
        map.pat_source(pat)
            .and_then(Option::as_ref)
            .and_then(|ptr| ptr.node_in_file(&tree, base)),
        Some(field.clone())
    );
    assert_eq!(
        map.stmt_map.get(&CstPtr::from_node(&field, base)),
        Some(&stmt)
    );
    assert_eq!(
        map.stmt_source(stmt)
            .and_then(Option::as_ref)
            .and_then(|ptr| ptr.node_in_file(&tree, base)),
        Some(field.clone())
    );
    assert_eq!(
        map.expr_for_file_range(field.text_range(), field.kind(), base),
        Some(expr)
    );
    assert_eq!(
        map.expr_for_file_range(field.text_range(), SyntaxKind::METHOD_DECL, base),
        None
    );
    assert_eq!(
        map.expr_for_file_range(tree.text_range(), tree.kind(), base),
        None
    );
    assert_eq!(map.pat_for_node(&tree, base), None);
    assert_eq!(map.binding_node(hidden_binding, &tree, base), None);
    assert_eq!(map.pat_source(hidden_pat).and_then(Option::as_ref), None);
    assert_eq!(map.stmt_source(hidden_stmt).and_then(Option::as_ref), None);
    assert_eq!(
        map.binding_name_ranges_at(base).collect::<Vec<_>>(),
        [(binding, name)]
    );
    assert_eq!(map.binding_range_at(binding, base), field.text_range());
    assert_eq!(map.pat_range_at(pat, base), field.text_range());
    assert_eq!(
        map.binding_range_at(hidden_binding, base),
        TextRange::default()
    );

    let shifted = parse_java("\n\nclass A { int x = 1; }", ParseMode::Full)
        .tree()
        .syntax()
        .clone();
    let new_field = shifted
        .descendants()
        .find(|node| node.kind() == SyntaxKind::FIELD_DECL)
        .unwrap();
    let new_base = new_field.text_range().start();
    assert_eq!(
        map.binding_node(binding, &shifted, new_base),
        Some(new_field.clone())
    );
    assert_eq!(
        map.stmt_map.get(&CstPtr::from_node(&new_field, new_base)),
        Some(&stmt)
    );
    assert_eq!(map.expr_range_at(expr, new_base), new_field.text_range());
    assert_eq!(
        map.binding_name_range_at(binding, new_base),
        Some(name + (new_base - base))
    );
}

#[test]
fn source_metadata_rebases_pointers_positions_and_ranges_together() {
    let mut map = BodySourceMap::default();
    let expr = id(1);
    let missing = id(2);
    let binding = Idx::from_raw(RawIdx::from_u32(3));
    let a = range(100, 103);
    let b = range(104, 110);
    let c = range(112, 115);
    let base = TextSize::from(100);
    map.implicit_property_name = Some(a);
    map.implicit_return_anchor = Some(b.end());
    map.implicit_return_funs.insert(expr, Some(c.start()));
    map.implicit_return_funs.insert(missing, None);
    map.block_braces.insert(expr, c.end());
    map.catch_keywords.insert(binding, a);
    map.statement_keywords.insert(expr, b);
    map.switch_group_ranges.insert(missing, c);
    map.binding_pattern_heads.insert(expr, (a, true));
    map.member_names.insert(expr, c);
    map.invocation_sites.insert(expr, b);
    map.selection_sites.insert(expr, a);
    map.method_selection_sites.insert(expr, b);
    map.parenthesized.insert(expr, c);
    map.report_sites
        .insert(expr, CstPtr::new(a, SyntaxKind::FIELD_DECL));
    map.conflicting_pattern_variables.push((b, "name".into()));
    map.convention_sites.push(ConventionSite {
        expr,
        range: c,
        kind: ConventionSiteKind::Delegate,
    });
    let copy = map.clone();
    let mut body = vlie_hir_model::BodyWithSourceMap {
        body: Body::default(),
        source_map: map,
        scopes: vlie_hir_model::BodyScopes::empty(),
    };
    body.make_relative(0.into());
    assert_eq!(body.source_map, copy);
    body.make_relative(base);
    let map = &body.source_map;
    assert_eq!(map.implicit_property_name_at(base), Some(a));
    assert_eq!(map.implicit_return_anchor_at(base), Some(b.end()));
    let implicit: rustc_hash::FxHashMap<_, _> = map.implicit_return_functions_at(base).collect();
    assert_eq!(implicit[&expr], Some(c.start()));
    assert_eq!(implicit[&missing], None);
    assert!(map.has_implicit_return(&missing));
    assert_eq!(map.block_brace_in_body(&expr), Some(&(c.end() - base)));
    assert_eq!(map.catch_keyword_at(&binding, base), Some(a));
    assert_eq!(map.statement_keyword_at(&expr, base), Some(b));
    assert_eq!(map.block_scope_range_in_body(missing), c - base);
    assert_eq!(
        map.binding_pattern_head_in_body(&expr),
        Some(&(a - base, true))
    );
    assert_eq!(map.member_name_at(&expr, base), Some(c));
    assert_eq!(map.invocation_site_at(&expr, base), Some(b));
    assert_eq!(map.selection_site_in_body(&expr), Some(&(a - base)));
    assert_eq!(map.method_selection_site_in_body(&expr), Some(&(b - base)));
    assert_eq!(map.parenthesized_range_at(&expr, base), Some(c));
    assert_eq!(map.report_site(&expr).unwrap().file_range(base), a);
    assert_eq!(
        map.conflicting_pattern_variables_at(base)
            .map(|(r, n)| (r, n.as_str()))
            .collect::<Vec<_>>(),
        [(b, "name")]
    );
    let [convention] = map.convention_sites() else {
        panic!("one convention site")
    };
    assert_eq!(convention.expr, expr);
    assert_eq!(convention.kind, ConventionSiteKind::Delegate);
    assert_eq!(convention.range_in_body(), c - base);
    assert_eq!(convention.file_range(base), c);
    assert_eq!(map.member_name_at(&missing, base), None);
    assert_eq!(map.report_site(&missing), None);
    assert_eq!(map.parenthesized_range_at(&missing, base), None);
}

#[test]
fn diagnostics_follow_synthetic_receivers_to_written_origins() {
    let mut body = Body::default();
    let mut map = BodySourceMap::default();
    let binding = body.bindings.alloc(Binding {
        name: "resource".into(),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let declaration = range(4, 12);
    map.binding_map_back.insert(
        binding,
        Some(CstPtr::new(declaration, SyntaxKind::FIELD_DECL)),
    );
    let local = body.exprs.alloc(Expr::LocalRef(binding));
    let foreach = body.exprs.alloc(Expr::ForEach {
        source: local,
        op: ForEachOp::Start,
    });
    let field = body.exprs.alloc(Expr::FieldAccess {
        receiver: foreach,
        name: "component".into(),
    });
    let call = body.exprs.alloc(Expr::Call {
        receiver: Some(field),
        outer: None,
        method_name: "get".into(),
        args: Box::new([]),
        arg_names: Box::new([]),
        type_args: Box::new([]),
    });
    assert_eq!(map.expr_diagnostic_range_in_body(&body, call), declaration);
    map.report_sites
        .insert(foreach, CstPtr::new(range(14, 16), SyntaxKind::FIELD_DECL));
    assert_eq!(
        map.expr_diagnostic_range_in_body(&body, call),
        range(14, 16)
    );
    map.expr_map_back.insert(
        field,
        Some(CstPtr::new(range(19, 21), SyntaxKind::FIELD_DECL)),
    );
    assert_eq!(
        map.expr_diagnostic_range_at(&body, call, 100.into()),
        range(119, 121)
    );
    let other = body.exprs.alloc(Expr::Missing);
    assert_eq!(
        map.expr_diagnostic_range_at(&body, other, 100.into()),
        TextRange::default()
    );
    assert_eq!(
        map.expr_diagnostic_range_in_body(&body, id(100)),
        TextRange::default()
    );
}

#[test]
fn inner_body_sites_rebase_method_field_initializer_accessors_and_annotations() {
    use vlie_hir_model::{
        AnonMethodInfo, InnerBodies, InnerFieldInfo, InnerMember, InnerPropertyInfo,
    };
    let pointer = |start, end, kind| CstPtr::new(range(start, end), kind);
    let methods = [AnonMethodInfo {
        name: "C".into(),
        cst_ptr: pointer(101, 110, SyntaxKind::CONSTRUCTOR_DECL),
        has_expression_body: false,
    }];
    let bodies = InnerBodies {
        fields: Box::new([InnerFieldInfo {
            name: "field".into(),
            cst_ptr: pointer(111, 115, SyntaxKind::FIELD_DECL),
        }]),
        initializers: Box::new([pointer(116, 120, SyntaxKind::INITIALIZER_BLOCK)]),
        properties: Box::new([
            InnerPropertyInfo {
                name: "readWrite".into(),
                cst_ptr: pointer(121, 145, SyntaxKind::KT_PROPERTY_DECL),
                implicit_value: false,
                getter: Some(range(125, 130)),
                setter: Some(range(135, 145)),
            },
            InnerPropertyInfo {
                name: "bare".into(),
                cst_ptr: pointer(146, 150, SyntaxKind::KT_PROPERTY_DECL),
                implicit_value: true,
                getter: None,
                setter: None,
            },
        ]),
        class_init: Box::new([range(151, 155), range(156, 160)]),
        annotations: Box::new([range(161, 165)]),
    };
    assert!(methods[0].is_constructor());
    assert!(bodies.properties[0].has_getter());
    assert!(!bodies.properties[1].has_getter());
    let expected = [
        (InnerMember::Method(0), range(101, 110)),
        (InnerMember::Field(0), range(111, 115)),
        (InnerMember::Initializer(0), range(116, 120)),
        (InnerMember::ClassInit, range(151, 155)),
        (InnerMember::ClassInit, range(156, 160)),
        (
            InnerMember::Accessor {
                property: 0,
                setter: false,
            },
            range(125, 130),
        ),
        (
            InnerMember::Accessor {
                property: 0,
                setter: true,
            },
            range(135, 145),
        ),
        (InnerMember::Annotations, range(161, 165)),
    ];
    assert_eq!(
        bodies.sites_at(&methods, 0.into()).collect::<Vec<_>>(),
        expected
    );
    let base = TextSize::from(100);
    let mut body = vlie_hir_model::BodyWithSourceMap {
        body: Body {
            anonymous_classes: Box::new([vlie_hir_model::AnonymousClassInfo {
                base_type: vlie_item_tree::TypeRef::named([], vlie_item_tree::Name::new("C")),
                other_supertypes: Box::new([]),
                diamond: false,
                qualified: false,
                declaration_site: None,
                methods: Box::new(methods),
                bodies,
            }]),
            ..Body::default()
        },
        source_map: BodySourceMap::default(),
        scopes: vlie_hir_model::BodyScopes::empty(),
    };
    body.make_relative(base);
    let class = &body.body.anonymous_classes[0];
    let bodies = &class.bodies;
    let methods = &class.methods;
    assert_eq!(bodies.fields[0].cst_ptr.range_in_body(), range(11, 15));
    assert_eq!(bodies.properties[0].cst_ptr.range_in_body(), range(21, 45));
    assert_eq!(bodies.properties[0].getter, Some(range(25, 30)));
    assert_eq!(bodies.properties[0].setter, Some(range(35, 45)));
    assert_eq!(bodies.properties[1].getter, None);
    assert_eq!(bodies.sites_at(methods, base).collect::<Vec<_>>(), expected);
    assert_eq!(
        bodies.sites_at(methods, 200.into()).collect::<Vec<_>>(),
        expected.map(|(member, at)| (member, at + base))
    );
}

#[test]
fn final_byte_of_a_recovered_block_never_leaves_its_range() {
    use vlie_hir_model::source_map::last_byte_range;
    for (input, expected) in [
        (range(0, 0), range(0, 0)),
        (range(20, 20), range(20, 20)),
        (range(0, 1), range(0, 1)),
        (range(10, 15), range(14, 15)),
        (range(u32::MAX - 2, u32::MAX), range(u32::MAX - 1, u32::MAX)),
    ] {
        assert_eq!(last_byte_range(input), expected);
        assert!(input.contains_range(expected));
    }
}

#[test]
fn empty_recovery_pointer_resolves_between_written_tokens() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_parse_queries::SyntaxNode;
    let raw = |kind: SyntaxKind| RawKind(kind as u16);
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.token(raw(SyntaxKind::L_BRACE), "{");
    builder.start_node(raw(SyntaxKind::ERROR));
    builder.finish_node();
    builder.token(raw(SyntaxKind::R_BRACE), "}");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    let empty = root.children().next().unwrap();
    let ptr = CstPtr::from_node(&empty, TextSize::default());
    assert_eq!(ptr.range_in_body(), range(1, 1));
    assert_eq!(ptr.node_in_file(&root, TextSize::default()), Some(empty));
}

#[test]
fn empty_recovery_pointers_distinguish_sibling_kinds_at_same_offset() {
    use rowan::{GreenNodeBuilder, SyntaxKind as RawKind};
    use vlie_parse_queries::SyntaxNode;
    let raw = |kind: SyntaxKind| RawKind(kind as u16);
    let mut builder = GreenNodeBuilder::new();
    builder.start_node(raw(SyntaxKind::BLOCK));
    builder.token(raw(SyntaxKind::L_BRACE), "{");
    for kind in [SyntaxKind::ERROR, SyntaxKind::NAME_REF] {
        builder.start_node(raw(kind));
        builder.finish_node();
    }
    builder.token(raw(SyntaxKind::R_BRACE), "}");
    builder.finish_node();
    let root = SyntaxNode::new_root(builder.finish());
    for child in root.children() {
        let ptr = CstPtr::from_node(&child, TextSize::default());
        assert_eq!(ptr.range_in_body(), range(1, 1));
        assert_eq!(ptr.node_in_file(&root, TextSize::default()), Some(child));
    }
    let missing = CstPtr::new(range(1, 1), SyntaxKind::METHOD_DECL);
    assert_eq!(missing.node_in_file(&root, TextSize::default()), None);
}

#[test]
fn unrepresentable_source_ranges_do_not_overflow_file_projections() {
    let mut body = Body::default();
    let mut map = BodySourceMap::default();
    let expr = body.exprs.alloc(Expr::Missing);
    let binding = body.bindings.alloc(Binding {
        name: "x".into(),
        is_mutable: false,
        annotations: Box::new([]),
    });
    let pat = body.pats.alloc(Pat::Bind {
        binding,
        subpat: None,
    });
    let relative = range(2, 4);
    let pointer = CstPtr::new(relative, SyntaxKind::NAME);
    map.expr_map_back.insert(expr, Some(pointer.clone()));
    map.binding_map_back.insert(binding, Some(pointer.clone()));
    map.pat_map_back.insert(pat, Some(pointer.clone()));
    map.binding_names.insert(binding, relative);
    map.implicit_property_name = Some(relative);
    map.implicit_return_anchor = Some(relative.end());
    map.implicit_return_funs.insert(expr, Some(relative.end()));
    map.catch_keywords.insert(binding, relative);
    map.statement_keywords.insert(expr, relative);
    map.member_names.insert(expr, relative);
    map.invocation_sites.insert(expr, relative);
    map.parenthesized.insert(expr, relative);
    map.conflicting_pattern_variables
        .push((relative, "x".into()));

    use vlie_diagnostics::{Diagnostic, DiagnosticKind, TextReplacement};
    let diagnostic = Diagnostic::new(DiagnosticKind::TypeMismatch, relative)
        .with_reported_at(relative.end())
        .with_suppression_at(relative.start())
        .with_checked_at(relative.end())
        .with_replacement(TextReplacement {
            range: relative,
            text: "42".into(),
            title: "Replace initializer".into(),
            names: Box::new([]),
        })
        .with_related(FileId::new(1), range(7, 9), "Related declaration");
    map.diagnostics.push(diagnostic.clone());
    let convention = ConventionSite {
        expr,
        range: relative,
        kind: ConventionSiteKind::Delegate,
    };
    let inner = vlie_hir_model::InnerBodies {
        class_init: Box::new([range(0, 1), relative]),
        ..Default::default()
    };
    let base = TextSize::from(u32::MAX - 3);
    let projected = vlie_hir_model::diagnostic_at(diagnostic.clone(), base);
    assert_eq!(
        map.diagnostics_at(base).collect::<Vec<_>>(),
        std::slice::from_ref(&projected)
    );
    assert_eq!(projected.range, TextRange::default());
    assert_eq!(projected.reported_at(), TextSize::default());
    assert_eq!(projected.suppression_offset(), TextSize::from(u32::MAX - 1));
    assert_eq!(projected.checked_at(), None);
    assert!(projected.replacement().is_none());
    assert_eq!(projected.related(), diagnostic.related());
    let all_invalid = vlie_hir_model::diagnostic_at(diagnostic.clone(), TextSize::from(u32::MAX));
    assert_eq!(all_invalid.context.as_ref().unwrap().suppression_at, None);
    assert_eq!(all_invalid.context.as_ref().unwrap().reported_at, None);
    assert_eq!(pointer.file_range(base), TextRange::default());
    assert_eq!(convention.file_range(base), TextRange::default());
    assert_eq!(
        inner.sites_at(&[], base).collect::<Vec<_>>(),
        [(
            vlie_hir_model::InnerMember::ClassInit,
            range(u32::MAX - 3, u32::MAX - 2)
        )]
    );
    assert_eq!(map.binding_name_range_at(binding, base), None);
    assert_eq!(map.binding_name_ranges_at(base).next(), None);
    assert_eq!(map.implicit_property_name_at(base), None);
    assert_eq!(map.implicit_return_anchor_at(base), None);
    assert_eq!(
        map.implicit_return_functions_at(base).collect::<Vec<_>>(),
        [(expr, None)]
    );
    assert_eq!(map.expr_range_at(expr, base), TextRange::default());
    assert_eq!(
        map.expr_diagnostic_range_at(&body, expr, base),
        TextRange::default()
    );
    assert_eq!(map.pat_range_at(pat, base), TextRange::default());
    assert_eq!(map.binding_range_at(binding, base), TextRange::default());
    assert_eq!(map.catch_keyword_at(&binding, base), None);
    assert_eq!(map.statement_keyword_at(&expr, base), None);
    assert_eq!(map.member_name_at(&expr, base), None);
    assert_eq!(map.invocation_site_at(&expr, base), None);
    assert_eq!(map.parenthesized_range_at(&expr, base), None);
    assert_eq!(map.conflicting_pattern_variables_at(base).next(), None);

    let last_valid = TextSize::from(u32::MAX - 4);
    assert_eq!(
        map.expr_range_at(expr, last_valid),
        range(u32::MAX - 2, u32::MAX)
    );
    assert_eq!(
        map.binding_name_range_at(binding, last_valid),
        Some(map.expr_range_at(expr, last_valid))
    );
    assert_eq!(
        pointer.file_range(last_valid),
        map.expr_range_at(expr, last_valid)
    );
    assert_eq!(
        convention.file_range(last_valid),
        pointer.file_range(last_valid)
    );
    let valid_diagnostic = map.diagnostics_at(last_valid).next().unwrap();
    assert_eq!(valid_diagnostic.range, pointer.file_range(last_valid));
    assert_eq!(
        valid_diagnostic.replacement().unwrap().range,
        valid_diagnostic.range
    );
    assert_eq!(
        valid_diagnostic.checked_at(),
        Some(TextSize::from(u32::MAX))
    );
    assert_eq!(valid_diagnostic.related(), diagnostic.related());
}
