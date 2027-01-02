// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for [`receiver_call_candidates`], covering regular classes, own inaccessible
//! members (JDK-8255968), inaccessible inherited fallbacks, Kotlin API availability,
//! and local/anonymous class hierarchies.

use vlie_core::KotlinVersion;
use vlie_hir_queries::{anonymous_class_type_id, local_class_type_id, local_or_anon_methods};
use vlie_inference_candidate_mapping::receiver_call_candidates::receiver_call_candidates;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;

use super::{java_db_multi, set_kotlin_version, top_level_fn_context};
use crate::common::{
    add_java_lang_stubs, add_kotlin_stdlib_stubs, context_for, member_index_named,
    member_indices_named, resolve_class,
};

#[test]
fn receiver_call_candidates_collects_own_inaccessible_inherited_and_excludes_fields_and_hidden() {
    let (db, files) = java_db_multi(&["package p;\n\
         public class Base {\n\
             public void inherited() {}\n\
             public void shared(int a) {}\n\
         }\n\
         public class Sub extends Base {\n\
             public int dup;\n\
             public void dup() {}\n\
             private void secret() {}\n\
             public void shared(String s) {}\n\
             public void hiddenMe() {}\n\
         }\n\
         public class Caller {\n\
             void m() {}\n\
         }"]);
    let mut ctx = context_for(db.db(), files[0], 2, 0);
    let base_tid = resolve_class(db.db(), "p", "Base");
    let sub_tid = resolve_class(db.db(), "p", "Sub");

    // 1. Non-existent method -> empty.
    assert!(receiver_call_candidates(&ctx, sub_tid, "noSuchMethod").is_empty());

    // 2. Own method with same name as a field returns only the method, not the field.
    let dup_candidates = receiver_call_candidates(&ctx, sub_tid, "dup");
    assert_eq!(dup_candidates.len(), 1);
    let dup_method_idx = member_indices_named(db.db(), sub_tid, "dup")
        .into_iter()
        .find(|&idx| ctx.method_modifiers(sub_tid, idx).is_some())
        .expect("expected method dup");
    assert_eq!(
        dup_candidates,
        vec![ResolvedName::Member {
            owner: sub_tid,
            member_index: dup_method_idx,
        }]
    );

    // 3. Own private method is included for JLS 15.12.2.1 / JDK-8255968 diagnostics.
    let secret_idx = member_index_named(db.db(), sub_tid, "secret");
    let secret_candidates = receiver_call_candidates(&ctx, sub_tid, "secret");
    assert_eq!(
        secret_candidates,
        vec![ResolvedName::Member {
            owner: sub_tid,
            member_index: secret_idx,
        }]
    );

    // 4. Overloaded across Base and Sub includes both `Base.shared(int)` and `Sub.shared(String)`.
    let shared_candidates = receiver_call_candidates(&ctx, sub_tid, "shared");
    assert_eq!(shared_candidates.len(), 2);
    assert!(shared_candidates.contains(&ResolvedName::Member {
        owner: base_tid,
        member_index: member_index_named(db.db(), base_tid, "shared"),
    }));
    assert!(shared_candidates.contains(&ResolvedName::Member {
        owner: sub_tid,
        member_index: member_index_named(db.db(), sub_tid, "shared"),
    }));

    // 5. Inherited public method from Base is found on Sub.
    let inherited = receiver_call_candidates(&ctx, sub_tid, "inherited");
    assert_eq!(
        inherited,
        vec![ResolvedName::Member {
            owner: base_tid,
            member_index: member_index_named(db.db(), base_tid, "inherited"),
        }]
    );

    // 6. Hidden member is excluded even when declared directly on `owner`.
    let hidden_idx = member_index_named(db.db(), sub_tid, "hiddenMe");
    assert_eq!(receiver_call_candidates(&ctx, sub_tid, "hiddenMe").len(), 1);
    ctx.hidden_members.insert((sub_tid, hidden_idx));
    assert!(receiver_call_candidates(&ctx, sub_tid, "hiddenMe").is_empty());
}

#[test]
fn receiver_call_candidates_inaccessible_inherited_fallback_rules() {
    let (db, files) = java_db_multi(&[
        // Package a: Base declares package-private, protected, private, and mixed methods.
        "package a;\n\
         public class BaseA {\n\
             void pkgSame() {}\n\
             protected void protMethod() {}\n\
             private void privMethod() {}\n\
             protected void shadowedByOwn() {}\n\
         }\n\
         public class ChildSamePkg extends BaseA {\n\
             public void shadowedByOwn() {}\n\
         }",
        // Package b: ChildOtherPkg extends BaseA from another package, so it does NOT inherit `pkgSame`.
        "package b;\n\
         import a.BaseA;\n\
         public class ChildOtherPkg extends BaseA {}",
        // Package c: Unrelated caller in a third package.
        "package c;\n\
         public class CallerC {\n\
             void m() {}\n\
         }",
    ]);
    let mut ctx = context_for(db.db(), files[2], 0, 0);
    let base_a = resolve_class(db.db(), "a", "BaseA");
    let child_same = resolve_class(db.db(), "a", "ChildSamePkg");
    let child_other = resolve_class(db.db(), "b", "ChildOtherPkg");

    // 1. Package-private `pkgSame` in BaseA IS inherited by `ChildSamePkg` (same package `a`),
    // even though `CallerC` (package `c`) cannot access it -> returned by fallback.
    let pkg_same_idx = member_index_named(db.db(), base_a, "pkgSame");
    assert_eq!(
        receiver_call_candidates(&ctx, child_same, "pkgSame"),
        vec![ResolvedName::Member {
            owner: base_a,
            member_index: pkg_same_idx,
        }]
    );

    // 2. Package-private `pkgSame` in BaseA is NOT inherited by `ChildOtherPkg` (package `b` != `a`) -> empty!
    assert!(receiver_call_candidates(&ctx, child_other, "pkgSame").is_empty());

    // 3. Protected `protMethod` in BaseA IS inherited by both children, inaccessible from `CallerC` -> returned!
    let prot_idx = member_index_named(db.db(), base_a, "protMethod");
    assert_eq!(
        receiver_call_candidates(&ctx, child_same, "protMethod"),
        vec![ResolvedName::Member {
            owner: base_a,
            member_index: prot_idx,
        }]
    );
    assert_eq!(
        receiver_call_candidates(&ctx, child_other, "protMethod"),
        vec![ResolvedName::Member {
            owner: base_a,
            member_index: prot_idx,
        }]
    );

    // 4. Private `privMethod` in BaseA is NEVER inherited -> empty!
    assert!(receiver_call_candidates(&ctx, child_same, "privMethod").is_empty());
    assert!(receiver_call_candidates(&ctx, child_other, "privMethod").is_empty());

    // 5. When an accessible method exists (`ChildSamePkg.shadowedByOwn`), fallback does NOT trigger.
    let own_shadow_idx = member_index_named(db.db(), child_same, "shadowedByOwn");
    assert_eq!(
        receiver_call_candidates(&ctx, child_same, "shadowedByOwn"),
        vec![ResolvedName::Member {
            owner: child_same,
            member_index: own_shadow_idx,
        }]
    );

    // 6. Hiding the inaccessible inherited method excludes it from the fallback as well.
    ctx.hidden_members.insert((base_a, prot_idx));
    assert!(receiver_call_candidates(&ctx, child_same, "protMethod").is_empty());
}

#[test]
fn receiver_call_candidates_skips_kotlin_api_unavailable_inaccessible_inherited_methods() {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    let (_base_sf, _) = db.add_kotlin(
        "package lib\n\
         open class KtBase {\n\
             @SinceKotlin(\"2.1\")\n\
             protected fun futureApi() {}\n\
             @Deprecated(\"gone\", level = DeprecationLevel.HIDDEN)\n\
             protected fun hiddenApi() {}\n\
             protected fun availableApi() {}\n\
         }\n\
         class KtSub : KtBase()\n",
    );
    let (caller_sf, _) = db.add_kotlin(
        "package app\n\
         fun caller() {}\n",
    );
    db.seal_workspace();
    set_kotlin_version(&mut db, KotlinVersion::V2_0);

    let ctx = top_level_fn_context(db.db(), caller_sf, 0);
    let kt_base = resolve_class(db.db(), "lib", "KtBase");
    let kt_sub = resolve_class(db.db(), "lib", "KtSub");

    // `@SinceKotlin("2.1")` is unavailable at Kotlin 2.0 -> skipped in `inaccessible_inherited_methods`.
    assert!(receiver_call_candidates(&ctx, kt_sub, "futureApi").is_empty());
    // `@Deprecated(level = HIDDEN)` is unavailable -> skipped.
    assert!(receiver_call_candidates(&ctx, kt_sub, "hiddenApi").is_empty());
    // Regular protected method IS inherited and returned as inaccessible fallback.
    let avail_idx = member_index_named(db.db(), kt_base, "availableApi");
    assert_eq!(
        receiver_call_candidates(&ctx, kt_sub, "availableApi"),
        vec![ResolvedName::Member {
            owner: kt_base,
            member_index: avail_idx,
        }]
    );
}

#[test]
fn receiver_call_candidates_handles_local_class_inheritance_private_overrides_and_overloads() {
    let (db, files) = java_db_multi(&["package p;\n\
         import java.util.ArrayList;\n\
         interface Left { void ping(); }\n\
         interface Right extends Left { void ping(); }\n\
         class Host {\n\
             void m() {\n\
                 class L1 {\n\
                     private void secret() {}\n\
                     void greet() {}\n\
                     void poly(String s) {}\n\
                 }\n\
                 class L2 extends L1 {\n\
                     private void ownSecret() {}\n\
                     void greet() {}\n\
                     void poly(int x) {}\n\
                 }\n\
                 class MyList extends ArrayList<String> {\n\
                     public boolean add(String e) { return true; }\n\
                 }\n\
                 class Diamond implements Left, Right {\n\
                     public void ping() {}\n\
                 }\n\
             }\n\
         }"]);
    let mut ctx = context_for(db.db(), files[0], 2, 0);
    let l1_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0).expect("L1");
    let l2_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 1).expect("L2");
    let my_list_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 2).expect("MyList");
    let diamond_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 3).expect("Diamond");
    let array_list_tid = resolve_class(db.db(), "java.util", "ArrayList");

    let local_idx = |tid, name: &str| {
        local_or_anon_methods(db.db(), tid)
            .expect("local methods")
            .into_iter()
            .find(|(_, m)| m.name.as_str() == name)
            .map(|(i, _)| i)
            .unwrap_or_else(|| panic!("expected local method {name}"))
    };

    // 1. L1 sees its own private `secret()` (`position == 0`), but L2 does NOT inherit L1's private `secret()`.
    assert_eq!(
        receiver_call_candidates(&ctx, l1_tid, "secret"),
        vec![ResolvedName::Member {
            owner: l1_tid,
            member_index: local_idx(l1_tid, "secret"),
        }]
    );
    assert!(receiver_call_candidates(&ctx, l2_tid, "secret").is_empty());

    // 2. L2 sees its own private `ownSecret()`.
    assert_eq!(
        receiver_call_candidates(&ctx, l2_tid, "ownSecret"),
        vec![ResolvedName::Member {
            owner: l2_tid,
            member_index: local_idx(l2_tid, "ownSecret"),
        }]
    );

    // 3. L2.greet() overrides L1.greet() -> only L2.greet() is returned.
    assert_eq!(
        receiver_call_candidates(&ctx, l2_tid, "greet"),
        vec![ResolvedName::Member {
            owner: l2_tid,
            member_index: local_idx(l2_tid, "greet"),
        }]
    );

    // 4. L2.poly(int) overloads (does NOT override) L1.poly(String) -> BOTH are returned, L2 first.
    assert_eq!(
        receiver_call_candidates(&ctx, l2_tid, "poly"),
        vec![
            ResolvedName::Member {
                owner: l2_tid,
                member_index: local_idx(l2_tid, "poly"),
            },
            ResolvedName::Member {
                owner: l1_tid,
                member_index: local_idx(l1_tid, "poly"),
            },
        ]
    );

    // 5. `MyList extends ArrayList<String>`: `MyList.add(String)` overrides `ArrayList.add(E)`
    // (erased as member of `MyList` -> `String`), while non-overridden `size()` comes from `ArrayList`.
    assert_eq!(
        receiver_call_candidates(&ctx, my_list_tid, "add"),
        vec![ResolvedName::Member {
            owner: my_list_tid,
            member_index: local_idx(my_list_tid, "add"),
        }]
    );
    let size_idx = member_index_named(db.db(), array_list_tid, "size");
    assert_eq!(
        receiver_call_candidates(&ctx, my_list_tid, "size"),
        vec![ResolvedName::Member {
            owner: array_list_tid,
            member_index: size_idx,
        }]
    );

    // 6. Hiding `ArrayList.size` removes `ArrayList.size` (leaving only interface fallback if not hidden),
    // and hiding `Collection.size` as well removes `size` from `MyList` completely (via `closure_methods`).
    let list_tid = resolve_class(db.db(), "java.util", "List");
    let coll_tid = resolve_class(db.db(), "java.util", "Collection");
    let coll_size_idx = member_index_named(db.db(), coll_tid, "size");
    ctx.hidden_members.insert((array_list_tid, size_idx));
    ctx.hidden_members.insert((coll_tid, coll_size_idx));
    let _ = list_tid;
    assert!(receiver_call_candidates(&ctx, my_list_tid, "size").is_empty());

    // 7. Diamond interface override on local class deduplicates to `Diamond.ping()`.
    assert_eq!(
        receiver_call_candidates(&ctx, diamond_tid, "ping"),
        vec![ResolvedName::Member {
            owner: diamond_tid,
            member_index: local_idx(diamond_tid, "ping"),
        }]
    );
}

#[test]
fn receiver_call_candidates_handles_anonymous_class_own_private_override_and_inherited() {
    let (db, files) = java_db_multi(&["package p;\n\
         class Base {\n\
             public void keep() {}\n\
             public void overrideMe(String s) {}\n\
         }\n\
         class Host {\n\
             void m() {\n\
                 Object o = new Base() {\n\
                     private void helper() {}\n\
                     public void overrideMe(String s) {}\n\
                     public void extra() {}\n\
                 };\n\
             }\n\
         }"]);
    let ctx = context_for(db.db(), files[0], 1, 0);
    let base_tid = resolve_class(db.db(), "p", "Base");
    let anon_tid = anonymous_class_type_id(db.db(), ctx.func, 0);

    let anon_idx = |name: &str| {
        local_or_anon_methods(db.db(), anon_tid)
            .expect("anon methods")
            .into_iter()
            .find(|(_, m)| m.name.as_str() == name)
            .map(|(i, _)| i)
            .unwrap_or_else(|| panic!("expected anon method {name}"))
    };

    // Own private method on anonymous class is found (`position == 0`).
    assert_eq!(
        receiver_call_candidates(&ctx, anon_tid, "helper"),
        vec![ResolvedName::Member {
            owner: anon_tid,
            member_index: anon_idx("helper"),
        }]
    );

    // Own public method on anonymous class is found.
    assert_eq!(
        receiver_call_candidates(&ctx, anon_tid, "extra"),
        vec![ResolvedName::Member {
            owner: anon_tid,
            member_index: anon_idx("extra"),
        }]
    );

    // Overridden method resolves solely to the anonymous class's own declaration.
    assert_eq!(
        receiver_call_candidates(&ctx, anon_tid, "overrideMe"),
        vec![ResolvedName::Member {
            owner: anon_tid,
            member_index: anon_idx("overrideMe"),
        }]
    );

    // Inherited non-overridden method comes from `Base`.
    assert_eq!(
        receiver_call_candidates(&ctx, anon_tid, "keep"),
        vec![ResolvedName::Member {
            owner: base_tid,
            member_index: member_index_named(db.db(), base_tid, "keep"),
        }]
    );
}
