// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::assignment_plugin_receiver_fit`.

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{Expr, ExprId, FunctionLoc, function_body};
use vlie_inference_candidate_mapping::assignment_plugin_receiver_fit::takes;
use vlie_inference_candidate_preparation::java_property_lookup::{
    find as find_java_property, read as read_java_property,
};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;
use vlie_name_resolution::ResolvedName;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions, TestDb};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, find_expr,
    member_index_named, resolve_class,
};

fn configure_assignment_plugin(db: &mut TestDb, file_ids: &[FileId], annotations: &[&str]) {
    let args: Vec<String> = annotations
        .iter()
        .flat_map(|ann| {
            [
                "-P".to_string(),
                format!("plugin:org.jetbrains.kotlin.assignment:annotation={ann}"),
            ]
        })
        .collect();
    let options = Arc::new(KotlincOptions::parse(&args));
    let comp_id = CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new_static("main"),
    };
    let mut by_file = BTreeMap::new();
    for &fid in file_ids {
        by_file.insert(fid, comp_id.clone());
    }
    let mut compilations = BTreeMap::new();
    compilations.insert(
        comp_id,
        Compilation {
            kotlinc: Some(options),
            ..Compilation::default()
        },
    );
    let fc = FileCompilations::new(db.db_mut(), by_file, compilations);
    db.db_mut().set_file_compilations(fc);
}

fn all_file_ids(max_exclusive: u32) -> Vec<FileId> {
    (0..max_exclusive).map(FileId::new).collect()
}

fn first_assign_target<'db>(ctx: &InferenceContext<'db>) -> ExprId<'db> {
    let assign_id = find_expr(ctx, |e| matches!(e, Expr::Assign { .. }));
    match &ctx.bwsm.body.exprs[assign_id] {
        Expr::Assign { target, .. } => *target,
        _ => unreachable!(),
    }
}

#[test]
fn returns_false_when_kotlinc_options_are_absent_or_annotations_empty() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, fid) = db.add_kotlin(
        "package demo\n\
         annotation class ValueContainer\n\
         @ValueContainer\n\
         class Property {\n\
             fun assign(v: Int) {}\n\
         }\n\
         class Holder {\n\
             val prop: Property = Property()\n\
             fun run() {\n\
                 prop = 1\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let prop_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Property"),
        &[],
        Nullability::NotNull,
    );
    let prop_idx = member_index_named(db.db(), holder_tid, "prop");

    // Without kotlinc options configured at all -> false.
    let mut ctx = context_for(db.db(), sf, 2, 1);
    let target = first_assign_target(&ctx);
    ctx.in_progress.path_resolutions.insert(
        target,
        ResolvedName::Member {
            owner: holder_tid,
            member_index: prop_idx,
        },
    );
    ctx.in_progress
        .record_expr(target, InferTy::Resolved(prop_ty));
    assert!(!takes(&mut ctx, target));

    // With kotlinc options present, but zero assignment annotations -> false.
    drop(ctx);
    configure_assignment_plugin(&mut db, &all_file_ids(fid.index() + 1), &[]);
    let mut ctx2 = context_for(db.db(), sf, 2, 1);
    let target2 = first_assign_target(&ctx2);
    let prop_ty2 = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Property"),
        &[],
        Nullability::NotNull,
    );
    let holder_tid2 = resolve_class(db.db(), "demo", "Holder");
    let prop_idx2 = member_index_named(db.db(), holder_tid2, "prop");
    ctx2.in_progress.path_resolutions.insert(
        target2,
        ResolvedName::Member {
            owner: holder_tid2,
            member_index: prop_idx2,
        },
    );
    ctx2.in_progress
        .record_expr(target2, InferTy::Resolved(prop_ty2));
    assert!(!takes(&mut ctx2, target2));
}

#[test]
fn matches_annotated_val_member_property_and_rejects_var_and_lateinit_and_enum() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, fid) = db.add_kotlin(
        "package demo\n\
         annotation class ValueContainer\n\
         @ValueContainer\n\
         class Property\n\
         enum class Kind { A }\n\
         class Holder {\n\
             val readOnly: Property = Property()\n\
             var mutable: Property = Property()\n\
             lateinit var late: Property\n\
             fun assignVal() { readOnly = 1 }\n\
             fun assignVar() { mutable = 1 }\n\
             fun assignLate() { late = 1 }\n\
             fun assignEnum() { Kind.A = 1 }\n\
         }\n",
    );
    db.seal_workspace();
    configure_assignment_plugin(
        &mut db,
        &all_file_ids(fid.index() + 1),
        &["demo.ValueContainer"],
    );

    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let kind_tid = resolve_class(db.db(), "demo", "Kind");
    let prop_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Property"),
        &[],
        Nullability::NotNull,
    );

    // `val` property with annotated type -> true.
    let mut ctx_val = context_for(db.db(), sf, 3, 3);
    let t_val = first_assign_target(&ctx_val);
    ctx_val.in_progress.path_resolutions.insert(
        t_val,
        ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "readOnly"),
        },
    );
    ctx_val
        .in_progress
        .record_expr(t_val, InferTy::Resolved(prop_ty));
    assert!(takes(&mut ctx_val, t_val));

    // `var` property -> false (not a `val`).
    let mut ctx_var = context_for(db.db(), sf, 3, 4);
    let t_var = first_assign_target(&ctx_var);
    ctx_var.in_progress.path_resolutions.insert(
        t_var,
        ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "mutable"),
        },
    );
    ctx_var
        .in_progress
        .record_expr(t_var, InferTy::Resolved(prop_ty));
    assert!(!takes(&mut ctx_var, t_var));

    // `lateinit var` property -> false.
    let mut ctx_late = context_for(db.db(), sf, 3, 5);
    let t_late = first_assign_target(&ctx_late);
    ctx_late.in_progress.path_resolutions.insert(
        t_late,
        ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "late"),
        },
    );
    ctx_late
        .in_progress
        .record_expr(t_late, InferTy::Resolved(prop_ty));
    assert!(!takes(&mut ctx_late, t_late));

    // Enum constant is explicitly excluded by `!matches!(member.kind, MemberDeclKind::EnumConstant)`.
    let mut ctx_enum = context_for(db.db(), sf, 3, 6);
    let t_enum = first_assign_target(&ctx_enum);
    ctx_enum.in_progress.field_resolutions.insert(
        t_enum,
        Some((kind_tid, member_index_named(db.db(), kind_tid, "A"))),
    );
    ctx_enum
        .in_progress
        .record_expr(t_enum, InferTy::Resolved(prop_ty));
    assert!(!takes(&mut ctx_enum, t_enum));
}

#[test]
fn matches_annotation_inherited_through_superclass_and_interface_and_nested_annotation_fqn() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, fid) = db.add_kotlin(
        "package demo\n\
         class Outer {\n\
             annotation class Marker\n\
         }\n\
         @Outer.Marker\n\
         interface BaseProp\n\
         open class MidProp : BaseProp\n\
         class LeafProp : MidProp()\n\
         class PlainProp\n\
         class Holder {\n\
             val leaf: LeafProp = LeafProp()\n\
             val plain: PlainProp = PlainProp()\n\
             fun assignLeaf() { leaf = 1 }\n\
             fun assignPlain() { plain = 1 }\n\
         }\n",
    );
    db.seal_workspace();
    configure_assignment_plugin(
        &mut db,
        &all_file_ids(fid.index() + 1),
        &["demo.Outer.Marker"],
    );

    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let leaf_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "LeafProp"),
        &[],
        Nullability::NotNull,
    );
    let plain_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "PlainProp"),
        &[],
        Nullability::NotNull,
    );

    // Transitive interface annotation on LeafProp -> MidProp -> BaseProp -> true.
    let mut ctx_leaf = context_for(db.db(), sf, 5, 2);
    let t_leaf = first_assign_target(&ctx_leaf);
    ctx_leaf.in_progress.path_resolutions.insert(
        t_leaf,
        ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "leaf"),
        },
    );
    ctx_leaf
        .in_progress
        .record_expr(t_leaf, InferTy::Resolved(leaf_ty));
    assert!(takes(&mut ctx_leaf, t_leaf));

    // Unannotated PlainProp -> false.
    let mut ctx_plain = context_for(db.db(), sf, 5, 3);
    let t_plain = first_assign_target(&ctx_plain);
    ctx_plain.in_progress.path_resolutions.insert(
        t_plain,
        ResolvedName::Member {
            owner: holder_tid,
            member_index: member_index_named(db.db(), holder_tid, "plain"),
        },
    );
    ctx_plain
        .in_progress
        .record_expr(t_plain, InferTy::Resolved(plain_ty));
    assert!(!takes(&mut ctx_plain, t_plain));
}

#[test]
fn constructor_val_property_in_class_init_is_val_while_constructor_var_and_plain_local_are_not() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, fid) = db.add_kotlin(
        "package demo\n\
         annotation class ValueContainer\n\
         @ValueContainer\n\
         class Property\n\
         class WithVal(val p: Property) {\n\
             init { p = 1 }\n\
         }\n\
         class WithVar(var p: Property) {\n\
             init { p = 1 }\n\
         }\n\
         class WithParam(p: Property) {\n\
             init { p = 1 }\n\
         }\n",
    );
    db.seal_workspace();
    configure_assignment_plugin(
        &mut db,
        &all_file_ids(fid.index() + 1),
        &["demo.ValueContainer"],
    );

    let prop_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Property"),
        &[],
        Nullability::NotNull,
    );

    let init_ctx = |top_level: u32| {
        let func =
            FunctionLoc::class_init(db.db(), sf.file_id(db.db()), ItemLoc::top_level(top_level));
        let bwsm = function_body(db.db(), func);
        let fim = file_import_map(db.db(), sf);
        InferenceContext::new(db.db(), func, bwsm, fim)
    };

    // Primary constructor `val p` in `init` -> `is_val` returns true -> `takes` returns true.
    let mut ctx_val = init_ctx(2);
    let t_val = first_assign_target(&ctx_val);
    ctx_val
        .in_progress
        .record_expr(t_val, InferTy::Resolved(prop_ty));
    assert!(takes(&mut ctx_val, t_val));

    // Primary constructor `var p` in `init` -> mutable -> false.
    let mut ctx_var = init_ctx(3);
    let t_var = first_assign_target(&ctx_var);
    ctx_var
        .in_progress
        .record_expr(t_var, InferTy::Resolved(prop_ty));
    assert!(!takes(&mut ctx_var, t_var));

    // Non-property constructor parameter `p` -> neither `is_property` nor `constructor_properties` -> false.
    let mut ctx_param = init_ctx(4);
    let t_param = first_assign_target(&ctx_param);
    ctx_param
        .in_progress
        .record_expr(t_param, InferTy::Resolved(prop_ty));
    assert!(!takes(&mut ctx_param, t_param));
}

#[test]
fn java_read_only_property_matches_while_writable_java_property_does_not() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package demo;\n\
         public class Bean {\n\
             public Property getReadOnly() { return null; }\n\
             public Property getWritable() { return null; }\n\
             public void setWritable(Property p) {}\n\
         }\n",
    );
    let (sf, fid) = db.add_kotlin(
        "package demo\n\
         annotation class ValueContainer\n\
         @ValueContainer\n\
         class Property\n\
         fun useReadOnly(b: Bean) { b.readOnly = 1 }\n\
         fun useWritable(b: Bean) { b.writable = 1 }\n",
    );
    db.seal_workspace();
    configure_assignment_plugin(
        &mut db,
        &all_file_ids(fid.index() + 1),
        &["demo.ValueContainer"],
    );

    let bean_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Bean"),
        &[],
        Nullability::NotNull,
    );

    // Java property with getter only (`is_writable == Some(false)`) -> true.
    let mut ctx_ro = context_for(db.db(), sf, 2, 0);
    let t_ro = first_assign_target(&ctx_ro);
    let ro_prop = find_java_property(&ctx_ro, t_ro, bean_ty, "readOnly", Getters::Accessible)
        .expect("expected readOnly Java property");
    let ro_ty = read_java_property(&mut ctx_ro, t_ro, ro_prop);
    ctx_ro.in_progress.record_expr(t_ro, ro_ty);
    assert!(takes(&mut ctx_ro, t_ro));

    // Java property with both getter and setter (`is_writable == Some(true)`) -> false.
    let mut ctx_rw = context_for(db.db(), sf, 3, 0);
    let t_rw = first_assign_target(&ctx_rw);
    let rw_prop = find_java_property(&ctx_rw, t_rw, bean_ty, "writable", Getters::Accessible)
        .expect("expected writable Java property");
    let rw_ty = read_java_property(&mut ctx_rw, t_rw, rw_prop);
    ctx_rw.in_progress.record_expr(t_rw, rw_ty);
    assert!(!takes(&mut ctx_rw, t_rw));
}

#[test]
fn unwraps_safe_call_and_rejects_unresolved_type_and_handles_intersection_receiver() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, fid) = db.add_kotlin(
        "package demo\n\
         annotation class ValueContainer\n\
         @ValueContainer\n\
         interface Marked\n\
         interface Other\n\
         class Holder {\n\
             val prop: Marked? = null\n\
         }\n\
         fun assignSafe(h: Holder?) {\n\
             h?.prop = 1\n\
         }\n",
    );
    db.seal_workspace();
    configure_assignment_plugin(
        &mut db,
        &all_file_ids(fid.index() + 1),
        &["demo.ValueContainer"],
    );

    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let prop_idx = member_index_named(db.db(), holder_tid, "prop");
    let marked_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Marked"),
        &[],
        Nullability::NotNull,
    );
    let other_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Other"),
        &[],
        Nullability::NotNull,
    );

    let mut ctx = context_for(db.db(), sf, 4, 0);
    let outer_target = first_assign_target(&ctx);
    let inner_target = match &ctx.bwsm.body.exprs[outer_target] {
        Expr::SafeCall { call, .. } => *call,
        _ => outer_target,
    };
    ctx.in_progress
        .field_resolutions
        .insert(inner_target, Some((holder_tid, prop_idx)));

    // Unresolved inference var as target type -> returns false.
    let var = ctx.table.fresh_var();
    ctx.in_progress.record_expr(inner_target, var);
    assert!(!takes(&mut ctx, outer_target));

    // Intersection type containing an annotated interface -> returns true through `written`.
    let inter = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([other_ty, marked_ty])),
        Nullability::NotNull,
    );
    ctx.in_progress
        .record_expr(inner_target, InferTy::Resolved(inter));
    assert!(takes(&mut ctx, outer_target));
}

#[test]
fn unwraps_annotated_assignment_target_and_handles_multiple_configured_annotations() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, fid) = db.add_kotlin(
        "package demo\n\
         annotation class FirstMarker\n\
         annotation class SecondMarker\n\
         @SecondMarker\n\
         class Property\n\
         class Holder {\n\
             val prop: Property = Property()\n\
             fun assignAnnotated() {\n\
                 @Suppress(\"UNUSED\") prop = 1\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    configure_assignment_plugin(
        &mut db,
        &all_file_ids(fid.index() + 1),
        &["demo.FirstMarker", "demo.SecondMarker"],
    );

    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let prop_idx = member_index_named(db.db(), holder_tid, "prop");
    let prop_ty = applied_ty(
        db.db(),
        resolve_class(db.db(), "demo", "Property"),
        &[],
        Nullability::NotNull,
    );

    let mut ctx = context_for(db.db(), sf, 3, 1);
    let outer_target = first_assign_target(&ctx);
    let inner_target = match &ctx.bwsm.body.exprs[outer_target] {
        Expr::Annotated { expr, .. } => *expr,
        _ => outer_target,
    };
    ctx.in_progress.path_resolutions.insert(
        inner_target,
        ResolvedName::Member {
            owner: holder_tid,
            member_index: prop_idx,
        },
    );
    ctx.in_progress
        .record_expr(inner_target, InferTy::Resolved(prop_ty));

    assert!(takes(&mut ctx, outer_target));
}
