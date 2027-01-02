// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_lower_java::{FieldInit, FieldInitBody, JavaFieldInitLowering};
use vlie_hir_model::{Expr, FunctionLoc, HirNode, ItemLoc, WalkStep, walk_body};

use crate::common::{JavaCase, source_text};

fn lower_first_constructor(case: &JavaCase) -> FieldInitBody<'_> {
    let db = case.db.db();
    let loc = ItemLoc::top_level(0);
    let class = FunctionLoc::of_member(db, case.id, loc.clone(), 0);
    let lowering = JavaFieldInitLowering::new(db, case.file).expect("Java file");
    let member_index = vlie_declaration_index::navigate_class_item(lowering.tree(), &loc)
        .expect("class declaration")
        .members
        .iter()
        .position(|member| matches!(member, vlie_item_tree::MemberItem::Constructor(_)))
        .expect("first constructor") as u32;
    lowering
        .lower(class, FieldInit::Constructor(member_index))
        .expect("constructor field initialization")
}

#[test]
fn initialization_without_blank_final_fields_or_blocks_has_no_body() {
    let case = JavaCase::new("class C { int x = 1; final int y = 2; }");
    let context = JavaFieldInitLowering::new(case.db.db(), case.file).unwrap();
    let func = FunctionLoc::of_member(case.db.db(), case.id, ItemLoc::top_level(0), 0);
    assert!(context.lower(func, FieldInit::DefaultConstructor).is_none());
    assert!(context.lower(func, FieldInit::Static).is_none());
    assert!(context.lower(func, FieldInit::Constructor(999)).is_none());
    assert!(context.lower(func, FieldInit::Constructor(0)).is_none());
    assert!(
        context
            .lower(func, FieldInit::PluginConstructor(999))
            .is_none()
    );
}

#[test]
fn non_java_file_has_no_java_field_initializer_context() {
    let (db, file) = vlie_salsa::TestDb::single_kotlin("class C");
    assert!(JavaFieldInitLowering::new(db.db(), file).is_none());
}

#[test]
fn assignment_order_places_initializers_after_an_explicit_super_invocation() {
    let source = "class C { final int x; int y = init(); { block(); } C() { before(); super(); x = after(); } }";
    let case = JavaCase::new(source);
    let init = lower_first_constructor(&case);
    assert!(!init.delegates);
    assert_eq!(init.fields.len(), 1);
    assert_eq!(source_text(source, init.fields[0].1), "x");
    assert!(source_text(source, init.early.unwrap()).contains("before(); super();"));
    assert_eq!(source_text(source, init.end.unwrap()), "}");
    let body = init.body;
    let mut calls = Vec::new();
    walk_body(&body.body, |step| {
        if let WalkStep::Enter(HirNode::Expr(id)) = step
            && let Expr::Call { method_name, .. } = &body.body.exprs[id]
        {
            calls.push(method_name.as_str());
        }
    });
    assert_eq!(calls, ["before", "super", "init", "block", "after"]);
}

#[test]
fn delegated_constructor_assigns_fields_without_running_initializers() {
    let case = JavaCase::new(
        "class C { final int x; int y = init(); { block(); } C() { this(1); } C(int n) { x = n; } }",
    );
    let init = lower_first_constructor(&case);
    assert!(init.delegates);
    let field = init.fields[0].0;
    let body = init.body;
    let mut calls = Vec::new();
    let mut assigned = Vec::new();
    walk_body(&body.body, |step| {
        if let WalkStep::Enter(HirNode::Expr(id)) = step {
            match &body.body.exprs[id] {
                Expr::Call { method_name, .. } => calls.push(method_name.as_str()),
                Expr::Assign { target, .. } => {
                    if let Expr::LocalRef(binding) = body.body.exprs[*target] {
                        assigned.push(binding);
                    }
                }
                _ => {}
            }
        }
    });
    assert_eq!(calls, ["this"]);
    assert_eq!(assigned, [field]);
}

#[test]
fn compact_constructor_initializes_record_fields_with_distinct_component_bindings() {
    let case = JavaCase::new("record C(int x) { C { use(x); } }");
    let init = lower_first_constructor(&case);
    assert!(init.compact);
    assert_eq!(init.fields.len(), 1);
    let field = init.fields[0].0;
    let body = init.body;
    let use_arg = body
        .body
        .exprs
        .iter()
        .find_map(|(_, exp)| match exp {
            Expr::Call {
                method_name, args, ..
            } if method_name == "use" => Some(args[0]),
            _ => None,
        })
        .unwrap();
    let parameter = body.scopes.local_named(use_arg, "x").unwrap();
    assert_ne!(parameter, field);
    assert_eq!(body.body.bindings[parameter].name, "x");
}

#[test]
fn plugin_rejects_assignments_to_undeclared_fields_before_lowering() {
    use vlie_extension_abi as api;
    let mut case = JavaCase::new("@p.Gen class C { final int x; }");
    install_constructor_plugin(
        &mut case,
        api::PluginOutput {
            members: vec![api::Member::Constructor(api::ConstructorOut {
                params: Vec::new(),
                access: api::Access::Public,
                annotations: Vec::new(),
                cause: None,
                assigns: Some(vec!["missing".into(), "x".into()]),
                origin: None,
            })],
            facts: Vec::new(),
        },
    );
    let db = case.db.db();
    let loc = ItemLoc::top_level(0);
    let class = FunctionLoc::of_member(db, case.id, loc.clone(), 0);
    let lowering = JavaFieldInitLowering::new(db, case.file).unwrap();
    let index = vlie_declaration_index::navigate_class_item(lowering.tree(), &loc)
        .unwrap()
        .members
        .len() as u32;
    // The declaration port rejects a nonexistent field before a synthetic
    // constructor can enter field-initialization lowering.
    assert!(
        lowering
            .lower(class, FieldInit::PluginConstructor(index))
            .is_none()
    );
}

fn install_constructor_plugin(case: &mut JavaCase, output: vlie_extension_abi::PluginOutput) {
    use std::sync::Arc;
    use vlie_extension_abi::ExtensionInfo;
    use vlie_test_mocks::MockExtensionHost;

    let host = Arc::new(MockExtensionHost::new(vec![ExtensionInfo {
        id: "generate".into(),
        content_hash: [1; 32],
        referenced_names: vec!["p.Gen".into()],
        processor: None,
        annotations: vec!["p.Gen".into()],
        local_types: Vec::new(),
        helpers: Vec::new(),
        stripped_elements: Vec::new(),
        sneaky_throws_annotations: Vec::new(),
        config_files: Vec::new(),
        config_import: None,
    }]));
    host.script("generate", "C", Ok(output));
    case.db
        .db_mut()
        .set_extension_host(host, Default::default(), Default::default());
}

#[test]
fn field_initialization_context_reads_plugin_assignments_and_modifications() {
    use vlie_extension_abi as api;

    let source = "@p.Gen class C { int promoted; int lazy = skip(); int ordinary = keep(); }";
    for origin in [None, Some("p.Gen".into())] {
        let output = api::PluginOutput {
            members: vec![api::Member::Constructor(api::ConstructorOut {
                params: Vec::new(),
                access: api::Access::Public,
                annotations: Vec::new(),
                cause: None,
                // The ordinary initialized field is a valid assignment name,
                // but the blank-final model does not track it.
                assigns: Some(vec!["ordinary".into(), "promoted".into()]),
                origin: origin.clone(),
            })],
            facts: vec![
                api::Fact::Modify {
                    slot: Some(0),
                    modality: None,
                    access: None,
                    is_static: None,
                    is_final: Some(true),
                    ty: None,
                    annotations: Vec::new(),
                },
                api::Fact::Modify {
                    slot: Some(1),
                    modality: None,
                    access: None,
                    is_static: None,
                    is_final: None,
                    ty: Some(api::Type::Class {
                        name: "Object".into(),
                        args: Vec::new(),
                        nullable: api::Nullness::Unknown,
                    }),
                    annotations: Vec::new(),
                },
            ],
        };
        let mut case = JavaCase::new(source);
        install_constructor_plugin(&mut case, output);
        let db = case.db.db();
        let loc = ItemLoc::top_level(0);
        let class = FunctionLoc::of_member(db, case.id, loc.clone(), 0);
        let lowering = JavaFieldInitLowering::new(db, case.file).unwrap();
        let member_index = vlie_declaration_index::navigate_class_item(lowering.tree(), &loc)
            .unwrap()
            .members
            .len() as u32;
        let init = lowering
            .lower(class, FieldInit::PluginConstructor(member_index))
            .expect("plugin constructor's initialization body");
        let [(field, name)] = init.fields.as_ref() else {
            panic!("one promoted blank final field");
        };
        assert_eq!(source_text(source, *name), "promoted");
        let end = init.end.expect("plugin origin or cause range");
        if origin.is_some() {
            assert_eq!(source_text(source, end).trim(), "@p.Gen");
        } else {
            assert_eq!(source_text(source, end).trim(), source);
        }
        let calls: Vec<_> = init
            .body
            .body
            .exprs
            .iter()
            .filter_map(|(_, exp)| match exp {
                Expr::Call { method_name, .. } => Some(method_name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(calls, ["keep"]);
        let assignments: Vec<_> = init
            .body
            .body
            .exprs
            .iter()
            .filter_map(|(id, exp)| match exp {
                Expr::Assign { target, .. } => Some((id, *target)),
                _ => None,
            })
            .collect();
        let [(assignment, target)] = assignments.as_slice() else {
            panic!("one tracked assignment");
        };
        assert!(
            matches!(init.body.body.exprs[*target], Expr::LocalRef(binding) if &binding == field)
        );
        assert_eq!(
            init.body.source_map.report_site(assignment).unwrap().range,
            end
        );
    }
}

#[test]
fn field_initialization_context_rejects_plugin_constructor_without_initialization_contract() {
    use vlie_extension_abi as api;
    let mut case = JavaCase::new("@p.Gen class C { final int x; }");
    install_constructor_plugin(
        &mut case,
        api::PluginOutput {
            members: vec![api::Member::Constructor(api::ConstructorOut {
                params: Vec::new(),
                access: api::Access::Public,
                annotations: Vec::new(),
                cause: None,
                assigns: None,
                origin: None,
            })],
            facts: Vec::new(),
        },
    );
    let db = case.db.db();
    let loc = ItemLoc::top_level(0);
    let class = FunctionLoc::of_member(db, case.id, loc.clone(), 0);
    let lowering = JavaFieldInitLowering::new(db, case.file).unwrap();
    let index = vlie_declaration_index::navigate_class_item(lowering.tree(), &loc)
        .unwrap()
        .members
        .len() as u32;
    assert!(
        lowering
            .lower(class, FieldInit::PluginConstructor(index))
            .is_none()
    );
}
