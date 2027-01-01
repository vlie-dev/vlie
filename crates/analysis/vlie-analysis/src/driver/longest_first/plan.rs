// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The plan of a longest-first batch: every distinct file, every body with
//! its estimated cost, and the work list the workers claim, all fixed before
//! any of it runs.

use std::time::Instant;

use rustc_hash::FxHashMap;
use vlie_hir_queries::{BodyOwner, FileId, FunctionLoc, InnerStep, ItemLoc};
use vlie_salsa::{Db, SourceFile};

use super::super::costs::{CostKey, CostLedger, priorities};
use super::super::{DriverError, Phase, Unwound, catch_unit, log_panic};

/// One function body of a file: its static size, what it is called in the
/// cost ledger, and its address.
pub(super) struct BodyEstimate {
    /// The body's lowered expression count: the cost predicted for a body
    /// that no run has measured.
    pub(super) exprs: usize,
    /// `None` for a body with no source text of its own.
    pub(super) key: Option<CostKey>,
    pub(super) func: BodyAddress,
}

/// A file's function bodies, each with its static size.
///
/// The size is the body's lowered expression count. Lowering every body before
/// inferring any sounds like a new pass and is not: inference lowers the same
/// bodies anyway, `function_body` is memoized, and lowering is a few percent of
/// a run against inference's two thirds. The item tree records a body's source
/// range only for inline and expression-bodied functions, so there is no
/// cheaper number that covers every body.
pub(super) fn file_bodies(db: &dyn Db, unit: SourceFile) -> Vec<BodyEstimate> {
    let content = unit.content(db);
    vlie_hir_queries::file_functions(db, unit)
        .into_iter()
        .map(|func| {
            let lowered = vlie_hir_queries::function_body(db, func);
            BodyEstimate {
                exprs: lowered.body.exprs.len(),
                key: body_key(
                    content,
                    &lowered,
                    vlie_hir_queries::body_base_offset(db, func),
                ),
                func: BodyAddress::new(db, func),
            }
        })
        .collect()
}

/// The ledger name of a body: the hash of its body expression's source text,
/// which an edit elsewhere in the file leaves alone.
fn body_key(
    content: &str,
    lowered: &vlie_hir_queries::BodyWithSourceMap<'_>,
    body_base: rowan::TextSize,
) -> Option<CostKey> {
    let root = lowered.body.body_expr?;
    let range = lowered
        .source_map
        .expr_source(root)?
        .as_ref()?
        .file_range(body_base);
    let text = content.get(usize::from(range.start())..usize::from(range.end()))?;
    Some(CostKey::Body(vlie_core::ContentHash::of(text)))
}

/// One distinct file of the batch and every caller index that names it.
pub(super) struct Slot {
    pub(super) unit: SourceFile,
    /// Never empty: a slot exists because some index names its file.
    pub(super) indices: Vec<usize>,
}

/// One body to force, and the slot of the file that owns it.
pub(super) struct Body {
    pub(super) slot: usize,
    pub(super) func: BodyAddress,
    /// What the ledger calls the body, if it has a name there.
    pub(super) key: Option<CostKey>,
}

/// An owned HIR address, resolved in the worker's own database handle.
pub(super) struct BodyAddress {
    file: FileId,
    item: Option<ItemLoc>,
    owner: BodyOwner,
    inner: Option<Box<[InnerStep]>>,
}

impl BodyAddress {
    fn new(db: &dyn Db, func: FunctionLoc<'_>) -> Self {
        Self {
            file: func.file(db),
            item: func.item_loc(db).cloned(),
            owner: func.owner(db),
            inner: func.inner_path(db).clone(),
        }
    }

    pub(super) fn locate<'db>(&self, db: &'db dyn Db) -> FunctionLoc<'db> {
        FunctionLoc::new(
            db,
            self.file,
            self.item.clone(),
            self.owner,
            self.inner.clone(),
        )
    }
}

/// One claimable piece of work.
#[derive(Copy, Clone)]
pub(super) enum Task<'db> {
    /// Force a body; collect its file if it was the file's last.
    Force(&'db Body),
    /// Collect a file that has no body to wait for.
    Collect(usize),
}

/// What a longest-first batch will do, fixed before any of it runs.
///
/// The work list is every body in descending cost (what the ledger recalls
/// for it, else its expression count priced at the recalled rate), then every
/// file with no body. Sorting is stable over enumeration order, so the order work is
/// claimed in is a function of the input alone, and a bug that depends on it
/// reproduces. Body-less files go last because they wait on nothing and are
/// the cheapest work there is.
pub(super) struct Plan {
    /// The number of caller indices.
    pub(super) len: usize,
    pub(super) slots: Vec<Slot>,
    /// Every body, most expensive first.
    pub(super) bodies: Vec<Body>,
    /// Bodies per slot: what each slot's collection waits on.
    pub(super) counts: Vec<usize>,
    /// Slots with no body to wait for.
    idle: Vec<usize>,
    /// Whether each slot's costing panicked.
    pub(super) panicked: Vec<bool>,
}

impl Plan {
    /// Enumerate and cost every distinct file's bodies with `bodies_of`, and
    /// order them by what `ledger` recalls of them.
    ///
    /// A file named twice is analyzed once and reported at both indices. A
    /// file whose costing panics is planned with no bodies and marked as
    /// panicked, which its collection reports for that file alone; the
    /// panic's message is logged.
    pub(super) fn estimate(
        db: &dyn Db,
        units: &[SourceFile],
        bodies_of: impl Fn(SourceFile) -> Vec<BodyEstimate>,
        ledger: Option<&dyn CostLedger>,
    ) -> Result<Self, DriverError> {
        let started = Instant::now();
        let mut slot_of = FxHashMap::default();
        let mut slots: Vec<Slot> = Vec::new();
        for (index, &unit) in units.iter().enumerate() {
            let slot = *slot_of.entry(unit).or_insert_with(|| {
                slots.push(Slot {
                    unit,
                    indices: Vec::new(),
                });
                slots.len() - 1
            });
            slots[slot].indices.push(index);
        }

        let mut costed = Vec::new();
        let mut counts = vec![0; slots.len()];
        let mut panicked = vec![false; slots.len()];
        for (slot, file) in slots.iter().enumerate() {
            match catch_unit(db, || bodies_of(file.unit)) {
                Ok(bodies) => {
                    counts[slot] = bodies.len();
                    costed.extend(bodies.into_iter().map(|sized| {
                        let body = Body {
                            slot,
                            func: sized.func,
                            key: sized.key,
                        };
                        (sized.exprs as u64, body)
                    }));
                }
                Err(Unwound::Cancelled(_)) => return Err(DriverError::Cancelled),
                Err(Unwound::Panicked(message)) => {
                    log_panic(db, file.unit, "costing", &message)?;
                    panicked[slot] = true;
                }
            }
        }
        let sizes: Vec<u64> = costed.iter().map(|&(size, _)| size).collect();
        let recalled = ledger.map_or_else(
            || vec![None; costed.len()],
            |ledger| {
                // A body with no name has no cost to recall; ask for the rest
                // in one call and put the answers back where they belong.
                let named: Vec<(usize, CostKey)> = costed
                    .iter()
                    .enumerate()
                    .filter_map(|(at, (_, body))| body.key.map(|key| (at, key)))
                    .collect();
                let keys: Vec<CostKey> = named.iter().map(|&(_, key)| key).collect();
                let mut recalled = vec![None; costed.len()];
                for ((at, _), cost) in named.into_iter().zip(ledger.recall(&keys)) {
                    recalled[at] = cost;
                }
                recalled
            },
        );
        let costs = priorities(&sizes, &recalled);
        let mut ranked: Vec<(u64, Body)> = costs
            .into_iter()
            .zip(costed)
            .map(|(cost, (_, body))| (cost, body))
            .collect();
        ranked.sort_by_key(|&(cost, _)| std::cmp::Reverse(cost));
        let bodies: Vec<Body> = ranked.into_iter().map(|(_, body)| body).collect();
        let idle = (0..slots.len()).filter(|&slot| counts[slot] == 0).collect();
        Phase::Estimate.record(started.elapsed(), bodies.len() as u64);
        Ok(Plan {
            len: units.len(),
            slots,
            bodies,
            counts,
            idle,
            panicked,
        })
    }

    /// How many tasks the work list holds, which bounds useful parallelism.
    pub(super) fn steps(&self) -> usize {
        self.bodies.len() + self.idle.len()
    }

    /// The task at `step` of the work list, or `None` past its end.
    pub(super) fn task(&self, step: usize) -> Option<Task<'_>> {
        match self.bodies.get(step) {
            Some(body) => Some(Task::Force(body)),
            None => self
                .idle
                .get(step - self.bodies.len())
                .map(|&slot| Task::Collect(slot)),
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    fn files(sources: &[&str]) -> (TestDb, Vec<SourceFile>) {
        let mut db = TestDb::new();
        let units = sources.iter().map(|src| db.add_java(src).0).collect();
        db.seal_workspace();
        (db, units)
    }

    /// Work is claimed most expensive body first, then body-less files,
    /// with ties kept in enumeration order, so two runs over one input
    /// claim work in the same sequence.
    #[test]
    fn the_work_list_is_a_function_of_the_input() {
        let (db, units) = files(&[
            "interface A { default int a() { return 1; } }",
            "interface B {}",
            concat!(
                "interface C { default int c(int x) { int y = x + 1; return x + y; } ",
                "default int d() { return 2; } }"
            ),
        ]);
        let plan =
            Plan::estimate(db.db(), &units, |unit| file_bodies(db.db(), unit), None).unwrap();
        let order = |plan: &Plan| {
            (0..plan.steps())
                .map(|step| match plan.task(step) {
                    Some(Task::Force(body)) => format!("force {}", body.slot),
                    Some(Task::Collect(slot)) => format!("collect {slot}"),
                    None => "none".to_owned(),
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            order(&plan),
            ["force 2", "force 0", "force 2", "collect 1"],
            "costliest first, ties in enumeration order, body-less files last"
        );
        let again =
            Plan::estimate(db.db(), &units, |unit| file_bodies(db.db(), unit), None).unwrap();
        assert_eq!(order(&again), order(&plan));
        assert!(plan.task(plan.steps()).is_none());
    }

    /// A recalled cost orders a body against its static size, and a body no
    /// run measured is priced at the measured rate: the small body that was
    /// slow goes first, ahead of the large one that was fast, and the unseen
    /// body is priced by its expression count at the rate those imply.
    #[test]
    fn recalled_cost_outranks_expression_count() {
        use super::super::super::costs::MemoryCosts;

        let (db, units) = files(&[
            concat!(
                "interface Big { default int big(int x) { int a = x + 1; int b = a + 2; ",
                "int c = b + 3; return a + b + c; } }"
            ),
            "interface Small { default int small() { return 1; } }",
            concat!(
                "interface Unseen { default int unseen(int x) { int a = x + 1; ",
                "return a + x; } }"
            ),
        ]);
        let order = |plan: &Plan| plan.bodies.iter().map(|body| body.slot).collect::<Vec<_>>();
        let plain =
            Plan::estimate(db.db(), &units, |unit| file_bodies(db.db(), unit), None).unwrap();
        assert_eq!(
            order(&plain)[0],
            0,
            "the largest body is first without a ledger"
        );

        let key = |slot: usize| {
            plain
                .bodies
                .iter()
                .find(|b| b.slot == slot)
                .unwrap()
                .key
                .unwrap()
        };
        let ledger = MemoryCosts::default();
        ledger
            .0
            .lock()
            .insert(key(0), std::time::Duration::from_nanos(10));
        ledger
            .0
            .lock()
            .insert(key(1), std::time::Duration::from_micros(500));
        let plan = Plan::estimate(
            db.db(),
            &units,
            |unit| file_bodies(db.db(), unit),
            Some(&ledger),
        )
        .unwrap();
        assert_eq!(
            order(&plan),
            [1, 2, 0],
            "slow small body, then the unseen one at the measured rate, then the fast large one"
        );
    }

    /// A file named twice is one slot holding both of its indices.
    #[test]
    fn a_repeated_file_is_one_slot() {
        let (db, units) = files(&["interface A { default void f() {} }", "interface B {}"]);
        let batch = [units[0], units[1], units[0]];
        let plan =
            Plan::estimate(db.db(), &batch, |unit| file_bodies(db.db(), unit), None).unwrap();
        assert_eq!(plan.len, 3);
        assert_eq!(plan.slots.len(), 2);
        assert_eq!(plan.slots[0].indices, [0, 2]);
        assert_eq!(plan.counts, [1, 0]);
    }

    /// A file whose costing panics is planned with no bodies and marked,
    /// and every other file keeps its bodies.
    #[test]
    fn a_panicking_estimate_plans_its_file_with_no_bodies() {
        let (db, units) = files(&[
            "interface A { default int a() { return 1; } }",
            "interface B { default int b() { return 2; } }",
        ]);
        let plan = Plan::estimate(
            db.db(),
            &units,
            |unit| {
                if unit == units[0] {
                    panic!("costing broke");
                }
                file_bodies(db.db(), unit)
            },
            None,
        )
        .unwrap();
        assert_eq!(plan.counts, [0, 1]);
        assert_eq!(plan.panicked, [true, false]);
        assert_eq!(plan.steps(), 2);
    }

    /// A cancellation while costing abandons the batch before any work
    /// runs. Costing is serial at every job count, so one case covers both.
    #[test]
    fn a_cancelled_estimate_abandons_the_batch() {
        let (db, units) = files(&["class A {}", "class B {}"]);
        let result = Plan::estimate(
            db.db(),
            &units,
            |unit| {
                if unit == units[1] {
                    std::panic::resume_unwind(Box::new(salsa::Cancelled::Local));
                }
                file_bodies(db.db(), unit)
            },
            None,
        );
        assert!(matches!(result, Err(DriverError::Cancelled)));
    }
}
