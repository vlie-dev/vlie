// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tracing_subscriber::prelude::*;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_name_resolution::{completion::body_walks, file_import_map};
use vlie_test_mocks::TestDb;

struct StatementReads(Arc<AtomicUsize>);

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for StatementReads {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() == "vlie_statement_flow::walk" {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The statements walked to judge a method of `depth` nested `finally`
/// blocks that cannot complete, and how many javac's liveness reports.
fn nested_finally_work(depth: usize) -> (usize, usize) {
    let open = "try { } finally { ".repeat(depth);
    let close = " }".repeat(depth);
    let source = format!("class C {{ void f() {{ {open}return;{close} }} }}");
    let (mut db, file) = TestDb::single_java(&source);
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, file);
    let reads = Arc::new(AtomicUsize::new(0));
    let subscriber = tracing_subscriber::registry().with(StatementReads(Arc::clone(&reads)));
    let walks = tracing::subscriber::with_default(subscriber, || {
        body_walks(db, &fim, func, &bwsm, &FxHashSet::default())
    });
    (
        reads.load(Ordering::Relaxed),
        walks.body.abrupt_finallies.len(),
    )
}

#[test]
fn nested_abrupt_finallies_are_walked_once_per_judgement() {
    for depth in [4, 8, 16] {
        // Each level holds one statement and the innermost one more; the
        // strict walk and javac's each visit them once.
        assert_eq!(nested_finally_work(depth), (2 * (depth + 1), depth));
    }
}
