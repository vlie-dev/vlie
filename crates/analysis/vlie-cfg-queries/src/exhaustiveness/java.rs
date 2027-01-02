// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java switch pattern-set coverage (JLS 14.11.1.1).

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{
    Body, BodyWithSourceMap, DefKind, Expr, ExprId, FunctionLoc, InferenceResult, LiteralKind,
    MatchArm, MemberId, Pat, PatId, TypeRefSource,
};
use vlie_name_resolution::import_map::FileImportMap;
use vlie_salsa::{Db, FileId, TypeId};
use vlie_type_model::{PrimitiveType, Type, TypeKind};

/// Maximum cumulative matrix entries and hierarchy steps for one switch.
/// Charging before allocating each successor also bounds the pending work
/// and memoized matrices by this amount, even for exponential products.
/// Raising it increases worst-case per-switch latency and retained memory.
const MAX_COVERAGE_WORK: usize = 100_000;

/// Work allowance for a single matrix and hierarchy traversal.
pub struct CoverageBudget {
    remaining: Option<usize>,
}

impl Default for CoverageBudget {
    fn default() -> Self {
        Self::new()
    }
}

impl CoverageBudget {
    /// Whether the matrix traversal has exhausted its work allowance.
    pub fn exhausted(&self) -> bool {
        self.remaining.is_none()
    }

    /// Start with the maximum supported switch coverage budget.
    pub fn new() -> Self {
        Self {
            remaining: Some(MAX_COVERAGE_WORK),
        }
    }

    pub(super) fn charge(&mut self, units: usize) -> Option<()> {
        self.remaining = self.remaining?.checked_sub(units);
        self.remaining.map(|_| ())
    }

    /// Account for the state, column list, row headers and all row cells.
    fn matrix(&mut self, columns: usize, rows: usize) -> Option<()> {
        self.charge(
            rows.saturating_mul(columns.saturating_add(1))
                .saturating_add(columns)
                .saturating_add(1),
        )
    }
}

/// The types and patterns needed to prove Java switch coverage. The inputs
/// belong to the same inferred body and class view.
pub struct Coverage<'a, 'db> {
    pub(super) db: &'db dyn Db,
    func: FunctionLoc<'db>,
    fim: &'a FileImportMap<'db>,
    bwsm: Option<&'a BodyWithSourceMap<'db>>,
    body: &'a Body<'db>,
    infer: &'a InferenceResult<'db>,
    pub(super) from: FileId,
    pub(super) view: ClassViewKey<'db>,
    pub(super) preview: bool,
    pub(super) sealed_classes: bool,
}

/// A pattern row describes one product of values. `Any` covers the current
/// component, while a record pattern can be expanded into further columns.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cell<'db> {
    Any,
    Type(Type<'db>),
    Record(PatId<'db>),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
/// One column in the coverage matrix.
pub struct Column<'db> {
    ty: Type<'db>,
    /// A sealed alternative has already been expanded into its leaf type.
    leaf: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
/// A product of type columns and pattern rows.
pub struct Matrix<'db> {
    pub columns: Vec<Column<'db>>,
    pub rows: Vec<Vec<Cell<'db>>>,
}

impl Matrix<'_> {
    fn has_total_row(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.iter().all(|cell| *cell == Cell::Any))
    }
}

impl<'db> Column<'db> {
    /// An unexpanded column of this type.
    pub fn new(ty: Type<'db>) -> Self {
        Self { ty, leaf: false }
    }
}

impl<'a, 'db> Coverage<'a, 'db> {
    /// Gather the class view and language level for this body's coverage pass,
    /// reusing the caller's lowered [`BodyWithSourceMap`] for guard and
    /// constant evaluation.
    pub fn with_body(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        fim: &'a FileImportMap<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        infer: &'a InferenceResult<'db>,
        from: FileId,
    ) -> Self {
        let versions = vlie_salsa::resolve_target_versions(db, from);
        Self {
            db,
            func,
            fim,
            bwsm: Some(bwsm),
            body: &bwsm.body,
            infer,
            from,
            view: ClassViewKey::of_file(db, from),
            preview: versions.java_preview,
            sealed_classes: vlie_core::JavaFeature::SealedClasses.parsed_in(&versions),
        }
    }

    /// Whether every value of the selector type is covered. `None` means
    /// that a required type, hierarchy or component could not be resolved,
    /// or the coverage work budget was exhausted.
    pub fn covers(&self, selector: Type<'db>, arms: &[MatchArm<'db>]) -> Option<bool> {
        let selector = self.column_type(selector)?;
        if !self.is_switch_type(selector) {
            return None;
        }
        let rows = self.pattern_rows(selector, arms)?;
        self.covers_matrix(
            Matrix {
                columns: vec![Column::new(selector)],
                rows,
            },
            &mut CoverageBudget::new(),
        )
    }

    /// Reduce complete enum-constant sets to their enum type and the two
    /// boolean values to a total pattern. Individual constants cannot cover
    /// an open type. A guarded label contributes only when its guard is true.
    pub fn pattern_rows(
        &self,
        selector: Type<'db>,
        arms: &[MatchArm<'db>],
    ) -> Option<Vec<Vec<Cell<'db>>>> {
        let mut rows = Vec::new();
        let mut enums = FxHashMap::<TypeId<'db>, FxHashSet<u32>>::default();
        let mut booleans = [false; 2];
        for arm in arms {
            if super::has_default_pat(self.body, arm.pat) {
                return Some(vec![vec![Cell::Any]]);
            }
            if self.restricts(arm) {
                continue;
            }
            let mut pending = vec![arm.pat];
            while let Some(pat) = pending.pop() {
                match &self.body.pats[pat] {
                    Pat::Or(parts) => pending.extend(parts.iter().copied()),
                    Pat::Literal(expr) => {
                        self.collect_constant(selector, *expr, &mut enums, &mut booleans)?;
                    }
                    _ => rows.push(vec![self.cell(pat)?]),
                }
            }
        }
        if booleans == [true, true] {
            return Some(vec![vec![Cell::Any]]);
        }
        for (owner, matched) in enums {
            if let Some(constants) = self.enum_constant_indices(owner)
                && !constants.is_empty()
                && constants.iter().all(|idx| matched.contains(idx))
            {
                rows.push(vec![Cell::Type(self.nominal(owner))]);
            }
        }
        Some(rows)
    }

    fn restricts(&self, arm: &MatchArm<'db>) -> bool {
        if arm.guard.is_none() {
            return false;
        }
        let fallback;
        let bwsm = match self.bwsm {
            Some(bwsm) => bwsm,
            None => {
                fallback = vlie_hir_queries::function_body(self.db, self.func);
                &fallback
            }
        };
        vlie_name_resolution::constant::is_restricting_guard_with(
            self.db,
            self.func,
            bwsm,
            self.fim,
            arm.guard,
            &vlie_inference_bodies::InferredFacts,
        )
    }

    fn collect_constant(
        &self,
        selector: Type<'db>,
        expr: ExprId<'db>,
        enums: &mut FxHashMap<TypeId<'db>, FxHashSet<u32>>,
        booleans: &mut [bool; 2],
    ) -> Option<()> {
        if matches!(
            &self.body.exprs[expr],
            Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Null)
        ) {
            return Some(());
        }
        if self.preview && self.primitive(selector) == Some(PrimitiveType::Boolean) {
            let fallback;
            let bwsm = match self.bwsm {
                Some(bwsm) => bwsm,
                None => {
                    fallback = vlie_hir_queries::function_body(self.db, self.func);
                    &fallback
                }
            };
            if let vlie_type_model::constant::Constant::Boolean(value) =
                vlie_name_resolution::constant::constant_value_with(
                    self.db,
                    self.func,
                    bwsm,
                    self.fim,
                    expr,
                    &vlie_inference_bodies::InferredFacts,
                )?
            {
                booleans[usize::from(value)] = true;
            }
            return Some(());
        }
        if let Some(member) = self.enum_constant(selector, expr) {
            enums.entry(member.owner).or_default().insert(member.index);
            return Some(());
        }
        // A non-null constant over a closed nominal domain must resolve to
        // an enum constant before it can be counted or ruled out.
        let closed_domain = match selector.kind(self.db) {
            TypeKind::Intersection(parts) => parts.iter().any(|&part| {
                self.class_id(part)
                    .is_some_and(|base| self.is_enum_or_sealed_class(base))
            }),
            _ => self
                .class_id(selector)
                .is_some_and(|base| self.is_enum_or_sealed_class(base)),
        };
        if closed_domain {
            return None;
        }
        Some(())
    }

    fn enum_constant(&self, selector: Type<'db>, expr: ExprId<'db>) -> Option<MemberId<'db>> {
        let resolution = self
            .infer
            .path_resolutions
            .get(expr)
            .or_else(|| self.infer.field_resolutions.get(expr));
        if let Some(DefKind::Field(member) | DefKind::Property(member)) =
            resolution.map(|def| def.kind)
        {
            let owner = self.canonical_id(member.owner);
            return self
                .is_enum_constant_member(owner, member.index)
                .then_some(MemberId::new(owner, member.index));
        }
        // Java attributes a bare enum label in the selector's type without
        // recording a separate path resolution.
        let Expr::Path(path) = &self.body.exprs[expr] else {
            return None;
        };
        let [name] = path.segments.as_ref() else {
            return None;
        };
        let owner = self.class_id(selector)?;
        self.enum_constant_by_name(owner, name.as_str())
    }

    fn cell(&self, pat: PatId<'db>) -> Option<Cell<'db>> {
        match &self.body.pats[pat] {
            Pat::Wild | Pat::Bind { subpat: None, .. } => Some(Cell::Any),
            Pat::TypeTest { type_ref, .. } if type_ref.is_var() => Some(Cell::Any),
            Pat::TypeTest { .. } => Some(Cell::Type(self.pattern_type(pat)?)),
            Pat::Destructure { .. } => {
                self.pattern_type(pat)?;
                Some(Cell::Record(pat))
            }
            _ => None,
        }
    }

    fn pattern_type(&self, pat: PatId<'db>) -> Option<Type<'db>> {
        self.infer
            .type_ref_resolution(&TypeRefSource::Pattern { pat })
            .map(|ty| self.canonical_type(ty))
            .filter(|ty| !ty.has_error(self.db))
    }

    /// Specialize the pattern set one column at a time. Every sealed leaf
    /// must be covered, and a record column is replaced by all its component
    /// columns. Keeping the rest of each row intact implements the JLS
    /// componentwise reduction without treating independent component unions
    /// as coverage of their Cartesian product. The worklist handles recursive
    /// record declarations without unfolding a record unless a pattern does.
    pub fn covers_matrix(&self, matrix: Matrix<'db>, budget: &mut CoverageBudget) -> Option<bool> {
        struct ChoiceFrame<'db> {
            remaining_choices: Vec<Vec<Type<'db>>>,
            base_matrix: Matrix<'db>,
            parent_pending: Vec<Matrix<'db>>,
            parent_seen: FxHashSet<Matrix<'db>>,
            saw_unknown: bool,
        }

        budget.matrix(matrix.columns.len(), matrix.rows.len())?;
        let mut pending = vec![matrix];
        let mut seen = FxHashSet::default();
        let mut choices: Vec<ChoiceFrame<'db>> = Vec::new();
        'search: loop {
            let Some(mut matrix) = pending.pop() else {
                // Current conjunction succeeded; resume enclosing OR frame if any.
                if let Some(frame) = choices.pop() {
                    pending = frame.parent_pending;
                    seen = frame.parent_seen;
                    continue;
                }
                return Some(true);
            };
            let fail_outcome: Option<bool> = 'step: {
                if matrix.rows.is_empty() {
                    // No pattern proves coverage, but incomplete sealed information
                    // must still suppress the diagnostic.
                    for column in &matrix.columns {
                        if !column.leaf {
                            let Some(col_ty) = self.column_type(column.ty) else {
                                break 'step None;
                            };
                            if self.sealed_choices(col_ty, budget).is_none() {
                                break 'step None;
                            }
                        }
                    }
                    break 'step Some(false);
                }
                if matrix.has_total_row() {
                    continue 'search;
                }
                // A matrix may recur after different sealed alternatives project
                // to the same remaining rows. Keep its key while consuming it.
                if !seen.insert(matrix.clone()) {
                    continue 'search;
                }
                let Some(mut column) = matrix.columns.pop() else {
                    break 'step None;
                };
                if matrix.rows.iter().all(|row| row.last() == Some(&Cell::Any)) {
                    for row in &mut matrix.rows {
                        row.pop();
                    }
                    budget.matrix(matrix.columns.len(), matrix.rows.len())?;
                    pending.push(matrix);
                    continue 'search;
                }
                let Some(col_ty) = self.column_type(column.ty) else {
                    break 'step None;
                };
                column.ty = col_ty;
                for row in &mut matrix.rows {
                    let Some(last) = row.last_mut() else {
                        break 'step None;
                    };
                    if let Cell::Type(pattern) = *last {
                        let Some(covered) = self.type_covers(column.ty, pattern) else {
                            break 'step None;
                        };
                        if covered {
                            *last = Cell::Any;
                        }
                    }
                }
                if matrix.has_total_row() {
                    continue 'search;
                }
                if matrix.rows.iter().all(|row| row.last() == Some(&Cell::Any)) {
                    for row in &mut matrix.rows {
                        row.pop();
                    }
                    budget.matrix(matrix.columns.len(), matrix.rows.len())?;
                    pending.push(matrix);
                    continue 'search;
                }
                let mut sealed_choices = if column.leaf {
                    Vec::new()
                } else {
                    match self.sealed_choices(column.ty, budget) {
                        Some(c) => c,
                        None => break 'step None,
                    }
                };
                if sealed_choices.len() == 1 {
                    for ty in sealed_choices.into_iter().next().unwrap_or_default() {
                        // Reserve the entire branch before cloning its rows.
                        budget.matrix(matrix.columns.len().saturating_add(1), matrix.rows.len())?;
                        // Each leaf requires its own independent specialization.
                        let mut branch = matrix.clone();
                        branch.columns.push(Column { ty, leaf: true });
                        pending.push(branch);
                    }
                    continue 'search;
                } else if sealed_choices.len() > 1 {
                    // Covering any one sealed component of an intersection covers
                    // the column (JLS 14.11.1.1). Push an explicit continuation
                    // frame so multi-sealed intersections stay strictly iterative.
                    sealed_choices.reverse();
                    let first_leaves = sealed_choices.pop().unwrap_or_default();
                    let mut next_pending = Vec::with_capacity(first_leaves.len());
                    for ty in first_leaves {
                        budget.matrix(matrix.columns.len().saturating_add(1), matrix.rows.len())?;
                        let mut branch = matrix.clone();
                        branch.columns.push(Column { ty, leaf: true });
                        next_pending.push(branch);
                    }
                    let parent_pending = std::mem::replace(&mut pending, next_pending);
                    let parent_seen = seen.clone();
                    choices.push(ChoiceFrame {
                        remaining_choices: sealed_choices,
                        base_matrix: matrix,
                        parent_pending,
                        parent_seen,
                        saw_unknown: false,
                    });
                    continue 'search;
                } else {
                    match self.specialize_record(matrix, column.ty, budget) {
                        Some(specialized) => {
                            pending.push(specialized);
                            continue 'search;
                        }
                        None => break 'step None,
                    }
                }
            };

            // Current conjunction failed (`Some(false)`) or hit an unknown
            // (`None`). Backtrack to the nearest enclosing OR frame, if any.
            let mut outcome = fail_outcome;
            loop {
                let Some(mut frame) = choices.pop() else {
                    return outcome;
                };
                if outcome.is_none() {
                    frame.saw_unknown = true;
                }
                if let Some(next_leaves) = frame.remaining_choices.pop() {
                    let mut next_pending = Vec::with_capacity(next_leaves.len());
                    for ty in next_leaves {
                        budget.matrix(
                            frame.base_matrix.columns.len().saturating_add(1),
                            frame.base_matrix.rows.len(),
                        )?;
                        let mut branch = frame.base_matrix.clone();
                        branch.columns.push(Column { ty, leaf: true });
                        next_pending.push(branch);
                    }
                    seen = frame.parent_seen.clone();
                    pending = next_pending;
                    choices.push(frame);
                    continue 'search;
                }
                outcome = (!frame.saw_unknown).then_some(false);
            }
        }
    }

    /// Return the record pattern's components only if it tests the precise
    /// subject class (or a component class of an intersection subject). A
    /// record is final, so no other record class can cover the whole subject
    /// of an open column. Like javac's exhaustiveness check, this compares
    /// erasures (base class identity) without re-checking type arguments.
    fn record_fields(&self, pat: PatId<'db>, subject: Type<'db>) -> Option<Option<&[PatId<'db>]>> {
        let pat_ty = self.pattern_type(pat)?;
        let base = self.class_id(pat_ty)?;
        let matches_subject = match subject.kind(self.db) {
            TypeKind::Intersection(parts) => {
                parts.iter().any(|&part| self.class_id(part) == Some(base))
            }
            _ => self.class_id(subject) == Some(base),
        };
        if !matches_subject {
            return Some(None);
        }
        let Pat::Destructure { fields, .. } = &self.body.pats[pat] else {
            return None;
        };
        Some(Some(fields))
    }

    fn component_types(&self, fields: &[PatId<'db>]) -> Option<Vec<Type<'db>>> {
        fields
            .iter()
            .map(|&field| {
                self.infer
                    .record_component_type(field)
                    .map(|ty| self.canonical_type(ty))
                    .filter(|ty| !ty.has_error(self.db))
            })
            .collect()
    }

    /// Project the rows onto a record's components, retaining every total row
    /// as a total pattern for each component. With no record pattern for this
    /// class, only a total row can contribute to coverage of the column.
    fn specialize_record(
        &self,
        mut matrix: Matrix<'db>,
        subject: Type<'db>,
        budget: &mut CoverageBudget,
    ) -> Option<Matrix<'db>> {
        let mut components = None;
        let mut row_fields: Vec<Option<&[PatId<'db>]>> = Vec::with_capacity(matrix.rows.len());
        for row in &matrix.rows {
            let matched = if let Some(Cell::Record(pat)) = row.last() {
                if let Some(fields) = self.record_fields(*pat, subject)? {
                    budget.charge(fields.len())?;
                    let types = self.component_types(fields)?;
                    if components
                        .as_ref()
                        .is_some_and(|previous| previous != &types)
                    {
                        return None;
                    }
                    components = Some(types);
                    Some(fields)
                } else {
                    None
                }
            } else {
                None
            };
            row_fields.push(matched);
        }
        let types = components.unwrap_or_default();
        // Total rows expand to one cell per component. Reserve the upper
        // bound of the projected matrix before allocating any expanded row.
        budget.matrix(
            matrix.columns.len().saturating_add(types.len()),
            matrix.rows.len(),
        )?;
        let mut rows = Vec::new();
        for (mut row, fields) in matrix.rows.into_iter().zip(row_fields) {
            match row.pop()? {
                Cell::Any => row.extend(std::iter::repeat_n(Cell::Any, types.len())),
                Cell::Record(_) => {
                    let Some(fields) = fields else {
                        continue;
                    };
                    for &field in fields {
                        row.push(self.cell(field)?);
                    }
                }
                Cell::Type(_) => continue,
            }
            rows.push(row);
        }
        matrix.columns.extend(types.into_iter().map(Column::new));
        matrix.rows = rows;
        Some(matrix)
    }
}
