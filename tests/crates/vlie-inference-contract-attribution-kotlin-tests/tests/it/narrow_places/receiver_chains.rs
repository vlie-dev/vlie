// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `receiver_chain_stability` on direct `this` receivers,
//! open/override finality, class delegation, and cross-module visibility.

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_inference_contract_attribution_kotlin::narrow_places::{
    ChainStability, receiver_chain_stability,
};
use vlie_salsa::{Compilation, CompilationId, Db, FileCompilations, KotlincOptions};
use vlie_type_model::{InferTy, Nullability};

use super::{
    StubWalk, class_method_context, class_ty, find_all_paths, find_path, find_this, kotlin_fixture,
    kotlin_two_module_fixture, top_level_fn_context,
};
use crate::common::{member_index_named, resolve_class};

pub(super) fn assert_unstable(actual: &ChainStability, expected_code: &str, expected_prop: &str) {
    match actual {
        ChainStability::Unstable {
            kind,
            property_name,
        } => {
            assert_eq!(kind.code(), expected_code);
            assert_eq!(property_name.as_str(), expected_prop);
        }
        other => panic!(
            "expected ChainStability::Unstable({expected_code}, `{expected_prop}`), got {other:?}"
        ),
    }
}

#[test]
fn this_receiver_classifies_final_var_custom_getter_delegated_and_enum_members() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         class Delegate { operator fun getValue(t: Any?, p: Any?): Any? = null }\n\
         class Host {\n\
             val stableVal: Any? = null\n\
             var mutVar: Any? = null\n\
             val customGet: Any?\n\
                 get() = null\n\
             val delegatedVal: Any? by Delegate()\n\
             fun check() {\n\
                 val a = this.stableVal\n\
                 val b = this.mutVar\n\
                 val c = this.customGet\n\
                 val d = this.delegatedVal\n\
             }\n\
         }\n\
         enum class Color {\n\
             RED;\n\
             fun readSelf() {\n\
                 val e = this.RED\n\
             }\n\
         }\n",
    );
    let mut ctx = class_method_context(db.db(), sf, "demo", "Host", "check");
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let host_ty = class_ty(db.db(), "demo", "Host", Nullability::NotNull);

    let stable_idx = member_index_named(db.db(), host_tid, "stableVal");
    let mut_idx = member_index_named(db.db(), host_tid, "mutVar");
    let custom_idx = member_index_named(db.db(), host_tid, "customGet");
    let delegated_idx = member_index_named(db.db(), host_tid, "delegatedVal");

    let this_expr = find_this(&ctx, None);
    ctx.in_progress
        .record_expr(this_expr, InferTy::Resolved(host_ty));

    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx,
            this_expr,
            host_tid,
            stable_idx,
            &SmolStr::new("stableVal"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            this_expr,
            host_tid,
            mut_idx,
            &SmolStr::new("mutVar"),
        ),
        "K17001",
        "mutVar",
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            this_expr,
            host_tid,
            custom_idx,
            &SmolStr::new("customGet"),
        ),
        "K17002",
        "customGet",
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            this_expr,
            host_tid,
            delegated_idx,
            &SmolStr::new("delegatedVal"),
        ),
        "K17003",
        "delegatedVal",
    );

    // Enum constants are always stable Kotlin properties.
    let mut enum_ctx = class_method_context(db.db(), sf, "demo", "Color", "readSelf");
    let color_tid = resolve_class(db.db(), "demo", "Color");
    let color_ty = class_ty(db.db(), "demo", "Color", Nullability::NotNull);
    let red_idx = member_index_named(db.db(), color_tid, "RED");
    let enum_this = find_this(&enum_ctx, None);
    enum_ctx
        .in_progress
        .record_expr(enum_this, InferTy::Resolved(color_ty));
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &enum_ctx,
            enum_this,
            color_tid,
            red_idx,
            &SmolStr::new("RED"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
}

#[test]
fn open_abstract_interface_and_override_properties_depend_on_receiver_finality() {
    let (db, sf) = kotlin_fixture(
        "package demo\n\
         interface Iface { val ifaceVal: Any? }\n\
         abstract class AbsBase : Iface {\n\
             abstract val absVal: Any?\n\
             open val openVal: Any? = null\n\
             override val ifaceVal: Any? = null\n\
         }\n\
         open class OpenSub : AbsBase() {\n\
             override val absVal: Any? = null\n\
             final override val ifaceVal: Any? = null\n\
             fun checkOpen() {\n\
                 val a = this.absVal\n\
                 val b = this.openVal\n\
                 val c = this.ifaceVal\n\
             }\n\
         }\n\
         class FinalSub : OpenSub() {\n\
             fun checkFinal() {\n\
                 val a = this.absVal\n\
                 val b = this.openVal\n\
                 val c = this.ifaceVal\n\
             }\n\
         }\n",
    );
    let abs_tid = resolve_class(db.db(), "demo", "AbsBase");
    let open_tid = resolve_class(db.db(), "demo", "OpenSub");
    let open_ty = class_ty(db.db(), "demo", "OpenSub", Nullability::NotNull);
    let final_ty = class_ty(db.db(), "demo", "FinalSub", Nullability::NotNull);

    let open_val_idx = member_index_named(db.db(), abs_tid, "openVal");
    let open_override_idx = member_index_named(db.db(), open_tid, "absVal");
    let final_override_idx = member_index_named(db.db(), open_tid, "ifaceVal");

    // On `OpenSub`, non-final `override val` and inherited `open val` report K17004,
    // while `final override val` is stable.
    let mut open_ctx = class_method_context(db.db(), sf, "demo", "OpenSub", "checkOpen");
    let open_this = find_this(&open_ctx, None);
    open_ctx
        .in_progress
        .record_expr(open_this, InferTy::Resolved(open_ty));

    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &open_ctx,
            open_this,
            open_tid,
            open_override_idx,
            &SmolStr::new("absVal"),
        ),
        "K17004",
        "absVal",
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &open_ctx,
            open_this,
            abs_tid,
            open_val_idx,
            &SmolStr::new("openVal"),
        ),
        "K17004",
        "openVal",
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &open_ctx,
            open_this,
            open_tid,
            final_override_idx,
            &SmolStr::new("ifaceVal"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );

    // On `FinalSub`, the receiver has a final class type so even inherited `open val` is stable.
    let mut final_ctx = class_method_context(db.db(), sf, "demo", "FinalSub", "checkFinal");
    let final_this = find_this(&final_ctx, None);
    final_ctx
        .in_progress
        .record_expr(final_this, InferTy::Resolved(final_ty));

    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &final_ctx,
            final_this,
            open_tid,
            open_override_idx,
            &SmolStr::new("absVal"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &final_ctx,
            final_this,
            abs_tid,
            open_val_idx,
            &SmolStr::new("openVal"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
}

#[test]
fn class_delegation_property_respects_kotlin_2_3_feature_gate() {
    let source = "package demo\n\
         interface Source { val item: Any? }\n\
         class Proxy(src: Source) : Source by src {\n\
             fun check() {\n\
                 val x = this.item\n\
             }\n\
         }\n";

    let set_lang_version = |db: &mut vlie_salsa::TestDb, version: &str| {
        let all_files: Vec<_> = db
            .db()
            .workspace()
            .expect("workspace sealed")
            .files(db.db())
            .iter()
            .copied()
            .collect();
        let comp_id = CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let mut by_file = BTreeMap::new();
        for fid in all_files {
            by_file.insert(fid, comp_id.clone());
        }
        let options = KotlincOptions::parse(&["-language-version".into(), version.into()]);
        let compilations = BTreeMap::from([(
            comp_id,
            Compilation {
                kotlinc: Some(Arc::new(options)),
                ..Compilation::default()
            },
        )]);
        let table = FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(table);
    };

    // Kotlin 2.3 enables `UnstableSmartcastOnDelegatedProperties` -> K17003.
    let (mut db23, sf23) = kotlin_fixture(source);
    set_lang_version(&mut db23, "2.3");
    let mut ctx23 = class_method_context(db23.db(), sf23, "demo", "Proxy", "check");
    let source_tid23 = resolve_class(db23.db(), "demo", "Source");
    let proxy_ty23 = class_ty(db23.db(), "demo", "Proxy", Nullability::NotNull);
    let item_idx23 = member_index_named(db23.db(), source_tid23, "item");
    let this23 = find_this(&ctx23, None);
    ctx23
        .in_progress
        .record_expr(this23, InferTy::Resolved(proxy_ty23));
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx23,
            this23,
            source_tid23,
            item_idx23,
            &SmolStr::new("item"),
        ),
        "K17003",
        "item",
    );

    // Kotlin 2.2 keeps the legacy behavior: final `Proxy` makes interface `val` stable.
    let (mut db22, sf22) = kotlin_fixture(source);
    set_lang_version(&mut db22, "2.2");
    let mut ctx22 = class_method_context(db22.db(), sf22, "demo", "Proxy", "check");
    let source_tid22 = resolve_class(db22.db(), "demo", "Source");
    let proxy_ty22 = class_ty(db22.db(), "demo", "Proxy", Nullability::NotNull);
    let item_idx22 = member_index_named(db22.db(), source_tid22, "item");
    let this22 = find_this(&ctx22, None);
    ctx22
        .in_progress
        .record_expr(this22, InferTy::Resolved(proxy_ty22));
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &ctx22,
            this22,
            source_tid22,
            item_idx22,
            &SmolStr::new("item"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
}

#[test]
fn cross_module_properties_report_k17007_unless_friend_and_respect_precedence() {
    let lib_src = "package lib\n\
         open class LibOpen {\n\
             open val openProp: Any? = null\n\
             val finalProp: Any? = null\n\
             var mutProp: Any? = null\n\
             val customProp: Any?\n\
                 get() = null\n\
         }\n\
         class LibFinal : LibOpen()\n";
    let app_src = "package app\n\
         import lib.LibFinal\n\
         import lib.LibOpen\n\
         fun inspect(o: LibOpen, f: LibFinal) {\n\
             val a = o.finalProp\n\
             val b = o.mutProp\n\
             val c = o.customProp\n\
             val d = o.openProp\n\
             val e = f.openProp\n\
         }\n";

    // Non-friend compilation: cross-module `val` reports K17007, while var/custom/open win first.
    let (db_non_friend, _lib_sf, app_sf) = kotlin_two_module_fixture(lib_src, app_src, false);
    let mut ctx = top_level_fn_context(db_non_friend.db(), app_sf, "inspect");
    let lib_open_tid = resolve_class(db_non_friend.db(), "lib", "LibOpen");
    let lib_open_ty = class_ty(db_non_friend.db(), "lib", "LibOpen", Nullability::NotNull);
    let lib_final_ty = class_ty(db_non_friend.db(), "lib", "LibFinal", Nullability::NotNull);

    let o_paths = find_all_paths(&ctx, "o");
    let f_path = find_path(&ctx, "f");
    for &p in &o_paths {
        ctx.in_progress
            .record_expr(p, InferTy::Resolved(lib_open_ty));
    }
    ctx.in_progress
        .record_expr(f_path, InferTy::Resolved(lib_final_ty));

    let final_idx = member_index_named(db_non_friend.db(), lib_open_tid, "finalProp");
    let mut_idx = member_index_named(db_non_friend.db(), lib_open_tid, "mutProp");
    let custom_idx = member_index_named(db_non_friend.db(), lib_open_tid, "customProp");
    let open_idx = member_index_named(db_non_friend.db(), lib_open_tid, "openProp");

    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            o_paths[0],
            lib_open_tid,
            final_idx,
            &SmolStr::new("finalProp"),
        ),
        "K17007",
        "finalProp",
    );
    // `var` (K17001), custom getter (K17002), and `open` (K17004) take precedence over K17007.
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            o_paths[1],
            lib_open_tid,
            mut_idx,
            &SmolStr::new("mutProp"),
        ),
        "K17001",
        "mutProp",
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            o_paths[2],
            lib_open_tid,
            custom_idx,
            &SmolStr::new("customProp"),
        ),
        "K17002",
        "customProp",
    );
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            o_paths[3],
            lib_open_tid,
            open_idx,
            &SmolStr::new("openProp"),
        ),
        "K17004",
        "openProp",
    );
    // On `LibFinal`, `openProp` is final on the receiver, so cross-module K17007 surfaces.
    assert_unstable(
        &receiver_chain_stability::<StubWalk>(
            &ctx,
            f_path,
            lib_open_tid,
            open_idx,
            &SmolStr::new("openProp"),
        ),
        "K17007",
        "openProp",
    );

    // Friend compilation: `lib` is a friend of `app`, so final properties become stable.
    let (db_friend, _lib_sf2, app_sf2) = kotlin_two_module_fixture(lib_src, app_src, true);
    let mut friend_ctx = top_level_fn_context(db_friend.db(), app_sf2, "inspect");
    let lib_open_tid2 = resolve_class(db_friend.db(), "lib", "LibOpen");
    let lib_open_ty2 = class_ty(db_friend.db(), "lib", "LibOpen", Nullability::NotNull);
    let lib_final_ty2 = class_ty(db_friend.db(), "lib", "LibFinal", Nullability::NotNull);
    let o_path2 = find_all_paths(&friend_ctx, "o")[0];
    let f_path2 = find_path(&friend_ctx, "f");
    friend_ctx
        .in_progress
        .record_expr(o_path2, InferTy::Resolved(lib_open_ty2));
    friend_ctx
        .in_progress
        .record_expr(f_path2, InferTy::Resolved(lib_final_ty2));

    let final_idx2 = member_index_named(db_friend.db(), lib_open_tid2, "finalProp");
    let open_idx2 = member_index_named(db_friend.db(), lib_open_tid2, "openProp");
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &friend_ctx,
            o_path2,
            lib_open_tid2,
            final_idx2,
            &SmolStr::new("finalProp"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
    assert_eq!(
        receiver_chain_stability::<StubWalk>(
            &friend_ctx,
            f_path2,
            lib_open_tid2,
            open_idx2,
            &SmolStr::new("openProp"),
        ),
        ChainStability::Stable {
            is_kotlin_property: true,
        }
    );
}
