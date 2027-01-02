// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::kotlin_call_priority`.

use std::cell::Cell;

use smallvec::smallvec;
use vlie_hir_queries::{anonymous_class_type_id, local_class_type_id};
use vlie_inference_candidate_mapping::kotlin_call_priority::{
    by_priority, has_lambda_return_resolution, has_low_priority,
};
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_item_tree::{Name, PackageName};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;

use crate::common::{add_kotlin_stdlib_stubs, context_for, member_index_named, resolve_class};

#[test]
fn has_low_priority_detects_top_level_and_member_and_extension_annotations() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         import kotlin.internal.LowPriorityInOverloadResolution as LowPrio\n\
         @kotlin.internal.LowPriorityInOverloadResolution\n\
         fun lowTopLevel() {}\n\
         @LowPrio\n\
         fun String.lowExt() {}\n\
         fun normalTopLevel() {}\n\
         class Host {\n\
             @kotlin.internal.LowPriorityInOverloadResolution\n\
             fun lowMember() {}\n\
             fun normalMember() {}\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 2, 0);
    let host_tid = resolve_class(db.db(), "demo", "Host");

    let low_top = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 0,
    };
    let low_ext = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    };
    let normal_top = ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    };
    let low_member = ResolvedName::Member {
        owner: host_tid,
        member_index: member_index_named(db.db(), host_tid, "lowMember"),
    };
    let normal_member = ResolvedName::Member {
        owner: host_tid,
        member_index: member_index_named(db.db(), host_tid, "normalMember"),
    };

    assert!(has_low_priority(&ctx, &low_top));
    assert!(has_low_priority(&ctx, &low_ext));
    assert!(!has_low_priority(&ctx, &normal_top));
    assert!(has_low_priority(&ctx, &low_member));
    assert!(!has_low_priority(&ctx, &normal_member));
}

#[test]
fn has_low_priority_handles_local_class_method_constructor_property_and_anonymous_object() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, _) = db.add_kotlin(
        "package demo\n\
         fun host() {\n\
             class Local {\n\
                 @kotlin.internal.LowPriorityInOverloadResolution\n\
                 constructor(x: Int)\n\
                 @kotlin.internal.LowPriorityInOverloadResolution\n\
                 fun lowLocal() {}\n\
                 fun normalLocal() {}\n\
                 @kotlin.internal.LowPriorityInOverloadResolution\n\
                 val prop: Int = 1\n\
             }\n\
             val obj = object {\n\
                 @kotlin.internal.LowPriorityInOverloadResolution\n\
                 fun lowAnon() {}\n\
                 fun normalAnon() {}\n\
             }\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 0, 0);
    let local_tid = local_class_type_id(db.db(), &ctx.bwsm.body, ctx.func, 0)
        .expect("expected local class TypeId");
    let anon_tid = anonymous_class_type_id(db.db(), ctx.func, 0);
    let local_members = vlie_hir_queries::local_or_anon_members(db.db(), local_tid)
        .expect("expected local members");
    let anon_members =
        vlie_hir_queries::local_or_anon_members(db.db(), anon_tid).expect("expected anon members");

    let ctor_idx = local_members
        .iter()
        .position(|m| matches!(m, vlie_item_tree::MemberItem::Constructor(_)))
        .expect("expected constructor") as u32;
    let low_local_idx = local_members
        .iter()
        .position(
            |m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "lowLocal"),
        )
        .expect("expected lowLocal") as u32;
    let normal_local_idx = local_members
        .iter()
        .position(|m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "normalLocal"))
        .expect("expected normalLocal") as u32;
    let prop_idx = local_members
        .iter()
        .position(|m| matches!(m, vlie_item_tree::MemberItem::Property(_)))
        .expect("expected prop") as u32;

    let low_anon_idx = anon_members
        .iter()
        .position(
            |m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "lowAnon"),
        )
        .expect("expected lowAnon") as u32;
    let normal_anon_idx = anon_members
        .iter()
        .position(|m| matches!(m, vlie_item_tree::MemberItem::Method(f) if f.name.as_str() == "normalAnon"))
        .expect("expected normalAnon") as u32;

    assert!(has_low_priority(
        &ctx,
        &ResolvedName::Member {
            owner: local_tid,
            member_index: ctor_idx,
        }
    ));
    assert!(has_low_priority(
        &ctx,
        &ResolvedName::Member {
            owner: local_tid,
            member_index: low_local_idx,
        }
    ));
    assert!(!has_low_priority(
        &ctx,
        &ResolvedName::Member {
            owner: local_tid,
            member_index: normal_local_idx,
        }
    ));
    // Non-method/non-constructor member of local class returns false.
    assert!(!has_low_priority(
        &ctx,
        &ResolvedName::Member {
            owner: local_tid,
            member_index: prop_idx,
        }
    ));

    assert!(has_low_priority(
        &ctx,
        &ResolvedName::Member {
            owner: anon_tid,
            member_index: low_anon_idx,
        }
    ));
    assert!(!has_low_priority(
        &ctx,
        &ResolvedName::Member {
            owner: anon_tid,
            member_index: normal_anon_idx,
        }
    ));
}

#[test]
fn has_lambda_return_resolution_checks_overload_resolution_by_lambda_return_type() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         @OverloadResolutionByLambdaReturnType\n\
         fun selectByReturn(f: () -> Int) {}\n\
         @kotlin.OverloadResolutionByLambdaReturnType\n\
         fun selectQualified(f: () -> String) {}\n\
         @kotlin.internal.LowPriorityInOverloadResolution\n\
         fun onlyLowPriority(f: () -> Int) {}\n\
         class Host {\n\
             @OverloadResolutionByLambdaReturnType\n\
             fun memberByReturn(f: () -> Int) {}\n\
             fun plainMember(f: () -> Int) {}\n\
         }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 0, 0);
    let host_tid = resolve_class(db.db(), "demo", "Host");

    assert!(has_lambda_return_resolution(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 0,
        }
    ));
    assert!(has_lambda_return_resolution(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 1,
        }
    ));
    assert!(!has_lambda_return_resolution(
        &ctx,
        &ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        }
    ));
    assert!(has_lambda_return_resolution(
        &ctx,
        &ResolvedName::Member {
            owner: host_tid,
            member_index: member_index_named(db.db(), host_tid, "memberByReturn"),
        }
    ));
    assert!(!has_lambda_return_resolution(
        &ctx,
        &ResolvedName::Member {
            owner: host_tid,
            member_index: member_index_named(db.db(), host_tid, "plainMember"),
        }
    ));
}

#[test]
fn non_member_names_and_out_of_range_member_index_return_false() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         class Host { fun m() {} }\n\
         fun host(x: Int) { val y = x }\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let host_tid = resolve_class(db.db(), "demo", "Host");
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .next()
        .map(|(id, _)| id)
        .expect("expected binding");

    let non_members = [
        ResolvedName::Error,
        ResolvedName::Local(binding),
        ResolvedName::Captured {
            owner: ctx.func,
            binding,
        },
        ResolvedName::Type(host_tid),
        ResolvedName::Package(PackageName(Box::new([Name::new("demo")]))),
        ResolvedName::ScriptProperty {
            file: file_id,
            item_index: 0,
        },
        ResolvedName::Member {
            owner: host_tid,
            member_index: 999,
        },
    ];

    for name in &non_members {
        assert!(!has_low_priority(&ctx, name));
        assert!(!has_lambda_return_resolution(&ctx, name));
    }
}

#[test]
fn by_priority_passes_over_low_priority_layer_for_outer_normal_layer() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         @kotlin.internal.LowPriorityInOverloadResolution\n\
         fun foo() {}\n\
         fun bar() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let low = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 0,
    });
    let normal = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    });

    let layers: [smallvec::SmallVec<[Reached<'_>; 1]>; 2] =
        [smallvec![low.clone()], smallvec![normal.clone()]];
    let calls = Cell::new(0usize);

    let chosen = by_priority(&ctx, &|_| true, &|pred| {
        calls.set(calls.get() + 1);
        for layer in &layers {
            let matched: smallvec::SmallVec<[Reached<'_>; 1]> =
                layer.iter().filter(|n| pred(n)).cloned().collect();
            if !matched.is_empty() {
                return matched;
            }
        }
        smallvec![]
    });

    assert_eq!(calls.get(), 1);
    assert_eq!(chosen.as_slice(), &[normal]);
}

#[test]
fn by_priority_falls_back_to_low_priority_only_when_no_normal_candidate_exists() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         @kotlin.internal.LowPriorityInOverloadResolution\n\
         fun foo() {}\n\
         fun host() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let low = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 0,
    });

    // When only a low-priority declaration matches `accepts`, `by_priority` retries and returns it.
    let calls = Cell::new(0usize);
    let chosen = by_priority(&ctx, &|_| true, &|pred| {
        calls.set(calls.get() + 1);
        if pred(&low) {
            smallvec![low.clone()]
        } else {
            smallvec![]
        }
    });
    assert_eq!(calls.get(), 2);
    assert_eq!(chosen.as_slice(), std::slice::from_ref(&low));

    // When `accepts` rejects the low-priority candidate, `passed_over` stays false -> no retry.
    let rejected_calls = Cell::new(0usize);
    let none = by_priority(&ctx, &|_| false, &|pred| {
        rejected_calls.set(rejected_calls.get() + 1);
        if pred(&low) {
            smallvec![low.clone()]
        } else {
            smallvec![]
        }
    });
    assert_eq!(rejected_calls.get(), 1);
    assert!(none.is_empty());
}

#[test]
fn by_priority_filters_low_priority_out_of_mixed_layer_and_handles_empty_search() {
    let mut db = TestDb::new();
    add_kotlin_stdlib_stubs(&mut db);
    let (sf, file_id) = db.add_kotlin(
        "package demo\n\
         @kotlin.internal.LowPriorityInOverloadResolution\n\
         fun foo() {}\n\
         fun bar() {}\n",
    );
    db.seal_workspace();

    let ctx = context_for(db.db(), sf, 1, 0);
    let low = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 0,
    });
    let normal = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 1,
    });

    // Mixed layer keeps only normal candidate in one search pass.
    let mixed = [low, normal.clone()];
    let calls = Cell::new(0usize);
    let chosen = by_priority(&ctx, &|_| true, &|pred| {
        calls.set(calls.get() + 1);
        mixed.iter().filter(|n| pred(n)).cloned().collect()
    });
    assert_eq!(calls.get(), 1);
    assert_eq!(chosen.as_slice(), &[normal]);

    // Empty search never triggers a fallback pass.
    let empty_calls = Cell::new(0usize);
    let empty = by_priority(&ctx, &|_| true, &|_| {
        empty_calls.set(empty_calls.get() + 1);
        smallvec![]
    });
    assert_eq!(empty_calls.get(), 1);
    assert!(empty.is_empty());
}
