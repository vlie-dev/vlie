// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The body's table of inference variables that carry no bounds: each equals
//! another variable, a type, or nothing yet.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::Db;
use vlie_type_model::{InferTy, InferenceVarId, PrimitiveType, Type};
use vlie_type_views::kotlin_view::{primitive_of, value_type};

/// A node of the union-find forest.
enum Node<'db> {
    /// The representative of its set.
    Root {
        /// An upper bound of the tree's height, for union by rank.
        rank: u8,
        /// The type every variable of the set equals, once one is known.
        /// Never a variable itself.
        equal_to: Option<InferTy<'db>>,
    },
    /// A variable united with the one at this index, whose rank is higher.
    Child(u32),
}

/// Union-find based inference variable table.
///
/// Supports fresh variable allocation, unification with path splitting,
/// and equality constraints (`SPC-0540`).
pub struct InferenceTable<'db> {
    /// Union-find forest. Index = `InferenceVarId.index()`.
    nodes: Vec<Node<'db>>,
    /// The class view literal resolution reads library classes through.
    view: ClassViewKey<'db>,
}

impl<'db> InferenceTable<'db> {
    pub fn new(view: ClassViewKey<'db>) -> Self {
        InferenceTable {
            nodes: Vec::new(),
            view,
        }
    }

    /// Allocate a fresh inference variable.
    pub fn fresh_var(&mut self) -> InferTy<'db> {
        let index = u32::try_from(self.nodes.len()).unwrap_or(u32::MAX);
        self.nodes.push(Node::Root {
            rank: 0,
            equal_to: None,
        });
        InferTy::Var(InferenceVarId::new(index))
    }

    /// The index of the representative of the variable at `index`. Ranks rise
    /// along the parents, so the search ends.
    fn root(&self, mut index: u32) -> u32 {
        while let Some(Node::Child(parent)) = self.nodes.get(index as usize) {
            index = *parent;
        }
        index
    }

    /// [`Self::root`], with each node on the way linked to its grandparent.
    fn split_path(&mut self, mut index: u32) -> u32 {
        while let Some(&Node::Child(parent)) = self.nodes.get(index as usize) {
            if let Some(&Node::Child(grandparent)) = self.nodes.get(parent as usize) {
                self.nodes[index as usize] = Node::Child(grandparent);
            }
            index = parent;
        }
        index
    }

    /// The type that the set of the representative `root` equals.
    fn equality(&self, root: u32) -> Option<&InferTy<'db>> {
        match self.nodes.get(root as usize)? {
            Node::Root { equal_to, .. } => equal_to.as_ref(),
            Node::Child(_) => None,
        }
    }

    /// `ty`, or for a variable the type its set equals, or else the variable
    /// that represents its set.
    pub fn shallow_resolve(&mut self, ty: InferTy<'db>) -> InferTy<'db> {
        let InferTy::Var(id) = ty else {
            return ty;
        };
        let root = self.split_path(id.index());
        self.equality(root)
            .cloned()
            .unwrap_or(InferTy::Var(InferenceVarId::new(root)))
    }

    /// Read-only resolution of `ty` to a concrete [`Type`], without path
    /// compression or mutation. Returns `None` for an unsolved inference
    /// variable.
    pub fn peek_resolved(&self, ty: &InferTy<'db>, db: &'db dyn Db) -> Option<Type<'db>> {
        let known = match ty {
            InferTy::Var(id) => self.equality(self.root(id.index()))?,
            known => known,
        };
        self.default_type(known, db)
    }

    /// The type of `ty` with nothing expected of it: a literal's is the one
    /// its suffix implies. `None` for a variable.
    fn default_type(&self, ty: &InferTy<'db>, db: &'db dyn Db) -> Option<Type<'db>> {
        let primitive = match ty {
            InferTy::Resolved(ty) => return Some(*ty),
            InferTy::Var(_) => return None,
            InferTy::IntLiteral => PrimitiveType::Int,
            InferTy::LongLiteral => PrimitiveType::Long,
            InferTy::FloatLiteral => PrimitiveType::Float,
            InferTy::DoubleLiteral => PrimitiveType::Double,
        };
        Some(value_type(db, self.view, primitive))
    }

    /// Attempt to unify two `InferTy` values. Returns `true` on success,
    /// `false` if the constraint is contradictory or a variable index has not
    /// been allocated by this table. Variable IDs are table-local indexes;
    /// callers must keep each allocated ID with its own table.
    pub fn unify(&mut self, db: &'db dyn Db, a: InferTy<'db>, b: InferTy<'db>) -> bool {
        if [&a, &b]
            .into_iter()
            .any(|ty| matches!(ty, InferTy::Var(id) if id.index() as usize >= self.nodes.len()))
        {
            return false;
        }
        let a = self.shallow_resolve(a);
        let b = self.shallow_resolve(b);
        match (a, b) {
            (InferTy::Var(a), InferTy::Var(b)) => a == b || self.unite(a.index(), b.index()),
            (InferTy::Var(variable), known) | (known, InferTy::Var(variable)) => {
                let Some(Node::Root { equal_to, .. }) =
                    self.nodes.get_mut(variable.index() as usize)
                else {
                    return false;
                };
                *equal_to = Some(known);
                true
            }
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
            (a, b) => a == b,
        }
    }

    /// Joins the sets of two representatives by rank. `false` when one of them
    /// isn't a variable of this table.
    fn unite(&mut self, a: u32, b: u32) -> bool {
        let (Some(&Node::Root { rank: rank_a, .. }), Some(&Node::Root { rank: rank_b, .. })) =
            (self.nodes.get(a as usize), self.nodes.get(b as usize))
        else {
            return false;
        };
        let (child, parent) = if rank_a < rank_b { (a, b) } else { (b, a) };
        self.nodes[child as usize] = Node::Child(parent);
        if rank_a == rank_b
            && let Node::Root { rank, .. } = &mut self.nodes[parent as usize]
        {
            *rank = rank.saturating_add(1);
        }
        true
    }

    /// Whether `ty` is a variable of a set nothing is known of, which
    /// [`Self::resolve_completely`] makes a bare `TypeKind::Error`
    /// (`REQ-2204`).
    pub fn is_wholly_unconstrained(&self, ty: &InferTy<'db>) -> bool {
        matches!(ty, InferTy::Var(id) if self.equality(self.root(id.index())).is_none())
    }

    /// Fully resolve an `InferTy` to a concrete `Type`, applying defaults for
    /// unsolved literals and collapsing unsolved variables to `Error` (`REQ-2204`).
    ///
    /// `expected` is consulted for `IntLiteral`/`DoubleLiteral` (JLS §5.2
    /// constant narrowing/widening). A `long`/`float`-suffixed literal (`1L`,
    /// `1f`) keeps its own suffix-implied type: constant narrowing applies
    /// only to a suffixless `int` literal assigned to `byte`/`short`/`char`.
    pub fn resolve_completely(
        &mut self,
        ty: InferTy<'db>,
        expected: Option<&InferTy<'db>>,
        db: &'db dyn Db,
    ) -> Type<'db> {
        let ty = self.shallow_resolve(ty);
        let fits = |expected| match ty {
            InferTy::IntLiteral => is_integral_type(expected, db),
            InferTy::DoubleLiteral => is_floating_type(expected, db),
            _ => false,
        };
        if let Some(expected) = expected
            && let InferTy::Resolved(expected) = self.shallow_resolve(expected.clone())
            && fits(expected)
        {
            return expected;
        }
        self.default_type(&ty, db)
            .unwrap_or_else(|| Type::new_error(db))
    }
}

fn is_integral_type<'db>(ty: Type<'db>, db: &'db dyn Db) -> bool {
    matches!(
        primitive_of(db, ty),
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
        primitive_of(db, ty),
        Some(PrimitiveType::Float | PrimitiveType::Double)
    )
}
