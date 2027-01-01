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
pub struct BodyEstimate {
    /// The body's lowered expression count: the cost predicted for a body
    /// that no run has measured.
    pub exprs: usize,
    /// `None` for a body with no source text of its own.
    pub key: Option<CostKey>,
    /// Address of the body.
    pub func: BodyAddress,
}

/// A file's function bodies, each with its static size.
///
/// The size is the body's lowered expression count. Lowering every body before
/// inferring any sounds like a new pass and is not: inference lowers the same
/// bodies anyway, `function_body` is memoized, and lowering is a few percent of
/// a run against inference's two thirds. The item tree records a body's source
/// range only for inline and expression-bodied functions, so there is no
/// cheaper number that covers every body.
pub fn file_bodies(db: &dyn Db, unit: SourceFile) -> Vec<BodyEstimate> {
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
pub struct Slot {
    /// Source file for this slot.
    pub unit: SourceFile,
    /// Never empty: a slot exists because some index names its file.
    pub indices: Vec<usize>,
}

/// One body to force, and the slot of the file that owns it.
pub struct Body {
    /// Slot of the file that owns the body.
    pub slot: usize,
    /// Address of the body.
    pub func: BodyAddress,
    /// What the ledger calls the body, if it has a name there.
    pub key: Option<CostKey>,
}

/// An owned HIR address, resolved in the worker's own database handle.
pub struct BodyAddress {
    file: FileId,
    item: Option<ItemLoc>,
    owner: BodyOwner,
    inner: Option<Box<[InnerStep]>>,
}

impl BodyAddress {
    /// Construct an owned address from a function location.
    pub fn new(db: &dyn Db, func: FunctionLoc<'_>) -> Self {
        Self {
            file: func.file(db),
            item: func.item_loc(db).cloned(),
            owner: func.owner(db),
            inner: func.inner_path(db).clone(),
        }
    }

    /// Resolve this address in the worker’s database handle.
    pub fn locate<'db>(&self, db: &'db dyn Db) -> FunctionLoc<'db> {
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
pub enum Task<'db> {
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
pub struct Plan {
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
    /// Number of caller units, including repeated files.
    pub fn unit_count(&self) -> usize {
        self.len
    }

    /// Distinct file slots in caller order.
    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// Function bodies in scheduled order.
    pub fn bodies(&self) -> &[Body] {
        &self.bodies
    }

    /// The body count assigned to each slot.
    pub fn body_counts(&self) -> &[usize] {
        &self.counts
    }

    /// Whether costing panicked for each slot.
    pub fn costing_panicked(&self) -> &[bool] {
        &self.panicked
    }

    /// Enumerate and cost every distinct file's bodies with `bodies_of`, and
    /// order them by what `ledger` recalls of them.
    ///
    /// A file named twice is analyzed once and reported at both indices. A
    /// file whose costing panics is planned with no bodies and marked as
    /// panicked, which its collection reports for that file alone; the
    /// panic's message is logged.
    ///
    /// # Errors
    /// Returns cancellation when the revision becomes stale during costing.
    pub fn estimate(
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
    pub fn steps(&self) -> usize {
        self.bodies.len() + self.idle.len()
    }

    /// The task at `step` of the work list, or `None` past its end.
    pub fn task(&self, step: usize) -> Option<Task<'_>> {
        match self.bodies.get(step) {
            Some(body) => Some(Task::Force(body)),
            None => self
                .idle
                .get(step - self.bodies.len())
                .map(|&slot| Task::Collect(slot)),
        }
    }
}
