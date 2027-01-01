// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reference-tracking lattice for Java `this`-escape analysis (`J24011`).
//!
//! Mirrors javac's `ThisEscapeAnalyzer` reference model: each tracked
//! reference records the concrete [`TypeId`](vlie_salsa::TypeId) it is known to hold (when it
//! refers to a class or interface) together with an [`Indirection`] bitset
//! describing whether it refers to the instance under construction directly,
//! via an immediately enclosing outer instance, or indirectly (through an
//! array or deferred lambda/method reference).

use vlie_hir_queries::BindingId;
use vlie_salsa::TypeId;

/// How a tracked reference reaches the instance under construction.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Indirection(u8);

impl Indirection {
    /// Directly references the `this` instance under construction.
    pub(super) const DIRECT: Self = Self(0b001);
    /// References an object whose immediately enclosing instance is `this`.
    pub(super) const OUTER: Self = Self(0b010);
    /// References `this` indirectly (for example via an array or a deferred
    /// lambda or method reference).
    pub(super) const INDIRECT: Self = Self(0b100);
    /// Both direct and indirect (the result of indexing an indirect array).
    pub(super) const DIRECT_AND_INDIRECT: Self = Self(0b101);

    pub(super) fn has_direct(self) -> bool {
        self.0 & Self::DIRECT.0 != 0
    }

    pub(super) fn has_outer(self) -> bool {
        self.0 & Self::OUTER.0 != 0
    }

    pub(super) fn has_indirect(self) -> bool {
        self.0 & Self::INDIRECT.0 != 0
    }

    /// Whether every indirection bit in `self` is [`Indirection::OUTER`].
    pub(super) fn is_only_outer(self) -> bool {
        self.0 == Self::OUTER.0
    }
}

/// One tracked reference value with an optional concrete class/interface type
/// and its [`Indirection`] flags.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct RefVal<'db> {
    pub(super) ty: Option<TypeId<'db>>,
    pub(super) indirection: Indirection,
}

impl<'db> RefVal<'db> {
    pub(super) fn direct(ty: Option<TypeId<'db>>) -> Self {
        Self {
            ty,
            indirection: Indirection::DIRECT,
        }
    }

    pub(super) fn indirect(ty: Option<TypeId<'db>>) -> Self {
        Self {
            ty,
            indirection: Indirection::INDIRECT,
        }
    }

    /// Add one level of outer-instance indirection when constructing an inner,
    /// local, or anonymous class of type `inner_ty`: `DIRECT` becomes `OUTER`,
    /// and deeper indirections are not tracked.
    pub(super) fn to_outer(self, inner_ty: Option<TypeId<'db>>) -> Option<Self> {
        self.indirection.has_direct().then_some(Self {
            ty: inner_ty,
            indirection: Indirection::OUTER,
        })
    }

    /// Peel one level of outer-instance indirection (`Outer.this` or an
    /// unqualified call targeting the enclosing class): `OUTER` becomes
    /// `DIRECT` with `outer_ty`.
    pub(super) fn peel_outer(self, outer_ty: TypeId<'db>) -> Option<Self> {
        self.indirection.has_outer().then_some(Self {
            ty: Some(outer_ty),
            indirection: Indirection::DIRECT,
        })
    }

    /// Add one level of array/container indirection: `DIRECT` and `INDIRECT`
    /// become `INDIRECT`; `OUTER` is dropped.
    pub(super) fn to_indirect(self, ty: Option<TypeId<'db>>) -> Option<Self> {
        (self.indirection.has_direct() || self.indirection.has_indirect()).then_some(Self {
            ty,
            indirection: Indirection::INDIRECT,
        })
    }

    /// Remove one level of array indirection (`arr[i]`): `INDIRECT` becomes
    /// `DIRECT | INDIRECT` (accounting for multi-dimensional arrays); other
    /// indirections are dropped.
    pub(super) fn to_direct(self, elem_ty: Option<TypeId<'db>>) -> Option<Self> {
        self.indirection.has_indirect().then_some(Self {
            ty: elem_ty,
            indirection: Indirection::DIRECT_AND_INDIRECT,
        })
    }
}

/// Active reference state for one body evaluation frame.
///
/// Backed by small deduplicated `Vec`s so iteration order is strictly
/// deterministic and no hash table is allocated per body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RefSet<'db> {
    pub(super) this_refs: Vec<RefVal<'db>>,
    pub(super) var_refs: Vec<(BindingId<'db>, RefVal<'db>)>,
    pub(super) return_refs: Vec<RefVal<'db>>,
    pub(super) yield_refs: Vec<RefVal<'db>>,
}

impl<'db> RefSet<'db> {
    pub(super) fn add_this(&mut self, value: RefVal<'db>) {
        push_unique(&mut self.this_refs, value);
    }

    pub(super) fn add_var(
        &mut self,
        binding: BindingId<'db>,
        values: impl IntoIterator<Item = RefVal<'db>>,
    ) {
        for value in values {
            push_unique(&mut self.var_refs, (binding, value));
        }
    }

    pub(super) fn get_var(&self, binding: BindingId<'db>) -> Vec<RefVal<'db>> {
        self.var_refs
            .iter()
            .filter_map(|&(b, val)| (b == binding).then_some(val))
            .collect()
    }

    pub(super) fn add_returns(&mut self, values: impl IntoIterator<Item = RefVal<'db>>) {
        for value in values {
            push_unique(&mut self.return_refs, value);
        }
    }

    pub(super) fn add_yields(&mut self, values: impl IntoIterator<Item = RefVal<'db>>) {
        for value in values {
            push_unique(&mut self.yield_refs, value);
        }
    }

    /// Map `this_refs` through [`RefVal::peel_outer`] for `outer_ty`.
    pub(super) fn peel_outer(&self, outer_ty: TypeId<'db>) -> Vec<RefVal<'db>> {
        let mut out = Vec::new();
        for &r in &self.this_refs {
            if let Some(mapped) = r.peel_outer(outer_ty) {
                push_unique(&mut out, mapped);
            }
        }
        out
    }

    /// Monotonic element count across all persistent buckets, used as a
    /// fixed-point termination check for loops (references are only added,
    /// never removed, within a loop body).
    pub(super) fn persistent_count(&self) -> (usize, usize, usize, usize) {
        (
            self.this_refs.len(),
            self.var_refs.len(),
            self.return_refs.len(),
            self.yield_refs.len(),
        )
    }

    pub(super) fn is_empty_entry(&self) -> bool {
        self.this_refs.is_empty() && self.var_refs.is_empty()
    }
}

pub(super) fn push_unique<T: PartialEq>(vec: &mut Vec<T>, item: T) {
    if !vec.contains(&item) {
        vec.push(item);
    }
}

pub(super) fn extend_unique<T: PartialEq>(vec: &mut Vec<T>, items: impl IntoIterator<Item = T>) {
    for item in items {
        push_unique(vec, item);
    }
}

/// Set equality over small deduplicated slices without requiring `Ord`.
pub(super) fn same_slice_set<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len() && a.iter().all(|x| b.contains(x))
}
