// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `setter_access::check` on declared Kotlin properties,
//! visibility rules, file facades, extensions, Java fields, and API versions.

use std::collections::BTreeMap;

use smol_str::SmolStr;
use vlie_core::{KotlinCompilerVersion, KotlinVersion};
use vlie_declaration_index::{declared_nested_type_id, source_facade};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_candidate_mapping::setter_access::{Write, check};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{ModuleAssignments, TestDb};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, member_index_named, resolve_class,
};

use super::{assign_target, context_for_loc, set_kotlin_versions};

#[test]
fn check_diagnoses_val_reassignment_and_allows_var_and_lateinit_val() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Holder {\n\
             val fixed: Int = 1\n\
             var mutable: Int = 2\n\
             lateinit val badLate: String\n\
         }\n\
         fun caller(h: Holder) {\n\
             h.fixed = 3\n\
         }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let holder = resolve_class(d, "p", "Holder");
    let fixed_idx = member_index_named(d, holder, "fixed");
    let mutable_idx = member_index_named(d, holder, "mutable");
    let late_idx = member_index_named(d, holder, "badLate");

    let mut ctx = context_for(d, sf, 1, 0);
    let target = assign_target(&ctx);
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((holder, fixed_idx)));

    check(&mut ctx, target, Write::Undecided);
    assert!(ctx.in_progress.diagnostics.is_empty());

    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["fixed"]);

    ctx.in_progress.diagnostics.clear();
    check(&mut ctx, target, Write::Update);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );

    ctx.in_progress.diagnostics.clear();
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((holder, mutable_idx)));
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());

    ctx.in_progress
        .field_resolutions
        .insert(target, Some((holder, late_idx)));
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn check_diagnoses_java_final_field_and_enum_constant_written_from_kotlin() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class JData {\n\
             public final int locked = 1;\n\
             public int open = 2;\n\
         }\n\
         public enum JColor { RED }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun caller(d: JData) { d.locked = 3 }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let jdata = resolve_class(d, "p", "JData");
    let jcolor = resolve_class(d, "p", "JColor");
    let locked_idx = member_index_named(d, jdata, "locked");
    let open_idx = member_index_named(d, jdata, "open");
    let red_idx = member_index_named(d, jcolor, "RED");

    let mut ctx = context_for(d, sf, 0, 0);
    let target = assign_target(&ctx);

    ctx.in_progress
        .field_resolutions
        .insert(target, Some((jdata, locked_idx)));
    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["locked"]);

    ctx.in_progress.diagnostics.clear();
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((jdata, open_idx)));
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());

    ctx.in_progress
        .field_resolutions
        .insert(target, Some((jcolor, red_idx)));
    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["RED"]);
}

#[test]
fn check_enforces_private_setter_across_own_nested_and_external_callers_and_kotlinc_versions() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Account {\n\
             var balance: Int = 0\n\
                 private set\n\
             private var hiddenBoth: Int = 0\n\
                 private set\n\
             fun ownWrite() { balance = 1 }\n\
             class Nested {\n\
                 fun nestedWrite(a: Account) { a.balance = 2 }\n\
             }\n\
         }\n\
         fun outside(a: Account) { a.balance = 3 }\n",
    );
    db.seal_workspace();

    // 1. Inside own class -> allowed.
    let d = db.db();
    let account = resolve_class(d, "p", "Account");
    let balance_idx = member_index_named(d, account, "balance");
    let hidden_both_idx = member_index_named(d, account, "hiddenBoth");
    let own_idx = member_index_named(d, account, "ownWrite");
    let mut own_ctx = context_for(d, sf, 0, own_idx);
    let own_target = assign_target(&own_ctx);
    own_ctx.in_progress.path_resolutions.insert(
        own_target,
        ResolvedName::Member {
            owner: account,
            member_index: balance_idx,
        },
    );
    check(&mut own_ctx, own_target, Write::Assign);
    assert!(own_ctx.in_progress.diagnostics.is_empty());

    // 2. Inside nested class of same owner -> allowed.
    let nested = declared_nested_type_id(d, account, "Nested").expect("Nested");
    let tree = vlie_item_tree::queries::item_tree(d, sf);
    let nested_loc =
        vlie_declaration_index::locate_class_path(tree, &nested.fqn(d).class_path).expect("loc");
    let nested_write_idx = member_index_named(d, nested, "nestedWrite");
    let nested_func = FunctionLoc::of_member(d, sf.file_id(d), nested_loc, nested_write_idx);
    let mut nested_ctx = context_for_loc(d, sf, nested_func);
    let nested_target = assign_target(&nested_ctx);
    nested_ctx
        .in_progress
        .field_resolutions
        .insert(nested_target, Some((account, balance_idx)));
    check(&mut nested_ctx, nested_target, Write::Assign);
    assert!(nested_ctx.in_progress.diagnostics.is_empty());

    // 3. Outside caller with default kotlinc (>= 2.0.10): Assign, Update, Undecided all report K04003.
    let mut out_ctx = context_for(d, sf, 1, 0);
    let out_target = assign_target(&out_ctx);
    out_ctx
        .in_progress
        .field_resolutions
        .insert(out_target, Some((account, balance_idx)));
    for write in [Write::Assign, Write::Update, Write::Undecided] {
        out_ctx.in_progress.diagnostics.clear();
        check(&mut out_ctx, out_target, write);
        assert_eq!(out_ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            out_ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KInvisibleSetter
        );
        assert_eq!(
            out_ctx.in_progress.diagnostics[0].args.as_ref(),
            &["balance", "private", "Account"]
        );
    }

    // 4. Property itself is private too -> suppressed (K04002 owns it).
    out_ctx.in_progress.diagnostics.clear();
    out_ctx
        .in_progress
        .field_resolutions
        .insert(out_target, Some((account, hidden_both_idx)));
    check(&mut out_ctx, out_target, Write::Assign);
    assert!(out_ctx.in_progress.diagnostics.is_empty());
    drop(out_ctx);
    drop(nested_ctx);
    drop(own_ctx);

    // 5. kotlinc 2.0.0 (< 2.0.10): Assign still reports K04003, Update and Undecided do not.
    set_kotlin_versions(
        &mut db,
        KotlinVersion::V2_0,
        Some(KotlinCompilerVersion::new(2, 0, 0)),
    );
    let d = db.db();
    let account = resolve_class(d, "p", "Account");
    let balance_idx = member_index_named(d, account, "balance");
    let mut old_ctx = context_for(d, sf, 1, 0);
    let old_target = assign_target(&old_ctx);
    old_ctx
        .in_progress
        .field_resolutions
        .insert(old_target, Some((account, balance_idx)));

    check(&mut old_ctx, old_target, Write::Update);
    assert!(old_ctx.in_progress.diagnostics.is_empty());
    check(&mut old_ctx, old_target, Write::Undecided);
    assert!(old_ctx.in_progress.diagnostics.is_empty());
    check(&mut old_ctx, old_target, Write::Assign);
    assert_eq!(old_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        old_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
}

#[test]
fn check_enforces_protected_and_internal_setters_across_subclass_and_modules() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf_decl, decl_id) = db.add_file_at(
        "modA/Decl.kt",
        "package p\n\
         open class Base {\n\
             var protProp: Int = 0\n\
                 protected set\n\
             var intProp: Int = 0\n\
                 internal set\n\
         }\n\
         class Sub : Base() {\n\
             fun subWrite() { protProp = 1 }\n\
         }\n",
        vlie_salsa::Language::Kotlin,
    );
    let (sf_other, other_id) = db.add_file_at(
        "modB/Other.kt",
        "package p\n\
         fun otherWrite(b: Base) { b.protProp = 2 }\n",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let mut by_file = BTreeMap::new();
    by_file.insert(decl_id, SmolStr::new_static("modA"));
    by_file.insert(other_id, SmolStr::new_static("modB"));
    let mut deps = BTreeMap::new();
    deps.insert(
        SmolStr::new_static("modB"),
        vec![SmolStr::new_static("modA")],
    );
    let modules = ModuleAssignments::new(db.db_mut(), by_file, deps);
    db.db_mut().set_module_assignments(modules);

    let d = db.db();
    let base = resolve_class(d, "p", "Base");
    let sub = resolve_class(d, "p", "Sub");
    let prot_idx = member_index_named(d, base, "protProp");
    let int_idx = member_index_named(d, base, "intProp");
    let sub_write_idx = member_index_named(d, sub, "subWrite");

    let mut sub_ctx = context_for(d, sf_decl, 1, sub_write_idx);
    let sub_target = assign_target(&sub_ctx);
    sub_ctx.in_progress.path_resolutions.insert(
        sub_target,
        ResolvedName::Member {
            owner: base,
            member_index: prot_idx,
        },
    );
    check(&mut sub_ctx, sub_target, Write::Assign);
    assert!(sub_ctx.in_progress.diagnostics.is_empty());

    let mut other_ctx = context_for(d, sf_other, 0, 0);
    let other_target = assign_target(&other_ctx);
    other_ctx
        .in_progress
        .field_resolutions
        .insert(other_target, Some((base, prot_idx)));
    check(&mut other_ctx, other_target, Write::Assign);
    assert_eq!(other_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["protProp", "protected", "Base"]
    );

    other_ctx.in_progress.diagnostics.clear();
    other_ctx
        .in_progress
        .field_resolutions
        .insert(other_target, Some((base, int_idx)));
    check(&mut other_ctx, other_target, Write::Assign);
    assert_eq!(other_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["intProp", "internal", "Base"]
    );
}

#[test]
fn check_handles_top_level_facade_properties_and_extension_properties() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf_a, _) = db.add_file_at(
        "src/Props.kt",
        "package p\n\
         val topVal: Int = 1\n\
         var topPrivateSet: Int = 2\n\
             private set\n\
         var String.extPrivSet: Int\n\
             get() = 0\n\
             private set(v) {}\n\
         val String.extVal: Int get() = 1\n\
         fun sameFileWrite() { topPrivateSet = 3 }\n",
        vlie_salsa::Language::Kotlin,
    );
    let (sf_b, _) = db.add_file_at(
        "src/Caller.kt",
        "package p\n\
         fun otherFileWrite(s: String) { topPrivateSet = 4 }\n",
        vlie_salsa::Language::Kotlin,
    );
    db.seal_workspace();
    let d = db.db();
    let facade = source_facade(d, sf_a).expect("facade");
    let top_val_idx = member_index_named(d, facade, "topVal");
    let top_priv_idx = member_index_named(d, facade, "topPrivateSet");
    let ext_priv_idx = member_index_named(d, facade, "extPrivSet");
    let ext_val_idx = member_index_named(d, facade, "extVal");

    let mut same_ctx = context_for(d, sf_a, 4, 0);
    let same_target = assign_target(&same_ctx);
    same_ctx.in_progress.path_resolutions.insert(
        same_target,
        ResolvedName::Member {
            owner: facade,
            member_index: top_priv_idx,
        },
    );
    check(&mut same_ctx, same_target, Write::Assign);
    assert!(same_ctx.in_progress.diagnostics.is_empty());

    let mut other_ctx = context_for(d, sf_b, 0, 0);
    let other_target = assign_target(&other_ctx);
    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::Member {
            owner: facade,
            member_index: top_priv_idx,
        },
    );
    check(&mut other_ctx, other_target, Write::Assign);
    assert_eq!(other_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["topPrivateSet", "private", "Props.kt"]
    );

    other_ctx.in_progress.diagnostics.clear();
    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::Member {
            owner: facade,
            member_index: top_val_idx,
        },
    );
    check(&mut other_ctx, other_target, Write::Assign);
    assert_eq!(other_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );

    other_ctx.in_progress.diagnostics.clear();
    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::Extension {
            receiver: facade,
            member_index: ext_priv_idx,
        },
    );
    check(&mut other_ctx, other_target, Write::Assign);
    assert_eq!(other_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["extPrivSet", "private", "Props.kt"]
    );

    other_ctx.in_progress.diagnostics.clear();
    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::Extension {
            receiver: facade,
            member_index: ext_val_idx,
        },
    );
    check(&mut other_ctx, other_target, Write::Assign);
    assert_eq!(other_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
}

#[test]
fn check_reports_unresolved_reference_when_setter_requires_newer_since_kotlin() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    set_kotlin_versions(&mut db, KotlinVersion::V2_0, None);
    let (sf, _) = db.add_kotlin(
        "package p\n\
         class Api {\n\
             var gated: Int = 0\n\
                 @SinceKotlin(\"2.5\")\n\
                 set(v) {}\n\
             @SinceKotlin(\"2.5\")\n\
             var bothGated: Int = 0\n\
         }\n\
         fun caller(a: Api) { a.gated = 1 }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let api = resolve_class(d, "p", "Api");
    let gated_idx = member_index_named(d, api, "gated");
    let both_idx = member_index_named(d, api, "bothGated");
    let mut ctx = context_for(d, sf, 1, 0);
    let target = assign_target(&ctx);
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((api, gated_idx)));

    check(&mut ctx, target, Write::Undecided);
    assert!(ctx.in_progress.diagnostics.is_empty());

    check(&mut ctx, target, Write::Assign);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnresolvedReference
    );
    assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["gated"]);

    ctx.in_progress.diagnostics.clear();
    check(&mut ctx, target, Write::Update);
    assert_eq!(ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KUnresolvedReference
    );

    ctx.in_progress.diagnostics.clear();
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((api, both_idx)));
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());
    drop(ctx);

    set_kotlin_versions(&mut db, KotlinVersion::V2_5, None);
    let d = db.db();
    let api = resolve_class(d, "p", "Api");
    let gated_idx = member_index_named(d, api, "gated");
    let mut ctx25 = context_for(d, sf, 1, 0);
    let target25 = assign_target(&ctx25);
    ctx25
        .in_progress
        .field_resolutions
        .insert(target25, Some((api, gated_idx)));
    check(&mut ctx25, target25, Write::Assign);
    assert!(ctx25.in_progress.diagnostics.is_empty());
}

#[test]
fn check_prefers_field_resolution_over_path_resolution_and_ignores_non_member_or_invalid_targets() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package p\n\
         class Box {\n\
             val ro: Int = 1\n\
             var rw: Int = 2\n\
         }\n\
         fun caller(b: Box) { b.ro = 3 }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let box_tid = resolve_class(d, "p", "Box");
    let ro_idx = member_index_named(d, box_tid, "ro");
    let rw_idx = member_index_named(d, box_tid, "rw");
    let mut ctx = context_for(d, sf, 1, 0);
    let target = assign_target(&ctx);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .map(|(id, _)| id)
        .expect("param binding");

    // No resolution recorded at all -> no-op.
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Non-member path resolutions -> no-op.
    for non_member in [
        ResolvedName::Local(binding),
        ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 1,
        },
        ResolvedName::Type(box_tid),
        ResolvedName::Error,
    ] {
        ctx.in_progress.path_resolutions.insert(target, non_member);
        check(&mut ctx, target, Write::Assign);
        assert!(ctx.in_progress.diagnostics.is_empty());
    }

    // Invalid member index -> no-op without panic.
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((box_tid, 999)));
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());

    // field_resolutions overrides path_resolutions: rw in field_resolutions beats ro in path_resolutions.
    ctx.in_progress.path_resolutions.insert(
        target,
        ResolvedName::Member {
            owner: box_tid,
            member_index: ro_idx,
        },
    );
    ctx.in_progress
        .field_resolutions
        .insert(target, Some((box_tid, rw_idx)));
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());
}
