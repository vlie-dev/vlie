// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_inference_candidate_mapping::extension_operator_cache_key`.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::FileId;
use vlie_hir_queries::{BindingId, FunctionLoc};
use vlie_inference_candidate_mapping::extension_operator_cache_key::extension_cache_key;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_lookup::operator_candidate_shapes::ExtensionCacheKey;
use vlie_item_tree::{Name, PackageName};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, TypeArg};

use crate::common::{
    add_kotlin_stdlib_stubs, applied_ty, context_for, member_index_named, prim_ty, resolve_class,
};

fn setup_basic_kotlin(db: &mut TestDb) -> (vlie_salsa::SourceFile, FileId) {
    add_kotlin_stdlib_stubs(db);
    let pair = db.add_kotlin(
        "package demo\n\
         class Box<T> {\n\
             operator fun Int.plus(other: T): T = other\n\
         }\n\
         class Holder {\n\
             operator fun Int.times(other: Int): Int = other\n\
         }\n\
         fun host(a: Int, b: String) {\n\
             val x = a\n\
             val y = b\n\
         }\n",
    );
    db.seal_workspace();
    pair
}

fn first_two_bindings<'db>(
    ctx: &vlie_inference_context::context::InferenceContext<'db>,
) -> (BindingId<'db>, BindingId<'db>) {
    let mut ids = ctx.bwsm.body.bindings.iter().map(|(id, _)| id);
    let first = ids.next().expect("expected first binding");
    let second = ids.next().expect("expected second binding");
    (first, second)
}

#[test]
fn local_binding_maps_to_local_key_and_ignores_dispatch() {
    let mut db = TestDb::new();
    let (sf, _) = setup_basic_kotlin(&mut db);
    let ctx = context_for(db.db(), sf, 2, 0);
    let (b0, b1) = first_two_bindings(&ctx);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);

    let r_plain = Reached::declared(ResolvedName::Local(b0));
    let r_with_dispatch = Reached {
        name: ResolvedName::Local(b0),
        dispatch: Some(int_ty),
    };
    let r_other = Reached::declared(ResolvedName::Local(b1));

    let k_plain = extension_cache_key(&r_plain);
    let k_dispatch = extension_cache_key(&r_with_dispatch);
    let k_other = extension_cache_key(&r_other);

    assert!(k_plain == Some(ExtensionCacheKey::Local(b0)));
    assert!(k_dispatch == Some(ExtensionCacheKey::Local(b0)));
    assert!(k_plain == k_dispatch);
    assert!(k_other == Some(ExtensionCacheKey::Local(b1)));
    assert!(k_plain != k_other);
}

#[test]
fn captured_binding_maps_to_captured_key_and_distinguishes_owner_and_binding() {
    let mut db = TestDb::new();
    let (sf, file_id) = setup_basic_kotlin(&mut db);
    let ctx = context_for(db.db(), sf, 2, 0);
    let (b0, b1) = first_two_bindings(&ctx);
    let owner_a = ctx.func;
    let owner_b = FunctionLoc::script(db.db(), file_id);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);

    let r_a0 = Reached::declared(ResolvedName::Captured {
        owner: owner_a,
        binding: b0,
    });
    let r_a0_dispatched = Reached {
        name: ResolvedName::Captured {
            owner: owner_a,
            binding: b0,
        },
        dispatch: Some(int_ty),
    };
    let r_a1 = Reached::declared(ResolvedName::Captured {
        owner: owner_a,
        binding: b1,
    });
    let r_b0 = Reached::declared(ResolvedName::Captured {
        owner: owner_b,
        binding: b0,
    });

    let k_a0 = extension_cache_key(&r_a0);
    let k_a0_d = extension_cache_key(&r_a0_dispatched);
    let k_a1 = extension_cache_key(&r_a1);
    let k_b0 = extension_cache_key(&r_b0);

    assert!(k_a0 == Some(ExtensionCacheKey::Captured(owner_a, b0)));
    assert!(k_a0 == k_a0_d);
    assert!(k_a1 == Some(ExtensionCacheKey::Captured(owner_a, b1)));
    assert!(k_b0 == Some(ExtensionCacheKey::Captured(owner_b, b0)));
    assert!(k_a0 != k_a1);
    assert!(k_a0 != k_b0);
}

#[test]
fn member_preserves_owner_index_and_dispatch_type() {
    let mut db = TestDb::new();
    let (sf, _) = setup_basic_kotlin(&mut db);
    let ctx = context_for(db.db(), sf, 2, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let string_tid = resolve_class(db.db(), "kotlin", "String");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let plus_idx = member_index_named(db.db(), box_tid, "plus");

    let box_str = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            string_tid,
            &[],
            Nullability::NotNull,
        ))],
        Nullability::NotNull,
    );
    let box_int = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            int_tid,
            &[],
            Nullability::NotNull,
        ))],
        Nullability::NotNull,
    );

    let name = ResolvedName::Member {
        owner: box_tid,
        member_index: plus_idx,
    };
    let k_none = extension_cache_key(&Reached::declared(name.clone()));
    let k_str = extension_cache_key(&Reached::through(&ctx, name.clone(), box_str));
    let k_int = extension_cache_key(&Reached::through(&ctx, name, box_int));

    assert!(k_none == Some(ExtensionCacheKey::Member(box_tid, plus_idx, None)));
    assert!(k_str == Some(ExtensionCacheKey::Member(box_tid, plus_idx, Some(box_str))));
    assert!(k_int == Some(ExtensionCacheKey::Member(box_tid, plus_idx, Some(box_int))));
    assert!(k_none != k_str);
    assert!(k_str != k_int);
}

#[test]
fn non_generic_member_through_drops_dispatch_and_matches_declared() {
    let mut db = TestDb::new();
    let (sf, _) = setup_basic_kotlin(&mut db);
    let ctx = context_for(db.db(), sf, 2, 0);
    let holder_tid = resolve_class(db.db(), "demo", "Holder");
    let times_idx = member_index_named(db.db(), holder_tid, "times");
    let holder_ty = applied_ty(db.db(), holder_tid, &[], Nullability::NotNull);

    let name = ResolvedName::Member {
        owner: holder_tid,
        member_index: times_idx,
    };
    let reached_decl = Reached::declared(name.clone());
    let reached_through = Reached::through(&ctx, name, holder_ty);

    assert!(extension_cache_key(&reached_decl) == extension_cache_key(&reached_through));
    assert!(
        extension_cache_key(&reached_through)
            == Some(ExtensionCacheKey::Member(holder_tid, times_idx, None))
    );
}

#[test]
fn extension_preserves_receiver_index_and_dispatch_type() {
    let mut db = TestDb::new();
    let (sf, _) = setup_basic_kotlin(&mut db);
    let _ctx = context_for(db.db(), sf, 2, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let int_tid = resolve_class(db.db(), "kotlin", "Int");
    let plus_idx = member_index_named(db.db(), box_tid, "plus");
    let dispatch_a = applied_ty(
        db.db(),
        box_tid,
        &[TypeArg::Invariant(applied_ty(
            db.db(),
            int_tid,
            &[],
            Nullability::NotNull,
        ))],
        Nullability::NotNull,
    );

    let ext_name = ResolvedName::Extension {
        receiver: box_tid,
        member_index: plus_idx,
    };
    let k_plain = extension_cache_key(&Reached::declared(ext_name.clone()));
    let k_dispatched = extension_cache_key(&Reached {
        name: ext_name,
        dispatch: Some(dispatch_a),
    });
    let k_member = extension_cache_key(&Reached::declared(ResolvedName::Member {
        owner: box_tid,
        member_index: plus_idx,
    }));

    assert!(k_plain == Some(ExtensionCacheKey::Extension(box_tid, plus_idx, None)));
    assert!(
        k_dispatched
            == Some(ExtensionCacheKey::Extension(
                box_tid,
                plus_idx,
                Some(dispatch_a)
            ))
    );
    assert!(k_plain != k_dispatched);
    assert!(k_plain != k_member);
}

#[test]
fn top_level_fn_maps_to_top_level_key_and_ignores_dispatch() {
    let mut db = TestDb::new();
    let (sf, file_id) = setup_basic_kotlin(&mut db);
    let _ctx = context_for(db.db(), sf, 2, 0);
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);

    let r0 = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 2,
    });
    let r0_dispatched = Reached {
        name: ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        },
        dispatch: Some(int_ty),
    };
    let r1 = Reached::declared(ResolvedName::TopLevelFn {
        file: file_id,
        item_index: 3,
    });
    let r_other_file = Reached::declared(ResolvedName::TopLevelFn {
        file: FileId::new(999),
        item_index: 2,
    });

    assert!(extension_cache_key(&r0) == Some(ExtensionCacheKey::TopLevelFn(file_id, 2)));
    assert!(extension_cache_key(&r0) == extension_cache_key(&r0_dispatched));
    assert!(extension_cache_key(&r0) != extension_cache_key(&r1));
    assert!(extension_cache_key(&r0) != extension_cache_key(&r_other_file));
}

#[test]
fn non_callable_resolved_names_return_none() {
    let mut db = TestDb::new();
    let (sf, file_id) = setup_basic_kotlin(&mut db);
    let _ctx = context_for(db.db(), sf, 2, 0);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);

    let unsupported = [
        ResolvedName::Error,
        ResolvedName::ScriptProperty {
            file: file_id,
            item_index: 0,
        },
        ResolvedName::Type(box_tid),
        ResolvedName::Package(PackageName(Box::new([Name::new("demo")]))),
    ];

    for name in unsupported {
        assert!(extension_cache_key(&Reached::declared(name.clone())).is_none());
        assert!(
            extension_cache_key(&Reached {
                name,
                dispatch: Some(int_ty),
            })
            .is_none()
        );
    }
}

#[test]
fn keys_behave_consistently_in_fx_hash_collections() {
    let mut db = TestDb::new();
    let (sf, file_id) = setup_basic_kotlin(&mut db);
    let ctx = context_for(db.db(), sf, 2, 0);
    let (b0, _) = first_two_bindings(&ctx);
    let box_tid = resolve_class(db.db(), "demo", "Box");
    let plus_idx = member_index_named(db.db(), box_tid, "plus");
    let int_ty = prim_ty(db.db(), PrimitiveType::Int);
    let long_ty = prim_ty(db.db(), PrimitiveType::Long);

    let mut set = FxHashSet::default();
    let mut map = FxHashMap::default();

    let entries = [
        Reached::declared(ResolvedName::Local(b0)),
        Reached::declared(ResolvedName::Captured {
            owner: ctx.func,
            binding: b0,
        }),
        Reached::declared(ResolvedName::Member {
            owner: box_tid,
            member_index: plus_idx,
        }),
        Reached {
            name: ResolvedName::Member {
                owner: box_tid,
                member_index: plus_idx,
            },
            dispatch: Some(int_ty),
        },
        Reached {
            name: ResolvedName::Member {
                owner: box_tid,
                member_index: plus_idx,
            },
            dispatch: Some(long_ty),
        },
        Reached::declared(ResolvedName::Extension {
            receiver: box_tid,
            member_index: plus_idx,
        }),
        Reached::declared(ResolvedName::TopLevelFn {
            file: file_id,
            item_index: 2,
        }),
    ];

    for (idx, reached) in entries.iter().enumerate() {
        let key = extension_cache_key(reached).expect("expected Some cache key");
        assert!(set.insert(key));
        map.insert(key, idx);
    }
    assert_eq!(set.len(), entries.len());
    assert_eq!(map.len(), entries.len());

    // Inserting a duplicate key does not grow the set.
    let dup = extension_cache_key(&entries[3]).expect("expected Some cache key");
    assert!(!set.insert(dup));
    assert_eq!(map.get(&dup), Some(&3));
}
