// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Db;
use vlie_types::{InferTy, InferenceVarId, PrimitiveType, Type};

/// Data associated with a single inference variable.
#[derive(Clone, Default)]
pub(crate) struct VarData<'db> {
    /// Lower bounds collected on this variable (types that must be subtypes of it).
    pub lower_bounds: Vec<InferTy<'db>>,
    /// Upper bounds collected on this variable (types that must be supertypes of it).
    pub upper_bounds: Vec<InferTy<'db>>,
    /// Equality constraint — when set, this variable equals exactly this type.
    pub equal_to: Option<InferTy<'db>>,
}

/// Union-find node: either a root (stores rank for union by rank) or a child
/// pointing to its parent's index.
#[derive(Clone)]
enum Node {
    Root { rank: u8 },
    Child(u32),
}

/// Union-find based inference variable table.
///
/// Supports fresh variable allocation, unification with path compression,
/// lower/upper bounds and equality constraints.
pub(crate) struct InferenceTable<'db> {
    /// Union-find parent/rank array. Index = `InferenceVarId.index()`.
    nodes: Vec<Node>,
    /// Per-variable bound data, parallel to `nodes`.
    var_data: Vec<VarData<'db>>,
    /// Monotonically increasing counter — always equals `nodes.len()`.
    next_var: u32,
    /// The class view the lub of an unsolved variable's lower bounds reads
    /// library classes through (ADR-0620).
    view: vlie_def::ClassViewKey<'db>,
}

impl<'db> InferenceTable<'db> {
    pub(crate) fn new(view: vlie_def::ClassViewKey<'db>) -> Self {
        InferenceTable {
            nodes: Vec::new(),
            var_data: Vec::new(),
            next_var: 0,
            view,
        }
    }

    /// Allocate a fresh inference variable.
    pub(crate) fn fresh_var(&mut self) -> InferTy<'db> {
        let id = InferenceVarId::new(self.next_var);
        self.next_var += 1;
        self.nodes.push(Node::Root { rank: 0 });
        self.var_data.push(VarData::default());
        InferTy::Var(id)
    }

    /// Find the representative root index for a variable, applying path compression.
    fn find_root(&mut self, mut idx: u32) -> u32 {
        loop {
            match self.nodes[idx as usize].clone() {
                Node::Root { .. } => return idx,
                Node::Child(parent) => {
                    // Path splitting: point directly to grandparent.
                    let grandparent = match self.nodes[parent as usize].clone() {
                        Node::Root { .. } => parent,
                        Node::Child(g) => g,
                    };
                    self.nodes[idx as usize] = Node::Child(grandparent);
                    idx = grandparent;
                }
            }
        }
    }

    /// Find the representative `InferenceVarId` for a variable.
    pub(crate) fn find(&mut self, id: InferenceVarId) -> InferenceVarId {
        InferenceVarId::new(self.find_root(id.index()))
    }

    /// Shallow-resolve an `InferTy`: follow the union-find to the representative,
    /// then check for an equality constraint. Returns the most-resolved form
    /// without recursing into type structure.
    pub(crate) fn shallow_resolve(&mut self, ty: InferTy<'db>) -> InferTy<'db> {
        match ty {
            InferTy::Var(id) => {
                let root = self.find(id);
                if let Some(eq) = self.var_data[root.index() as usize].equal_to.clone() {
                    self.shallow_resolve(eq)
                } else {
                    InferTy::Var(root)
                }
            }
            other => other,
        }
    }

    /// Read-only resolution of `ty` to a concrete [`Type`], without path
    /// compression or mutation. Returns `None` for an unsolved inference
    /// variable.
    pub(crate) fn peek_resolved(&self, ty: &InferTy<'db>, db: &'db dyn Db) -> Option<Type<'db>> {
        let mut current = ty;
        for _ in 0..=self.nodes.len() {
            match current {
                InferTy::Resolved(t) => return Some(*t),
                InferTy::IntLiteral => {
                    return Some(crate::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Int,
                    ));
                }
                InferTy::LongLiteral => {
                    return Some(crate::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Long,
                    ));
                }
                InferTy::FloatLiteral => {
                    return Some(crate::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Float,
                    ));
                }
                InferTy::DoubleLiteral => {
                    return Some(crate::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Double,
                    ));
                }
                InferTy::Var(id) => {
                    let mut idx = id.index();
                    while let Some(Node::Child(parent)) = self.nodes.get(idx as usize) {
                        idx = *parent;
                    }
                    current = self.var_data.get(idx as usize)?.equal_to.as_ref()?;
                }
            }
        }
        None
    }

    /// Attempt to unify two `InferTy` values. Returns `true` on success,
    /// `false` if the constraint is contradictory (two distinct concrete types).
    pub(crate) fn unify(&mut self, a: InferTy<'db>, b: InferTy<'db>) -> bool {
        let a = self.shallow_resolve(a);
        let b = self.shallow_resolve(b);
        match (a, b) {
            (InferTy::Var(va), InferTy::Var(vb)) => {
                let ra = self.find_root(va.index());
                let rb = self.find_root(vb.index());
                if ra == rb {
                    return true;
                }
                // Union by rank.
                let Node::Root { rank: rank_a } = self.nodes[ra as usize] else {
                    unreachable!();
                };
                let Node::Root { rank: rank_b } = self.nodes[rb as usize] else {
                    unreachable!();
                };
                if rank_a >= rank_b {
                    self.nodes[rb as usize] = Node::Child(ra);
                    if rank_a == rank_b
                        && let Node::Root { ref mut rank } = self.nodes[ra as usize]
                    {
                        *rank += 1;
                    }
                    // Merge bounds from rb into ra.
                    let rb_data = self.var_data[rb as usize].clone();
                    self.var_data[ra as usize]
                        .lower_bounds
                        .extend(rb_data.lower_bounds);
                    self.var_data[ra as usize]
                        .upper_bounds
                        .extend(rb_data.upper_bounds);
                    if self.var_data[ra as usize].equal_to.is_none() {
                        self.var_data[ra as usize].equal_to = rb_data.equal_to;
                    }
                } else {
                    self.nodes[ra as usize] = Node::Child(rb);
                    let ra_data = self.var_data[ra as usize].clone();
                    self.var_data[rb as usize]
                        .lower_bounds
                        .extend(ra_data.lower_bounds);
                    self.var_data[rb as usize]
                        .upper_bounds
                        .extend(ra_data.upper_bounds);
                    if self.var_data[rb as usize].equal_to.is_none() {
                        self.var_data[rb as usize].equal_to = ra_data.equal_to;
                    }
                }
                true
            }
            (InferTy::Var(v), concrete) | (concrete, InferTy::Var(v)) => {
                let root = self.find_root(v.index());
                match self.var_data[root as usize].equal_to.clone() {
                    None => {
                        self.var_data[root as usize].equal_to = Some(concrete);
                        true
                    }
                    Some(existing) => existing == concrete,
                }
            }
            (InferTy::IntLiteral, InferTy::IntLiteral)
            | (InferTy::LongLiteral, InferTy::LongLiteral)
            | (InferTy::FloatLiteral, InferTy::FloatLiteral)
            | (InferTy::DoubleLiteral, InferTy::DoubleLiteral) => true,
            (InferTy::Resolved(ta), InferTy::Resolved(tb)) => ta == tb,
            // A numeric literal is compatible with any resolved integral/
            // floating type — narrowed/widened to it by `resolve_completely`.
            (InferTy::IntLiteral | InferTy::LongLiteral, InferTy::Resolved(_))
            | (InferTy::Resolved(_), InferTy::IntLiteral | InferTy::LongLiteral)
            | (InferTy::FloatLiteral | InferTy::DoubleLiteral, InferTy::Resolved(_))
            | (InferTy::Resolved(_), InferTy::FloatLiteral | InferTy::DoubleLiteral) => true,
            _ => false,
        }
    }

    /// Whether `ty` resolves (after following union-find and any equality
    /// constraint) to a variable that carries no information at all — no
    /// equality constraint, no lower bound, no upper bound. A variable in this
    /// state never unified with anything and never received a constraint from
    /// an argument or expected type, so `resolve_completely` would fall back to
    /// bare `TypeKind::Error` for it. A non-`Var` (already-resolved) `InferTy`
    /// is never "unconstrained" in this sense.
    pub(crate) fn is_wholly_unconstrained(&mut self, ty: &InferTy<'db>) -> bool {
        match self.shallow_resolve(ty.clone()) {
            InferTy::Var(id) => {
                let root = self.find_root(id.index());
                let data = &self.var_data[root as usize];
                data.equal_to.is_none()
                    && data.lower_bounds.is_empty()
                    && data.upper_bounds.is_empty()
            }
            _ => false,
        }
    }

    /// Fully resolve an `InferTy` to a concrete `Type`, applying defaults for
    /// unsolved literals and collapsing unsolved variables to `Error`.
    ///
    /// Error recovery: if a `Var` is unsolved but has lower bounds, use the
    /// LUB of those bounds rather than `Error`. This avoids cascading errors
    /// when one inference site fails to propagate a type to another.
    ///
    /// `expected` is consulted for `IntLiteral`/`DoubleLiteral` (JLS §5.2
    /// constant narrowing/widening); `LongLiteral`/`FloatLiteral` always
    /// resolve to their own suffix-implied type.
    pub(crate) fn resolve_completely(
        &mut self,
        ty: InferTy<'db>,
        expected: Option<&InferTy<'db>>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        match self.shallow_resolve(ty) {
            InferTy::Resolved(t) => t,
            InferTy::Var(id) => {
                // Error recovery: try lower bounds before falling back to Error.
                let root = self.find_root(id.index());
                let bounds = self.var_data[root as usize].lower_bounds.clone();
                if bounds.is_empty() {
                    return Type::new_error(db);
                }
                // LUB of all lower bounds.
                let mut result = Type::new_error(db);
                for bound in bounds {
                    let bound_ty = self.resolve_completely(bound, None, db);
                    if matches!(result.kind(db), vlie_types::TypeKind::Error) {
                        result = bound_ty;
                    } else {
                        let mut checker =
                            crate::subtype_checker::SubtypeChecker::new(db, self.view);
                        result = checker.common_supertype(result, bound_ty);
                    }
                }
                result
            }
            InferTy::IntLiteral => {
                if let Some(InferTy::Resolved(t)) = expected
                    && is_integral_type(*t, db)
                {
                    return *t;
                }
                crate::kotlin_view::value_type(db, self.view, PrimitiveType::Int)
            }
            // A `long`/`float`-suffixed literal (`1L`, `1f`) is fixed at its
            // own suffix-implied type — unlike an unsuffixed literal, it
            // never narrows/widens to a differently-sized expected type (JLS
            // §5.2's constant-narrowing conversion only applies to a
            // suffixless `int` literal assigned to `byte`/`short`/`char`).
            InferTy::LongLiteral => {
                crate::kotlin_view::value_type(db, self.view, PrimitiveType::Long)
            }
            InferTy::FloatLiteral => {
                crate::kotlin_view::value_type(db, self.view, PrimitiveType::Float)
            }
            InferTy::DoubleLiteral => {
                if let Some(InferTy::Resolved(t)) = expected
                    && is_floating_type(*t, db)
                {
                    return *t;
                }
                crate::kotlin_view::value_type(db, self.view, PrimitiveType::Double)
            }
        }
    }
}

fn is_integral_type<'db>(ty: Type<'db>, db: &'db dyn Db) -> bool {
    matches!(
        crate::kotlin_view::primitive_of(db, ty),
        Some(
            PrimitiveType::Byte
                | PrimitiveType::Short
                | PrimitiveType::Int
                | PrimitiveType::Long
                | PrimitiveType::Char
        )
    )
}

fn is_floating_type<'db>(ty: Type<'db>, db: &'db dyn Db) -> bool {
    matches!(
        crate::kotlin_view::primitive_of(db, ty),
        Some(PrimitiveType::Float | PrimitiveType::Double)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn db() -> TestDb {
        TestDb::default()
    }

    #[test]
    fn fresh_var_produces_distinct_ids() {
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let a = table.fresh_var();
        let b = table.fresh_var();
        assert_ne!(a, b);
    }

    #[test]
    fn unify_two_vars() {
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let a = table.fresh_var();
        let b = table.fresh_var();
        assert!(table.unify(a.clone(), b.clone()));
        let ra = table.shallow_resolve(a);
        let rb = table.shallow_resolve(b);
        assert_eq!(ra, rb);
    }

    #[test]
    fn unify_var_with_concrete() {
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let v = table.fresh_var();
        let int = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Int));
        assert!(table.unify(v.clone(), int.clone()));
        assert_eq!(table.shallow_resolve(v), int);
    }

    #[test]
    fn unify_contradictory_concrete_returns_false() {
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let v = table.fresh_var();
        let int = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Int));
        let bool_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Boolean));
        assert!(table.unify(v.clone(), int));
        assert!(!table.unify(v, bool_ty));
    }

    #[test]
    fn resolve_completely_unsolved_var_gives_error() {
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let v = table.fresh_var();
        let result = table.resolve_completely(v, None, db.db());
        assert_eq!(result, Type::new_error(db.db()));
    }

    /// What a Kotlin reader's literal of `primitive` is: a class.
    fn kotlin_value(db: &dyn Db, primitive: PrimitiveType) -> Type<'_> {
        let ty = crate::kotlin_view::value_type(db, vlie_def::ClassViewKey::POOL, primitive);
        assert!(matches!(ty.kind(db), vlie_types::TypeKind::Applied { .. }));
        ty
    }

    #[test]
    fn resolve_completely_int_literal_defaults_to_int() {
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::IntLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Int));
    }

    #[test]
    fn resolve_completely_double_literal_defaults_to_double() {
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::DoubleLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Double));
    }

    #[test]
    fn resolve_completely_long_literal_stays_long() {
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::LongLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Long));
    }

    #[test]
    fn resolve_completely_float_literal_stays_float() {
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::FloatLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Float));
    }

    #[test]
    fn nullability_preserved_through_resolution() {
        // Primitives can't be Nullable; use null_type (Never?) which is a valid nullable.
        let db = db();
        let mut table = InferenceTable::new(vlie_def::ClassViewKey::POOL);
        let v = table.fresh_var();
        let nullable = InferTy::Resolved(Type::null_type(db.db()));
        assert!(table.unify(v.clone(), nullable.clone()));
        assert_eq!(table.shallow_resolve(v), nullable);
    }
}
