// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java switch pattern-set coverage (JLS 14.11.1.1).

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{DeclKind, MemberDeclKind};
use vlie_hir_queries::{
    Body, BodyWithSourceMap, DefKind, Expr, ExprId, FunctionLoc, InferenceResult, LiteralKind,
    MatchArm, MemberId, Pat, PatId, TypeRefSource,
};
use vlie_item_tree::Modifiers;
use vlie_name_resolution::import_map::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, FileId, Language, TypeId};
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::base_type_id;

/// Maximum cumulative matrix entries and hierarchy steps for one switch.
/// Charging before allocating each successor also bounds the pending work
/// and memoized matrices by this amount, even for exponential products.
/// Raising it increases worst-case per-switch latency and retained memory.
const MAX_COVERAGE_WORK: usize = 100_000;

struct CoverageBudget {
    remaining: Option<usize>,
}

impl CoverageBudget {
    fn new() -> Self {
        Self {
            remaining: Some(MAX_COVERAGE_WORK),
        }
    }

    fn charge(&mut self, units: usize) -> Option<()> {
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
pub(super) struct Coverage<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    fim: &'a FileImportMap<'db>,
    bwsm: Option<&'a BodyWithSourceMap<'db>>,
    body: &'a Body<'db>,
    infer: &'a InferenceResult<'db>,
    from: FileId,
    view: ClassViewKey<'db>,
    preview: bool,
    sealed_classes: bool,
}

/// A pattern row describes one product of values. `Any` covers the current
/// component, while a record pattern can be expanded into further columns.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum Cell<'db> {
    Any,
    Type(Type<'db>),
    Record(PatId<'db>),
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
struct Column<'db> {
    ty: Type<'db>,
    /// A sealed alternative has already been expanded into its leaf type.
    leaf: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Matrix<'db> {
    columns: Vec<Column<'db>>,
    rows: Vec<Vec<Cell<'db>>>,
}

impl Matrix<'_> {
    fn has_total_row(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.iter().all(|cell| *cell == Cell::Any))
    }
}

impl<'db> Column<'db> {
    fn new(ty: Type<'db>) -> Self {
        Self { ty, leaf: false }
    }
}

impl<'a, 'db> Coverage<'a, 'db> {
    /// Gather the class view and language level for this body's coverage pass,
    /// reusing the caller's lowered [`BodyWithSourceMap`] for guard and
    /// constant evaluation.
    pub(super) fn with_body(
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

    /// Gather the class view and language level for this body's coverage pass.
    #[cfg(test)]
    pub(super) fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        fim: &'a FileImportMap<'db>,
        body: &'a Body<'db>,
        infer: &'a InferenceResult<'db>,
        from: FileId,
    ) -> Self {
        let versions = vlie_salsa::resolve_target_versions(db, from);
        Self {
            db,
            func,
            fim,
            bwsm: None,
            body,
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
    pub(super) fn covers(&self, selector: Type<'db>, arms: &[MatchArm<'db>]) -> Option<bool> {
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

    fn is_switch_type(&self, ty: Type<'db>) -> bool {
        match ty.kind(self.db) {
            TypeKind::Applied { base, .. } => {
                let decl = vlie_declaration_index::type_decl_in(self.db, self.view, *base);
                match decl.kind(self.db) {
                    DeclKind::Error => false,
                    DeclKind::Enum => true,
                    _ => match base.origin(self.db) {
                        DeclOrigin::Source(file) => self
                            .db
                            .lookup_file(file)
                            .is_some_and(|sf| sf.language(self.db) == Language::Java),
                        DeclOrigin::Bytecode => true,
                        _ => false,
                    },
                }
            }
            TypeKind::Primitive(
                PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Char
                | PrimitiveType::Int,
            ) => true,
            TypeKind::Primitive(_) => self.preview,
            TypeKind::Array(_) => true,
            _ => false,
        }
    }

    /// Reduce complete enum-constant sets to their enum type and the two
    /// boolean values to a total pattern. Individual constants cannot cover
    /// an open type. A guarded label contributes only when its guard is true.
    fn pattern_rows(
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
            let decl = vlie_declaration_index::type_decl_in(self.db, self.view, owner);
            let members = decl.members(self.db);
            let mut constants = members
                .iter()
                .filter(|m| matches!(m.kind, MemberDeclKind::EnumConstant));
            if let Some(first) = constants.next()
                && matched.contains(&first.member_index)
                && constants.all(|m| matched.contains(&m.member_index))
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
        if let Some(base) = self.class_id(selector) {
            let decl = vlie_declaration_index::type_decl_in(self.db, self.view, base);
            if decl.kind(self.db) == DeclKind::Enum || decl.modifiers(self.db).is_sealed() {
                return None;
            }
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
            let decl = vlie_declaration_index::type_decl_in(self.db, self.view, owner);
            return decl
                .member(self.db, member.index)
                .filter(|m| matches!(m.kind, MemberDeclKind::EnumConstant))
                .map(|_| MemberId::new(owner, member.index));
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
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, owner);
        (decl.kind(self.db) == DeclKind::Enum).then_some(())?;
        decl.members(self.db)
            .iter()
            .find(|m| {
                matches!(m.kind, MemberDeclKind::EnumConstant) && m.name.as_str() == name.as_str()
            })
            .map(|m| MemberId::new(owner, m.member_index))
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
    fn covers_matrix(&self, matrix: Matrix<'db>, budget: &mut CoverageBudget) -> Option<bool> {
        budget.matrix(matrix.columns.len(), matrix.rows.len())?;
        let mut pending = vec![matrix];
        let mut seen = FxHashSet::default();
        while let Some(mut matrix) = pending.pop() {
            if matrix.rows.is_empty() {
                // No pattern proves coverage, but incomplete sealed information
                // must still suppress the diagnostic.
                for column in &matrix.columns {
                    if !column.leaf {
                        self.sealed_leaves(self.column_type(column.ty)?, budget)?;
                    }
                }
                return Some(false);
            }
            if matrix.has_total_row() {
                continue;
            }
            // A matrix may recur after different sealed alternatives project
            // to the same remaining rows. Keep its key while consuming it.
            if !seen.insert(matrix.clone()) {
                continue;
            }
            let mut column = matrix.columns.pop()?;
            if matrix.rows.iter().all(|row| row.last() == Some(&Cell::Any)) {
                for row in &mut matrix.rows {
                    row.pop();
                }
                budget.matrix(matrix.columns.len(), matrix.rows.len())?;
                pending.push(matrix);
                continue;
            }
            column.ty = self.column_type(column.ty)?;
            for row in &mut matrix.rows {
                let last = row.last_mut()?;
                if let Cell::Type(pattern) = *last
                    && self.type_covers(column.ty, pattern)?
                {
                    *last = Cell::Any;
                }
            }
            if matrix.has_total_row() {
                continue;
            }
            if matrix.rows.iter().all(|row| row.last() == Some(&Cell::Any)) {
                for row in &mut matrix.rows {
                    row.pop();
                }
                budget.matrix(matrix.columns.len(), matrix.rows.len())?;
                pending.push(matrix);
                continue;
            }
            if !column.leaf
                && let Some(leaves) = self.sealed_leaves(column.ty, budget)?
            {
                for ty in leaves {
                    // Reserve the entire branch before cloning its rows.
                    budget.matrix(matrix.columns.len().saturating_add(1), matrix.rows.len())?;
                    // Each leaf requires its own independent specialization.
                    let mut branch = matrix.clone();
                    branch.columns.push(Column { ty, leaf: true });
                    pending.push(branch);
                }
            } else {
                pending.push(self.specialize_record(matrix, column.ty, budget)?);
            }
        }
        Some(true)
    }

    fn type_covers(&self, subject: Type<'db>, pattern: Type<'db>) -> Option<bool> {
        let subject = subject.capture_upper_bound(self.db);
        if subject.with_top_nullability(self.db, Nullability::NotNull)
            == pattern.with_top_nullability(self.db, Nullability::NotNull)
        {
            return Some(true);
        }
        if self.preview
            && let TypeKind::Primitive(to) = pattern.kind(self.db)
            && let Some(from) = self.primitive(subject)
        {
            return Some(vlie_inference_bodies::is_unconditionally_exact_primitive(
                from, *to,
            ));
        }
        let covers = match vlie_inference_bodies::is_unconditional_pattern_match(
            self.db, self.view, subject, pattern,
        ) {
            Some(covered) => covered,
            None => {
                let subject =
                    vlie_inference_bodies::parameter_erasure(self.db, self.view, subject)?;
                let pattern =
                    vlie_inference_bodies::parameter_erasure(self.db, self.view, pattern)?;
                if subject.has_error(self.db) || pattern.has_error(self.db) {
                    return None;
                }
                vlie_inference_bodies::SubtypeChecker::new(self.db, self.view)
                    .is_subtype(subject, pattern)
            }
        };
        if !covers
            && let Some(base) = self.class_id(subject)
            && !vlie_inference_bodies::supertypes_resolved(self.db, self.view, base)
        {
            return None;
        }
        Some(covers)
    }

    /// Read a component type variable through its single upper bound. An
    /// intersection requires reasoning over each of its bounds, so an
    /// incomplete or compound bound cannot prove a missing value here.
    fn column_type(&self, ty: Type<'db>) -> Option<Type<'db>> {
        let mut ty = ty.capture_upper_bound(self.db);
        let mut seen = FxHashSet::default();
        while let TypeKind::TypeParam { owner, index } = ty.kind(self.db) {
            if !seen.insert(ty) {
                return None;
            }
            let bounds = vlie_inference_bodies::type_parameter_upper_bounds(
                self.db, self.view, *owner, *index,
            );
            ty = match bounds.as_slice() {
                [upper] => upper.capture_upper_bound(self.db),
                [] => vlie_inference_bodies::parameter_erasure(self.db, self.view, ty)?,
                _ => return None,
            };
        }
        let ty = self.canonical_type(ty);
        (!ty.has_error(self.db) && !matches!(ty.kind(self.db), TypeKind::Intersection(_)))
            .then_some(ty)
    }

    fn primitive(&self, ty: Type<'db>) -> Option<PrimitiveType> {
        match ty.kind(self.db) {
            TypeKind::Primitive(primitive) => Some(*primitive),
            TypeKind::Applied { base, .. } => {
                vlie_inference_bodies::boxed_primitive_of(self.db, self.canonical_id(*base))
            }
            _ => None,
        }
    }

    /// Class identity used for coverage in the switching compilation.
    fn canonical_id(&self, base: TypeId<'db>) -> TypeId<'db> {
        vlie_declaration_index::canonical_in_view(self.db, self.view, base)
    }

    fn class_id(&self, ty: Type<'db>) -> Option<TypeId<'db>> {
        base_type_id(self.db, ty).map(|base| self.canonical_id(base))
    }

    fn canonical_type(&self, ty: Type<'db>) -> Type<'db> {
        vlie_inference_bodies::canonicalize_identities_in_view(self.db, self.view, ty)
    }

    fn nominal(&self, base: TypeId<'db>) -> Type<'db> {
        Type::new(
            self.db,
            TypeKind::Applied {
                base: self.canonical_id(base),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    /// Only complete, abstract sealed hierarchies may be split into their
    /// permitted alternatives. A concrete sealed class itself has values.
    fn sealed_leaves(
        &self,
        selector: Type<'db>,
        budget: &mut CoverageBudget,
    ) -> Option<Option<Vec<Type<'db>>>> {
        let Some(root) = self.class_id(selector) else {
            return Some(None);
        };
        if !self.sealed_classes {
            return Some(None);
        }
        let decl = vlie_declaration_index::type_decl_in(self.db, self.view, root);
        if decl.kind(self.db) == DeclKind::Enum {
            return Some(None);
        }
        let Some((children, complete)) =
            vlie_name_resolution::permitted_subtypes_with_completeness(self.db, root, self.from)
        else {
            return (!decl.modifiers(self.db).is_sealed()).then_some(None);
        };
        if !complete || children.is_empty() {
            return None;
        }
        if !decl.kind(self.db).is_interface_like()
            && !decl.modifiers(self.db).contains(Modifiers::ABSTRACT)
        {
            return Some(None);
        }
        let mut pending = vec![root];
        let mut seen = FxHashSet::default();
        let mut leaves = Vec::new();
        while let Some(base) = pending.pop() {
            budget.charge(1)?;
            if !seen.insert(base) {
                continue;
            }
            let decl = vlie_declaration_index::type_decl_in(self.db, self.view, base);
            if decl.kind(self.db) == DeclKind::Error {
                return None;
            }
            let abstract_type = decl.kind(self.db).is_interface_like()
                || decl.modifiers(self.db).contains(Modifiers::ABSTRACT);
            let permitted = vlie_name_resolution::permitted_subtypes_with_completeness(
                self.db, base, self.from,
            );
            if decl.kind(self.db) == DeclKind::Enum {
                leaves.push(self.nominal(base));
            } else if let Some((children, complete)) = permitted {
                if !complete || children.is_empty() {
                    return None;
                }
                if abstract_type {
                    budget.charge(children.len())?;
                    for child in children {
                        let child = self.canonical_id(child);
                        if vlie_inference_bodies::pattern_subtype_applicable(
                            self.db, self.view, selector, child,
                        )? {
                            pending.push(child);
                        }
                    }
                } else {
                    leaves.push(self.nominal(base));
                }
            } else if decl.modifiers(self.db).is_sealed() {
                return None;
            } else {
                leaves.push(self.nominal(base));
            }
        }
        Some(Some(leaves))
    }

    /// Return the record pattern's components only if it tests the precise
    /// subject class. A record is final, so no other record class can cover
    /// the whole subject of an open column. Like javac's exhaustiveness check,
    /// this compares erasures (base class identity) without re-checking type
    /// arguments.
    fn record_fields(&self, pat: PatId<'db>, subject: Type<'db>) -> Option<Option<&[PatId<'db>]>> {
        let pat_ty = self.pattern_type(pat)?;
        let base = self.class_id(pat_ty)?;
        if self.class_id(subject) != Some(base) {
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

#[cfg(test)]
mod tests;
