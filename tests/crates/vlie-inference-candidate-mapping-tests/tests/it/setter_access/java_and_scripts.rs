// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `setter_access::check` on Java synthetic properties and
//! Kotlin script properties.

use vlie_core::{KotlinCompilerVersion, KotlinVersion};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::FunctionLoc;
use vlie_inference_candidate_mapping::setter_access::{Write, check};
use vlie_inference_candidate_preparation::java_property_lookup::find as find_java_property;
use vlie_inference_receiver_lookup::java_accessor_shapes::Getters;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Language, TestDb};
use vlie_type_model::{Nullability, TypeArg};

use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named,
    resolve_class,
};

use super::{assign_target, context_for_loc, set_kotlin_versions};

#[test]
fn check_java_property_without_setter_reports_val_reassignment_when_hierarchy_resolved() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class ReadOnlyBean {\n\
             public String getTitle() { return \"\"; }\n\
         }\n\
         public class UnresolvedBean extends MissingParent {\n\
             public String getTitle() { return \"\"; }\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun caller(b: ReadOnlyBean) { b.title = \"x\" }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let ro_bean = resolve_class(d, "p", "ReadOnlyBean");
    let unres_bean = resolve_class(d, "p", "UnresolvedBean");
    let ro_ty = applied_ty(d, ro_bean, &[], Nullability::NotNull);
    let unres_ty = applied_ty(d, unres_bean, &[], Nullability::NotNull);

    let mut ctx = context_for(d, sf, 0, 0);
    let target = assign_target(&ctx);

    for write in [Write::Assign, Write::Update] {
        ctx.in_progress.diagnostics.clear();
        let prop = find_java_property(&ctx, target, ro_ty, "title", Getters::Any)
            .expect("ReadOnlyBean.title");
        ctx.java_properties.insert(target, prop);
        check(&mut ctx, target, write);
        assert!(!ctx.java_properties.contains_key(&target));
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KValReassignment
        );
        assert_eq!(ctx.in_progress.diagnostics[0].args.as_ref(), &["title"]);
    }

    // Undecided compound assignment must not emit KValReassignment (consistent with Kotlin val).
    ctx.in_progress.diagnostics.clear();
    let prop_u =
        find_java_property(&ctx, target, ro_ty, "title", Getters::Any).expect("ReadOnlyBean.title");
    ctx.java_properties.insert(target, prop_u);
    check(&mut ctx, target, Write::Undecided);
    assert!(!ctx.java_properties.contains_key(&target));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Unresolved supertype may declare setter -> KValReassignment suppressed.
    ctx.in_progress.diagnostics.clear();
    let unres_prop = find_java_property(&ctx, target, unres_ty, "title", Getters::Any)
        .expect("UnresolvedBean.title");
    ctx.java_properties.insert(target, unres_prop);
    check(&mut ctx, target, Write::Assign);
    assert!(!ctx.java_properties.contains_key(&target));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn check_java_property_with_public_setter_records_call_or_update_resolutions() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package p;\n\
         public class MutableBean {\n\
             public String getName() { return \"\"; }\n\
             public void setName(String n) {}\n\
             public boolean isOpen() { return false; }\n\
             public MutableBean setOpen(boolean b) { return this; }\n\
         }\n\
         public class GenericBox<T> {\n\
             public T getValue() { return null; }\n\
             public void setValue(T v) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         fun caller(b: MutableBean) { b.name = \"a\" }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let bean = resolve_class(d, "p", "MutableBean");
    let gbox = resolve_class(d, "p", "GenericBox");
    let set_name_idx = member_index_named(d, bean, "setName");
    let set_open_idx = member_index_named(d, bean, "setOpen");
    let set_val_idx = member_index_named(d, gbox, "setValue");
    let bean_ty = applied_ty(d, bean, &[], Nullability::NotNull);
    let star_box_ty = applied_ty(d, gbox, &[TypeArg::Star], Nullability::NotNull);

    let mut ctx = context_for(d, sf, 0, 0);
    let target = assign_target(&ctx);

    // Assign -> call_resolutions.
    let prop = find_java_property(&ctx, target, bean_ty, "name", Getters::Accessible)
        .expect("MutableBean.name");
    ctx.java_properties.insert(target, prop);
    check(&mut ctx, target, Write::Assign);
    assert_eq!(
        ctx.in_progress.call_resolutions.get(target),
        Some(&Some((bean, set_name_idx)))
    );
    assert!(!ctx.update_setters.contains_key(&target));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Update -> update_setters (with isOpen/fluent setOpen).
    let open_prop = find_java_property(&ctx, target, bean_ty, "isOpen", Getters::Accessible)
        .expect("MutableBean.isOpen");
    ctx.java_properties.insert(target, open_prop);
    check(&mut ctx, target, Write::Update);
    assert_eq!(ctx.update_setters.get(&target), Some(&(bean, set_open_idx)));
    assert!(ctx.in_progress.diagnostics.is_empty());

    // Undecided -> update_setters (with GenericBox<*> star-projected receiver).
    ctx.update_setters.clear();
    let star_prop = find_java_property(&ctx, target, star_box_ty, "value", Getters::Accessible)
        .expect("GenericBox<*>.value");
    ctx.java_properties.insert(target, star_prop);
    check(&mut ctx, target, Write::Undecided);
    assert_eq!(ctx.update_setters.get(&target), Some(&(gbox, set_val_idx)));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn check_java_property_hidden_setter_reports_k04003_and_respects_hidden_getter_and_version() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_java(
        "package other;\n\
         public class GuardedBean {\n\
             public String getSecret() { return \"\"; }\n\
             void setSecret(String s) {}\n\
             private String getHiddenAll() { return \"\"; }\n\
             private void setHiddenAll(String s) {}\n\
         }\n",
    );
    let (sf, _) = db.add_kotlin(
        "package p\n\
         import other.GuardedBean\n\
         fun caller(b: GuardedBean) { b.secret = \"x\" }\n",
    );
    db.seal_workspace();
    let d = db.db();
    let bean = resolve_class(d, "other", "GuardedBean");
    let set_secret_idx = member_index_named(d, bean, "setSecret");
    let bean_ty = applied_ty(d, bean, &[], Nullability::NotNull);

    // 1. Default kotlinc (>= 2.0.10): Assign, Update, and Undecided all report KInvisibleSetter.
    let mut ctx = context_for(d, sf, 0, 0);
    let target = assign_target(&ctx);
    for write in [Write::Assign, Write::Update, Write::Undecided] {
        ctx.in_progress.diagnostics.clear();
        let prop = find_java_property(&ctx, target, bean_ty, "secret", Getters::Any)
            .expect("GuardedBean.secret");
        ctx.java_properties.insert(target, prop);
        check(&mut ctx, target, write);
        assert_eq!(ctx.in_progress.diagnostics.len(), 1);
        assert_eq!(
            ctx.in_progress.diagnostics[0].kind,
            DiagnosticKind::KInvisibleSetter
        );
        assert_eq!(
            ctx.in_progress.diagnostics[0].args.as_ref(),
            &["secret", "package-private", "GuardedBean"]
        );
    }
    assert_eq!(
        ctx.in_progress.call_resolutions.get(target),
        Some(&Some((bean, set_secret_idx)))
    );

    // 2. Both getter and setter hidden -> suppresses KInvisibleSetter (K04002 owns getter).
    ctx.in_progress.diagnostics.clear();
    let hidden_prop = find_java_property(&ctx, target, bean_ty, "hiddenAll", Getters::Any)
        .expect("GuardedBean.hiddenAll");
    ctx.java_properties.insert(target, hidden_prop);
    check(&mut ctx, target, Write::Assign);
    assert!(ctx.in_progress.diagnostics.is_empty());
    drop(ctx);

    // 3. kotlinc 2.0.0 (< 2.0.10): Update and Undecided do not report KInvisibleSetter, Assign still does.
    set_kotlin_versions(
        &mut db,
        KotlinVersion::V2_0,
        Some(KotlinCompilerVersion::new(2, 0, 0)),
    );
    let d = db.db();
    let bean = resolve_class(d, "other", "GuardedBean");
    let bean_ty = applied_ty(d, bean, &[], Nullability::NotNull);
    let mut old_ctx = context_for(d, sf, 0, 0);
    let old_target = assign_target(&old_ctx);

    let prop_u =
        find_java_property(&old_ctx, old_target, bean_ty, "secret", Getters::Any).expect("secret");
    old_ctx.java_properties.insert(old_target, prop_u);
    check(&mut old_ctx, old_target, Write::Update);
    assert!(old_ctx.in_progress.diagnostics.is_empty());

    let prop_d =
        find_java_property(&old_ctx, old_target, bean_ty, "secret", Getters::Any).expect("secret");
    old_ctx.java_properties.insert(old_target, prop_d);
    check(&mut old_ctx, old_target, Write::Undecided);
    assert!(old_ctx.in_progress.diagnostics.is_empty());

    let prop_a =
        find_java_property(&old_ctx, old_target, bean_ty, "secret", Getters::Any).expect("secret");
    old_ctx.java_properties.insert(old_target, prop_a);
    check(&mut old_ctx, old_target, Write::Assign);
    assert_eq!(old_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        old_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
}

#[test]
fn check_script_property_handles_val_var_lateinit_private_setter_and_invalid_index() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (kts, kts_id) = db.add_file_at(
        "scripts/Build.kts",
        "val scriptVal: Int = 1\n\
         var scriptVar: Int = 2\n\
         lateinit val scriptLate: String\n\
         var scriptPrivSet: Int = 3\n\
             private set\n\
         private var scriptBothPriv: Int = 4\n\
             private set\n\
         scriptPrivSet = 5\n",
        Language::KotlinScript,
    );
    let (other_kt, _) = db.add_file_at(
        "src/Other.kt",
        "package p\n\
         fun writeScript() { scriptPrivSet = 6 }\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let d = db.db();

    // 1. Inside same script file: private set is allowed, val reports KValReassignment (except Undecided), lateinit allowed.
    let script_loc = FunctionLoc::script(d, kts_id);
    let mut same_ctx = context_for_loc(d, kts, script_loc);
    let same_target = assign_target(&same_ctx);

    same_ctx.in_progress.path_resolutions.insert(
        same_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 3,
        },
    );
    check(&mut same_ctx, same_target, Write::Assign);
    assert!(same_ctx.in_progress.diagnostics.is_empty());

    same_ctx.in_progress.path_resolutions.insert(
        same_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 0,
        },
    );
    check(&mut same_ctx, same_target, Write::Undecided);
    assert!(same_ctx.in_progress.diagnostics.is_empty());
    check(&mut same_ctx, same_target, Write::Assign);
    assert_eq!(same_ctx.in_progress.diagnostics.len(), 1);
    assert_eq!(
        same_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KValReassignment
    );
    assert_eq!(
        same_ctx.in_progress.diagnostics[0].args.as_ref(),
        &["scriptVal"]
    );

    same_ctx.in_progress.diagnostics.clear();
    same_ctx.in_progress.path_resolutions.insert(
        same_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 1,
        },
    );
    check(&mut same_ctx, same_target, Write::Assign);
    assert!(same_ctx.in_progress.diagnostics.is_empty());

    same_ctx.in_progress.path_resolutions.insert(
        same_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 2,
        },
    );
    check(&mut same_ctx, same_target, Write::Assign);
    assert!(same_ctx.in_progress.diagnostics.is_empty());

    // 2. From another file: private set reports KInvisibleSetter with script basename; private var + private set suppressed; out-of-bounds index safe.
    let mut other_ctx = context_for(d, other_kt, 0, 0);
    let other_target = assign_target(&other_ctx);
    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 3,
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
        &["scriptPrivSet", "private", "Build.kts"]
    );

    other_ctx.in_progress.diagnostics.clear();
    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 4,
        },
    );
    check(&mut other_ctx, other_target, Write::Assign);
    assert!(other_ctx.in_progress.diagnostics.is_empty());

    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 999,
        },
    );
    check(&mut other_ctx, other_target, Write::Assign);
    assert!(other_ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn check_script_property_enforces_since_kotlin_setter_availability_and_kotlinc_version() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    set_kotlin_versions(
        &mut db,
        KotlinVersion::V2_0,
        Some(KotlinCompilerVersion::new(2, 0, 0)),
    );
    let (kts, kts_id) = db.add_file_at(
        "scripts/Gated.kts",
        "var privSet: Int = 0\n\
             private set\n\
         var gated: Int = 0\n\
             @SinceKotlin(\"2.5\")\n\
             set(v) {}\n\
         gated = 1\n",
        Language::KotlinScript,
    );
    let (other_kt, _) = db.add_file_at(
        "src/Other.kt",
        "package p\n\
         fun writeScript() { privSet = 2 }\n",
        Language::Kotlin,
    );
    db.seal_workspace();
    let d = db.db();

    let script_loc = FunctionLoc::script(d, kts_id);
    let mut ctx = context_for_loc(d, kts, script_loc);
    let target = assign_target(&ctx);
    ctx.in_progress.path_resolutions.insert(
        target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: 1,
        },
    );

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

    // At kotlinc 2.0.0 (< 2.0.10): cross-file Update on script private set does not report KInvisibleSetter.
    let mut other_ctx = context_for(d, other_kt, 0, 0);
    let items = &other_ctx.declarations(kts).items;
    let priv_idx = items
        .iter()
        .position(
            |it| matches!(it, vlie_item_tree::Item::Property(p) if p.name.as_str() == "privSet"),
        )
        .unwrap_or_else(|| panic!("expected privSet in {items:?}"));
    let other_target = assign_target(&other_ctx);
    other_ctx.in_progress.path_resolutions.insert(
        other_target,
        ResolvedName::ScriptProperty {
            file: kts_id,
            item_index: priv_idx as u32,
        },
    );
    check(&mut other_ctx, other_target, Write::Update);
    assert!(other_ctx.in_progress.diagnostics.is_empty());
    check(&mut other_ctx, other_target, Write::Assign);
    assert_eq!(
        other_ctx.in_progress.diagnostics.len(),
        1,
        "privSet item = {:?}",
        items[priv_idx]
    );
    assert_eq!(
        other_ctx.in_progress.diagnostics[0].kind,
        DiagnosticKind::KInvisibleSetter
    );
}
