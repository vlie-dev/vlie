// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whatever an attempt does to the tables of a call, a restore gives back the
//! state before it.

use vlie_hir_queries::ExprId;
use vlie_inference_context::context::InferenceContext;

use super::values::{By, Row, rows};
use super::{reject, site, site_source};
use crate::support::{context, exprs};

/// A linear congruential generator, so that each seed is one fixed case.
struct Steps(u64);

impl Steps {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let high = usize::try_from(self.0 >> 33).expect("31 bits");
        high % bound
    }
}

/// Write or erase `count` random entries of `exprs`.
fn change<'db>(
    ctx: &mut InferenceContext<'db>,
    rows: &[Row<'db>],
    exprs: &[ExprId<'db>],
    steps: &mut Steps,
    count: usize,
) {
    for _ in 0..count {
        let row = &rows[steps.below(rows.len())];
        let expr = exprs[steps.below(exprs.len())];
        match steps.below(3) {
            0 => (row.erase)(ctx, expr),
            1 => (row.write)(ctx, expr, By::Earlier),
            _ => (row.write)(ctx, expr, By::Attempt),
        }
    }
}

/// Every entry of every table, by table and expression.
fn dump<'db>(ctx: &mut InferenceContext<'db>, rows: &[Row<'db>]) -> Vec<(String, String)> {
    let exprs = exprs(ctx);
    let mut entries = Vec::new();
    for row in rows {
        for &expr in &exprs {
            if let Some(value) = (row.read)(ctx, expr) {
                entries.push((format!("{} of {expr:?}", row.name), value));
            }
        }
    }
    entries
}

#[test]
fn restore_undoes_any_sequence_of_changes_to_the_call() {
    let (db, file) = site_source();
    for seed in 0..40 {
        let mut ctx = context(db.db(), file);
        let rows = rows(&ctx);
        let site = site(&ctx);
        let (everywhere, call) = (exprs(&ctx), [site.call, site.argument]);
        let mut steps = Steps(seed);
        change(&mut ctx, &rows, &everywhere, &mut steps, 150);
        let before = dump(&mut ctx, &rows);

        reject(&mut ctx, site.call, |ctx| {
            change(ctx, &rows, &call, &mut steps, 150);
            assert_ne!(dump(ctx, &rows), before, "seed {seed} changes state");
        });
        assert_eq!(dump(&mut ctx, &rows), before, "seed {seed}");
    }
}

#[test]
fn an_attempt_inside_another_is_undone_on_its_own() {
    let (db, file) = site_source();
    for seed in 0..40 {
        let mut ctx = context(db.db(), file);
        let rows = rows(&ctx);
        let site = site(&ctx);
        let call = [site.call, site.argument];
        let mut steps = Steps(seed);
        change(&mut ctx, &rows, &call, &mut steps, 60);
        let before = dump(&mut ctx, &rows);

        reject(&mut ctx, site.call, |ctx| {
            change(ctx, &rows, &call, &mut steps, 60);
            let between = dump(ctx, &rows);

            // The argument is an expression of its own, which may be attempted
            // while the attempt of the call around it runs.
            reject(ctx, site.argument, |ctx| {
                change(ctx, &rows, &[site.argument], &mut steps, 60);
            });
            assert_eq!(dump(ctx, &rows), between, "inner, seed {seed}");
        });
        assert_eq!(dump(&mut ctx, &rows), before, "outer, seed {seed}");
    }
}
