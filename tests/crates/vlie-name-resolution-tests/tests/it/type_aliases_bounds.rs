// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bounded DAG sharing, node-budget boundary, legacy `expand_type_alias`
//! argument-clone bounds, and verdict hash freshness tests for Kotlin
//! typealiases.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use vlie_declaration_index::resolve_type_id_from;
use vlie_declarations_kotlin::{
    AliasError, ExpandedAliasType, ExpandedTypeArg, MAX_ALIAS_EXPANSION_DEPTH,
    MAX_ALIAS_EXPANSION_NODES, expand_type_alias, expand_type_alias_loc_resolved,
    expanded_alias_decl, type_alias_named,
};
use vlie_item_tree::{Name, TypeRef};
use vlie_name_resolution as _;
use vlie_salsa::{Language, TestDb};
use vlie_type_model::Nullability;

fn named(qualifier: &[&str], name: &str, args: Vec<TypeRef>) -> TypeRef {
    TypeRef::Named {
        qualifier: qualifier.iter().map(|s| Name::new(*s)).collect(),
        name: Name::new(name),
        type_args: args.into_boxed_slice(),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    }
}

/// Linear-height `2^30`-leaf generic doubling chain shares in `O(n)` DAG nodes,
/// shallow over-budget DAGs hit `MAX_ALIAS_EXPANSION_NODES` independently of
/// `MAX_ALIAS_EXPANSION_DEPTH`, and legacy `expand_type_alias` bounds huge
/// argument cloning.
#[test]
fn generic_doubling_chain_node_budget_and_legacy_arg_clone_bounds() {
    let mut src = String::from("package bounds\nclass Pair<A, B>\n");
    // 1. Linear-height 2^30-leaf generic doubling chain.
    src.push_str("typealias G0<T> = T\n");
    for i in 1..=30 {
        let _ = writeln!(
            src,
            "typealias G{i}<T> = Pair<G{}<T>, G{}<T>>",
            i - 1,
            i - 1
        );
    }
    // 2. Shallow node-budget overflow (depth <= 16, > MAX_ALIAS_EXPANSION_NODES distinct nodes).
    for i in 0..8 {
        let _ = writeln!(src, "class Leaf{i}");
    }
    src.push_str("typealias S0<A, B> = Pair<A, B>\n");
    for i in 1..=13 {
        let _ = writeln!(
            src,
            "typealias S{i}<A, B> = Pair<S{}<A, B>, S{}<B, A>>",
            i - 1,
            i - 1
        );
    }
    src.push_str("typealias ShallowOverNodes = S13<Leaf0, Leaf1>\n");
    // 3. Moderate alias repeating `T` 1024 times (fits in TypeRef projection
    //    < 4096 nodes) for testing legacy `expand_type_alias` arg-clone bound.
    src.push_str("typealias Rep0<T> = T\n");
    for i in 1..=10 {
        let _ = writeln!(
            src,
            "typealias Rep{i}<T> = Pair<Rep{}<T>, Rep{}<T>>",
            i - 1,
            i - 1
        );
    }

    let start = Instant::now();
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at("bounds/Bounds.kt", &src, Language::Kotlin);
    db.seal_workspace();

    // Linear-height 2^30-leaf generic chain `G30<T>` has only 31 unique DAG nodes.
    let g30_loc = type_alias_named(db.db(), file, &named(&[], "G30", vec![])).expect("G30");
    let g30 = expanded_alias_decl(db.db(), file, g30_loc).expect("G30 expanded");
    assert_eq!(g30.body.error_kind(), None);
    assert_eq!(g30.body.unique_node_count(), 31);
    assert_eq!(g30.body.max_depth(), 30);

    // Substituting a concrete argument into `G30<T>` keeps 31 unique DAG nodes.
    let leaf0 = resolve_type_id_from(db.db(), file, "bounds", "Leaf0").expect("Leaf0");
    let leaf0_ty = Arc::new(ExpandedAliasType::Class {
        type_id: leaf0,
        args: Arc::from([]),
        outer: None,
        nullable: Nullability::NotNull,
    });
    let applied = expand_type_alias_loc_resolved(
        db.db(),
        file,
        g30_loc,
        &[ExpandedTypeArg::Invariant(leaf0_ty)],
        Nullability::NotNull,
    )
    .expect("applied G30");
    assert_eq!(applied.error_kind(), None);
    assert_eq!(applied.unique_node_count(), 31);

    // Shallow alias with > MAX_ALIAS_EXPANSION_NODES distinct nodes hits LimitExceeded
    // even though chain depth (14) is well below MAX_ALIAS_EXPANSION_DEPTH (64).
    const {
        assert!(14 < MAX_ALIAS_EXPANSION_DEPTH);
        assert!(MAX_ALIAS_EXPANSION_NODES == 4_096);
    }
    let over_loc =
        type_alias_named(db.db(), file, &named(&[], "ShallowOverNodes", vec![])).expect("over");
    let over_decl = expanded_alias_decl(db.db(), file, over_loc).expect("over expanded");
    assert_eq!(over_decl.body.error_kind(), Some(AliasError::LimitExceeded));

    // Legacy `expand_type_alias` stops cleanly with `TypeRef::Error` instead of
    // cloning a large use-site argument 1024 times (> 1,000,000 nodes).
    let mut big_arg = named(&[], "Leaf0", vec![]);
    for _ in 0..1_024 {
        big_arg = named(&[], "Pair", vec![big_arg, named(&[], "Leaf1", vec![])]);
    }
    let rep10_use = named(&[], "Rep10", vec![big_arg]);
    let expanded_legacy = expand_type_alias(db.db(), file, &rep10_use).expect("Rep10 expands");
    assert_eq!(expanded_legacy, TypeRef::Error);

    assert!(
        start.elapsed().as_secs() < 10,
        "bounds test exceeded wall time: {:?}",
        start.elapsed()
    );
}

/// The Kotlin diagnostics fixture `OversizedTypeAliasRecovery.kt` carries a
/// fresh `kotlinc 2.5.0` verdict whose hash matches `fixture_source_hash`.
#[test]
fn oversized_typealias_recovery_fixture_verdict_hash_is_fresh() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/diagnostics/kotlin/06-resolution/OversizedTypeAliasRecovery.kt");
    let bytes = std::fs::read(&path).expect("read OversizedTypeAliasRecovery.kt");
    let expected_hash = vlie_fixtures::fixture_source_hash(&bytes);
    let text = String::from_utf8(bytes).expect("utf-8 fixture");
    let verdict_line = text
        .lines()
        .find(|line| line.starts_with("//! verdict:"))
        .expect("OversizedTypeAliasRecovery.kt must carry a //! verdict: header");
    let expected_header = format!("//! verdict: kotlinc 2.5.0 accept h={expected_hash}");
    assert_eq!(verdict_line, expected_header);
}
