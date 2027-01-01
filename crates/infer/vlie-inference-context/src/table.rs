// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Db;
use vlie_type_model::{InferTy, InferenceVarId, PrimitiveType, Type};

/// Data associated with a single inference variable.
#[derive(Clone, Default)]
struct VarData<'db> {
    /// Equality constraint — when set, this variable equals exactly this type.
    equal_to: Option<InferTy<'db>>,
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
/// Supports fresh variable allocation, unification with path splitting,
/// and equality constraints (`SPC-0540`).
pub struct InferenceTable<'db> {
    /// Union-find parent/rank array. Index = `InferenceVarId.index()`.
    nodes: Vec<Node>,
    /// Per-variable bound data, parallel to `nodes`.
    var_data: Vec<VarData<'db>>,
    /// The class view literal resolution reads library classes through.
    view: vlie_declaration_index::ClassViewKey<'db>,
}

impl<'db> InferenceTable<'db> {
    pub fn new(view: vlie_declaration_index::ClassViewKey<'db>) -> Self {
        InferenceTable {
            nodes: Vec::new(),
            var_data: Vec::new(),
            view,
        }
    }

    /// Allocate a fresh inference variable.
    pub fn fresh_var(&mut self) -> InferTy<'db> {
        let index = u32::try_from(self.nodes.len()).unwrap_or(u32::MAX);
        let id = InferenceVarId::new(index);
        self.nodes.push(Node::Root { rank: 0 });
        self.var_data.push(VarData::default());
        InferTy::Var(id)
    }

    /// Find the representative root index for a variable, applying path splitting.
    fn find_root(&mut self, mut idx: u32) -> u32 {
        for _ in 0..=self.nodes.len() {
            match self.nodes.get(idx as usize).cloned() {
                Some(Node::Root { .. }) | None => return idx,
                Some(Node::Child(parent)) => {
                    // Path splitting: point directly to grandparent.
                    let grandparent = match self.nodes.get(parent as usize).cloned() {
                        Some(Node::Child(g)) => g,
                        _ => parent,
                    };
                    self.nodes[idx as usize] = Node::Child(grandparent);
                    idx = grandparent;
                }
            }
        }
        idx
    }

    /// Shallow-resolve an `InferTy`: follow the union-find to the representative,
    /// then check for an equality constraint. Iterative and bounded by the
    /// number of allocated variables so cyclic chains cannot overflow the stack.
    pub fn shallow_resolve(&mut self, mut ty: InferTy<'db>) -> InferTy<'db> {
        for _ in 0..=self.nodes.len() {
            match ty {
                InferTy::Var(id) => {
                    let root = self.find_root(id.index());
                    if let Some(eq) = self
                        .var_data
                        .get(root as usize)
                        .and_then(|d| d.equal_to.clone())
                    {
                        ty = eq;
                    } else {
                        return InferTy::Var(InferenceVarId::new(root));
                    }
                }
                other => return other,
            }
        }
        ty
    }

    /// Read-only resolution of `ty` to a concrete [`Type`], without path
    /// compression or mutation. Returns `None` for an unsolved inference
    /// variable.
    pub fn peek_resolved(&self, ty: &InferTy<'db>, db: &'db dyn Db) -> Option<Type<'db>> {
        let mut current = ty;
        for _ in 0..=self.nodes.len() {
            match current {
                InferTy::Resolved(t) => return Some(*t),
                InferTy::IntLiteral => {
                    return Some(vlie_type_views::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Int,
                    ));
                }
                InferTy::LongLiteral => {
                    return Some(vlie_type_views::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Long,
                    ));
                }
                InferTy::FloatLiteral => {
                    return Some(vlie_type_views::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Float,
                    ));
                }
                InferTy::DoubleLiteral => {
                    return Some(vlie_type_views::kotlin_view::value_type(
                        db,
                        self.view,
                        PrimitiveType::Double,
                    ));
                }
                InferTy::Var(id) => {
                    let mut idx = id.index();
                    for _ in 0..=self.nodes.len() {
                        match self.nodes.get(idx as usize) {
                            Some(Node::Child(parent)) => idx = *parent,
                            _ => break,
                        }
                    }
                    current = self.var_data.get(idx as usize)?.equal_to.as_ref()?;
                }
            }
        }
        None
    }

    /// Attempt to unify two `InferTy` values. Returns `true` on success,
    /// `false` if the constraint is contradictory (two distinct concrete types
    /// or a numeric literal paired with a non-matching concrete type).
    pub fn unify(&mut self, db: &'db dyn Db, a: InferTy<'db>, b: InferTy<'db>) -> bool {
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
                let (Some(Node::Root { rank: rank_a }), Some(Node::Root { rank: rank_b })) = (
                    self.nodes.get(ra as usize).cloned(),
                    self.nodes.get(rb as usize).cloned(),
                ) else {
                    return false;
                };
                if rank_a >= rank_b {
                    self.nodes[rb as usize] = Node::Child(ra);
                    if rank_a == rank_b
                        && let Node::Root { ref mut rank } = self.nodes[ra as usize]
                    {
                        *rank = rank.saturating_add(1);
                    }
                } else {
                    self.nodes[ra as usize] = Node::Child(rb);
                }
                true
            }
            (InferTy::Var(v), concrete) | (concrete, InferTy::Var(v)) => {
                let root = self.find_root(v.index());
                if let Some(data) = self.var_data.get_mut(root as usize) {
                    data.equal_to = Some(concrete);
                    true
                } else {
                    false
                }
            }
            (InferTy::IntLiteral, InferTy::IntLiteral)
            | (InferTy::LongLiteral, InferTy::LongLiteral)
            | (InferTy::FloatLiteral, InferTy::FloatLiteral)
            | (InferTy::DoubleLiteral, InferTy::DoubleLiteral) => true,
            (InferTy::Resolved(ta), InferTy::Resolved(tb)) => ta == tb,
            // A numeric literal unifies only with a resolved type of the
            // matching numeric family — narrowed/widened by `resolve_completely`.
            (InferTy::IntLiteral | InferTy::LongLiteral, InferTy::Resolved(t))
            | (InferTy::Resolved(t), InferTy::IntLiteral | InferTy::LongLiteral) => {
                is_integral_type(t, db)
            }
            (InferTy::FloatLiteral | InferTy::DoubleLiteral, InferTy::Resolved(t))
            | (InferTy::Resolved(t), InferTy::FloatLiteral | InferTy::DoubleLiteral) => {
                is_floating_type(t, db)
            }
            _ => false,
        }
    }

    /// Whether `ty` resolves (after following union-find and any equality
    /// constraint) to a variable that carries no information at all. A variable
    /// in this state never unified with anything, so `resolve_completely` would
    /// fall back to bare `TypeKind::Error` (`REQ-2204`). A non-`Var`
    /// (already-resolved) `InferTy` is never unconstrained in this sense.
    pub fn is_wholly_unconstrained(&mut self, ty: &InferTy<'db>) -> bool {
        match self.shallow_resolve(ty.clone()) {
            InferTy::Var(id) => {
                let root = self.find_root(id.index());
                self.var_data
                    .get(root as usize)
                    .is_some_and(|data| data.equal_to.is_none())
            }
            _ => false,
        }
    }

    /// Fully resolve an `InferTy` to a concrete `Type`, applying defaults for
    /// unsolved literals and collapsing unsolved variables to `Error` (`REQ-2204`).
    ///
    /// `expected` is consulted for `IntLiteral`/`DoubleLiteral` (JLS §5.2
    /// constant narrowing/widening); `LongLiteral`/`FloatLiteral` always
    /// resolve to their own suffix-implied type.
    pub fn resolve_completely(
        &mut self,
        ty: InferTy<'db>,
        expected: Option<&InferTy<'db>>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        match self.shallow_resolve(ty) {
            InferTy::Resolved(t) => t,
            InferTy::Var(_) => Type::new_error(db),
            InferTy::IntLiteral => {
                if let Some(expected) = expected
                    && let InferTy::Resolved(t) = self.shallow_resolve(expected.clone())
                    && is_integral_type(t, db)
                {
                    return t;
                }
                vlie_type_views::kotlin_view::value_type(db, self.view, PrimitiveType::Int)
            }
            // A `long`/`float`-suffixed literal (`1L`, `1f`) is fixed at its
            // own suffix-implied type — unlike an unsuffixed literal, it
            // never narrows/widens to a differently-sized expected type (JLS
            // §5.2's constant-narrowing conversion only applies to a
            // suffixless `int` literal assigned to `byte`/`short`/`char`).
            InferTy::LongLiteral => {
                vlie_type_views::kotlin_view::value_type(db, self.view, PrimitiveType::Long)
            }
            InferTy::FloatLiteral => {
                vlie_type_views::kotlin_view::value_type(db, self.view, PrimitiveType::Float)
            }
            InferTy::DoubleLiteral => {
                if let Some(expected) = expected
                    && let InferTy::Resolved(t) = self.shallow_resolve(expected.clone())
                    && is_floating_type(t, db)
                {
                    return t;
                }
                vlie_type_views::kotlin_view::value_type(db, self.view, PrimitiveType::Double)
            }
        }
    }
}

fn is_integral_type<'db>(ty: Type<'db>, db: &'db dyn Db) -> bool {
    matches!(
        vlie_type_views::kotlin_view::primitive_of(db, ty),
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
        vlie_type_views::kotlin_view::primitive_of(db, ty),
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
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let a = table.fresh_var();
        let b = table.fresh_var();
        assert_ne!(a, b);
    }

    #[test]
    fn unify_two_vars() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let a = table.fresh_var();
        let b = table.fresh_var();
        assert!(table.unify(db.db(), a.clone(), b.clone()));
        let ra = table.shallow_resolve(a);
        let rb = table.shallow_resolve(b);
        assert_eq!(ra, rb);
    }

    #[test]
    fn unify_var_with_concrete() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let v = table.fresh_var();
        let int = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Int));
        assert!(table.unify(db.db(), v.clone(), int.clone()));
        assert_eq!(table.shallow_resolve(v), int);
    }

    #[test]
    fn unify_contradictory_concrete_returns_false() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let v = table.fresh_var();
        let int = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Int));
        let bool_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Boolean));
        assert!(table.unify(db.db(), v.clone(), int));
        assert!(!table.unify(db.db(), v, bool_ty));
    }

    #[test]
    fn unify_rejects_numeric_literal_with_non_matching_type() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let bool_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Boolean));
        let double_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Double));
        let byte_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Byte));
        assert!(!table.unify(db.db(), InferTy::IntLiteral, bool_ty.clone()));
        assert!(!table.unify(db.db(), InferTy::IntLiteral, double_ty.clone()));
        assert!(!table.unify(db.db(), InferTy::DoubleLiteral, bool_ty));
        assert!(!table.unify(db.db(), InferTy::DoubleLiteral, byte_ty.clone()));
        assert!(table.unify(db.db(), InferTy::IntLiteral, byte_ty));
        assert!(table.unify(db.db(), InferTy::DoubleLiteral, double_ty));
    }

    #[test]
    fn peek_resolved_and_unconstrained_follow_union_find_chains() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let a = table.fresh_var();
        let b = table.fresh_var();
        let c = table.fresh_var();
        assert!(table.is_wholly_unconstrained(&a));
        assert!(table.unify(db.db(), a.clone(), b.clone()));
        assert!(table.unify(db.db(), b.clone(), c.clone()));
        assert!(table.is_wholly_unconstrained(&a));
        assert_eq!(table.peek_resolved(&a, db.db()), None);
        let long_ty = Type::new_primitive(db.db(), PrimitiveType::Long);
        assert!(table.unify(db.db(), c, InferTy::Resolved(long_ty)));
        assert!(!table.is_wholly_unconstrained(&a));
        assert_eq!(table.peek_resolved(&a, db.db()), Some(long_ty));
        assert_eq!(
            table.resolve_completely(
                InferTy::IntLiteral,
                Some(&InferTy::Resolved(long_ty)),
                db.db()
            ),
            long_ty
        );
    }

    #[test]
    fn resolve_completely_unsolved_var_gives_error() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let v = table.fresh_var();
        let result = table.resolve_completely(v, None, db.db());
        assert_eq!(result, Type::new_error(db.db()));
    }

    /// What a Kotlin reader's literal of `primitive` is: a class.
    fn kotlin_value(db: &dyn Db, primitive: PrimitiveType) -> Type<'_> {
        let ty = vlie_type_views::kotlin_view::value_type(db, vlie_declaration_index::ClassViewKey::POOL, primitive);
        assert!(matches!(ty.kind(db), vlie_type_model::TypeKind::Applied { .. }));
        ty
    }

    #[test]
    fn resolve_completely_int_literal_defaults_to_int() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::IntLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Int));
    }

    #[test]
    fn resolve_completely_double_literal_defaults_to_double() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::DoubleLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Double));
    }

    #[test]
    fn resolve_completely_long_literal_stays_long() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::LongLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Long));
    }

    #[test]
    fn resolve_completely_float_literal_stays_float() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let result = table.resolve_completely(InferTy::FloatLiteral, None, db.db());
        assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Float));
    }

    #[test]
    fn nullability_preserved_through_resolution() {
        // Primitives can't be Nullable; use null_type (Never?) which is a valid nullable.
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let v = table.fresh_var();
        let nullable = InferTy::Resolved(Type::null_type(db.db()));
        assert!(table.unify(db.db(), v.clone(), nullable.clone()));
        assert_eq!(table.shallow_resolve(v), nullable);
    }

    #[test]
    fn resolve_completely_follows_unified_expected_var() {
        let db = db();
        let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
        let exp_int = table.fresh_var();
        let long_ty = Type::new_primitive(db.db(), PrimitiveType::Long);
        assert!(table.unify(db.db(), exp_int.clone(), InferTy::Resolved(long_ty)));
        assert_eq!(
            table.resolve_completely(InferTy::IntLiteral, Some(&exp_int), db.db()),
            long_ty
        );

        let exp_float = table.fresh_var();
        let float_ty = Type::new_primitive(db.db(), PrimitiveType::Float);
        assert!(table.unify(db.db(), exp_float.clone(), InferTy::Resolved(float_ty)));
        assert_eq!(
            table.resolve_completely(InferTy::DoubleLiteral, Some(&exp_float), db.db()),
            float_ty
        );
    }
}
