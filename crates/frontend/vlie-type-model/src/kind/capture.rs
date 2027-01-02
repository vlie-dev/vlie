// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture conversion's fresh type variables (JLS 5.1.10): what a
//! [`TypeKind::Captured`] stores, and the bounds read from it.

use rustc_hash::{FxHashMap, FxHashSet};

use super::structure::{Rewrite, Search};
use super::{Type, TypeKind};
use crate::InferVarId;
use crate::graph::strongly_connected_components;
use crate::nullability::Nullability;

#[cfg(feature = "test-utils")]
thread_local! {
    /// How many bounds [`Type::capture_group`] rewrote on this thread.
    pub static SETTLED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The bit that sets a capture's self placeholder apart from its class's
/// real type variable of the same index; no class declares this many.
const CAPTURE_SELF: u16 = 0x8000;

/// The capture conversion that minted a [`TypeKind::Captured`]: an
/// expression of a body (ADR-0610), or a conversion within the one
/// invocation whose checking it lives in (ADR-0541).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CaptureSite {
    /// The capture of the type of the expression whose index in its body's
    /// expression arena this is: a variable read, an invocation's result, a
    /// cast's or an assignment's value, or the receiver of a member access
    /// (JLS 6.5.6.1, 15.11.1, 15.12.3). The index is positional, so a body
    /// typed twice mints the same capture, and two expressions' captures
    /// differ.
    Expression(u32),
    /// The capture of the invocation's receiver, which every parameter type
    /// the receiver substitutes shares (JLS 15.12.2.2).
    Receiver,
    /// The capture of a Kotlin extension receiver, keyed by its call in the
    /// body to keep it identical during callback preview and final selection.
    ExtensionReceiver(u32),
    /// The capture of the argument at this index (JLS 15.12.2.2, 18.5.1).
    Argument(u16),
    /// The capture of the return type of the method reference that is the
    /// argument at this index, where the language level captures none: below
    /// Java 26 javac bounds a function type's result by the return type as
    /// declared, and capture happens within subtyping. The type holding this
    /// capture is a wildcard-parameterized one to JLS 18.5.2.1.
    MethodReference(u16),
    /// The capture of an argument belonging to a joined nested invocation,
    /// allocated sequentially within the joint inference session so distinct
    /// joined calls with identical projected argument types never alias.
    JoinedArgument(u32),
    /// The fresh capture an inference variable of a capture bound resolves
    /// to (JLS 18.4).
    Resolution(InferVarId),
}

/// The bounds of the capture of one type parameter, among the captures one
/// conversion makes ([`Type::capture_group`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, salsa::SalsaValue)]
pub struct CaptureBounds<'db> {
    /// The parameter's index in its class.
    pub index: u16,
    /// The capture's upper bound, naming each capture of the conversion by
    /// its placeholder ([`Type::capture_self_placeholder`]).
    pub upper: Type<'db>,
    /// The bound of a `? super` wildcard.
    pub lower: Option<Type<'db>>,
}

impl<'db> TypeKind<'db> {
    /// The bounds a capture stores, its own and those of its siblings, with
    /// placeholders where they name a capture of the group; nothing for any
    /// other kind. What a search through a type's parts visits: it is finite
    /// where the bounds read through [`Type::captured_upper`] are not.
    pub fn capture_bounds(&self) -> impl Iterator<Item = Type<'db>> + '_ {
        let (own, siblings) = match self {
            TypeKind::Captured {
                upper,
                lower,
                siblings,
                ..
            } => (Some((*upper, *lower)), &siblings[..]),
            _ => (None, &[][..]),
        };
        own.into_iter()
            .chain(siblings.iter().map(|s| (s.upper, s.lower)))
            .flat_map(|(upper, lower)| std::iter::once(upper).chain(lower))
    }

    /// This kind with `map` applied to each bound a capture stores
    /// ([`TypeKind::capture_bounds`]), so the captures of one group stay one
    /// group; any other kind as it is.
    pub fn map_capture_bounds(&self, mut map: impl FnMut(Type<'db>) -> Type<'db>) -> Self {
        self.replace_capture_bounds(|bounds| CaptureBounds {
            index: bounds.index,
            upper: map(bounds.upper),
            lower: bounds.lower.map(&mut map),
        })
    }

    /// This kind with the bounds `with` gives for each capture of its group,
    /// its own and those of its siblings; any other kind as it is.
    pub fn replace_capture_bounds(
        &self,
        mut with: impl FnMut(CaptureBounds<'db>) -> CaptureBounds<'db>,
    ) -> Self {
        match self {
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower,
                site,
                siblings,
            } => {
                let own = with(CaptureBounds {
                    index: *index,
                    upper: *upper,
                    lower: *lower,
                });
                TypeKind::Captured {
                    owner: *owner,
                    index: *index,
                    upper: own.upper,
                    lower: own.lower,
                    site: *site,
                    siblings: siblings.iter().map(|s| with(*s)).collect(),
                }
            }
            other => other.clone(),
        }
    }
}

impl<'db> Type<'db> {
    /// This type, or for a capture the upper bound of the capture, repeated
    /// while that bound is a capture itself (javac's `Types.cvarUpperBound`):
    /// the type whose members and class a value of a capture has (JLS 4.9).
    /// The error type for a chain that leads back into itself, which no legal
    /// declaration makes and [`Type::capture_group`] never does.
    pub fn capture_upper_bound(self, db: &'db dyn vlie_salsa::Db) -> Self {
        let mut ty = self;
        let mut seen = Vec::new();
        while let Some(upper) = ty.captured_upper(db) {
            seen.push(ty);
            if seen.contains(&upper) {
                return Type::new_error(db);
            }
            ty = upper;
        }
        ty
    }

    /// The upper bound of a captured variable, with the capture itself and
    /// its siblings in place of the parameters they stand for wherever the
    /// declared bound names those (see [`TypeKind::Captured`]). `None` for
    /// any other type.
    ///
    /// Every capture in it is the one the conversion made, so a bound that
    /// leads back to this capture unfolds for ever. A walk through a type's
    /// structure keeps the captures it is inside of and stops where it meets
    /// one again, or visits [`TypeKind::capture_bounds`] instead.
    pub fn captured_upper(self, db: &'db dyn vlie_salsa::Db) -> Option<Self> {
        let TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            siblings,
            ..
        } = self.kind(db)
        else {
            return None;
        };
        let own = CaptureBounds {
            index: *index,
            upper: *upper,
            lower: *lower,
        };
        let capture = |i: u16| {
            if i == *index {
                Some(self)
            } else {
                self.sibling_capture(db, i, siblings.iter().chain([&own]))
            }
        };
        Some(upper.replace_capture_placeholders(db, *owner, &capture))
    }

    /// The capture of the parameter `index` in the group of this capture
    /// whose bounds are `group`; `None` when the group has no such capture.
    fn sibling_capture<'a>(
        self,
        db: &'db dyn vlie_salsa::Db,
        index: u16,
        group: impl Iterator<Item = &'a CaptureBounds<'db>>,
    ) -> Option<Self>
    where
        'db: 'a,
    {
        let TypeKind::Captured { owner, site, .. } = self.kind(db) else {
            return None;
        };
        let (mut own, mut siblings): (Vec<&CaptureBounds<'db>>, Vec<&CaptureBounds<'db>>) =
            group.partition(|b| b.index == index);
        siblings.sort_unstable_by_key(|b| b.index);
        own.pop().map(|bounds| {
            Self::of_capture_bounds(
                db,
                *owner,
                *site,
                *bounds,
                siblings.into_iter().copied().collect(),
                self.nullability(db),
            )
        })
    }

    fn of_capture_bounds(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        site: CaptureSite,
        bounds: CaptureBounds<'db>,
        siblings: Box<[CaptureBounds<'db>]>,
        nullability: Nullability,
    ) -> Self {
        let CaptureBounds {
            index,
            upper,
            lower,
        } = bounds;
        Type::new(
            db,
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower,
                site,
                siblings,
            },
            nullability,
        )
    }

    /// The captures one conversion at `site` makes for the wildcard
    /// arguments of `owner`, `bounds` in parameter order, in that order. JLS
    /// 5.1.10 puts all the fresh variables into every bound at once, so each
    /// placeholder in `bounds` ([`Type::capture_self_placeholder`]) stands
    /// for the capture of its parameter. A bound that leads back to its own
    /// capture through others makes these siblings (see
    /// [`TypeKind::Captured`]); any other capture a bound names is put in
    /// place of its placeholder.
    ///
    /// A parameter whose bound is itself, directly or through other
    /// parameters (`<A extends B, B extends A>`), is an error (JLS 8.1.2), and
    /// its bound is the error type, as javac's `Check.checkNonCyclic` sets it.
    ///
    /// Every capture of the group has `nullability`, also where it stands in
    /// another capture's bound.
    pub fn capture_group(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        site: CaptureSite,
        bounds: &[CaptureBounds<'db>],
        nullability: Nullability,
    ) -> Vec<Self> {
        let positions = positions_by_index(bounds);
        let bounds = with_cyclic_bounds_unknown(db, owner, bounds, &positions);
        let names: Vec<Vec<usize>> = bounds
            .iter()
            .map(|bound| {
                let mut named = FxHashSet::default();
                for ty in std::iter::once(bound.upper).chain(bound.lower) {
                    ty.find_capture_placeholder(db, owner, |index| {
                        named.extend(positions.get(&index).copied());
                        false
                    });
                }
                named.into_iter().collect()
            })
            .collect();
        // A cycle is one component, and what its bounds name beside it is in
        // the components before it.
        let component = strongly_connected_components(&names);
        let mut cycles: Vec<Vec<usize>> = vec![Vec::new(); bounds.len()];
        for (position, &component) in component.iter().enumerate() {
            cycles[component].push(position);
        }
        let mut captures: Vec<Option<Self>> = vec![None; bounds.len()];
        for cycle in cycles {
            let settled = |index: u16| captures[*positions.get(&index)?];
            let settle = |bound: Self| {
                #[cfg(feature = "test-utils")]
                SETTLED.with(|settled| settled.set(settled.get() + 1));
                bound.replace_capture_placeholders(db, owner, &settled)
            };
            let group: Vec<CaptureBounds<'db>> = cycle
                .iter()
                .map(|&position| CaptureBounds {
                    index: bounds[position].index,
                    upper: settle(bounds[position].upper),
                    lower: bounds[position].lower.map(settle),
                })
                .collect();
            for (own, position) in cycle.into_iter().enumerate() {
                let siblings = group[..own].iter().chain(&group[own + 1..]);
                captures[position] = Some(Self::of_capture_bounds(
                    db,
                    owner,
                    site,
                    group[own],
                    siblings.copied().collect(),
                    nullability,
                ));
            }
        }
        captures.into_iter().flatten().collect()
    }

    /// The placeholder a capture's `upper` holds where the capture of
    /// `owner`'s `index`-th parameter stands for itself (see
    /// [`TypeKind::Captured`]): a type variable of `owner` at an index no
    /// declaration has, so a bound naming `owner`'s real `index`-th
    /// variable, as `M<? extends K>` written inside `M<K>` itself does,
    /// keeps naming it instead of becoming the capture.
    pub fn capture_self_placeholder(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        index: u16,
    ) -> Self {
        Type::new(
            db,
            TypeKind::TypeParam {
                owner,
                index: index | CAPTURE_SELF,
            },
            Nullability::NotNull,
        )
    }

    /// Whether this type is the placeholder
    /// [`Type::capture_self_placeholder`] makes for a capture of one of
    /// `owner`'s parameters, of any index.
    pub fn is_capture_placeholder_of(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
    ) -> bool {
        matches!(
            self.kind(db),
            TypeKind::TypeParam { owner: o, index } if *o == owner && index & CAPTURE_SELF != 0
        )
    }

    /// Decodes a [`TypeKind::TypeParam`] index tagged by
    /// [`Type::capture_self_placeholder`], returning the underlying type
    /// parameter index with the placeholder bit cleared. Returns `None` for an
    /// ordinary type parameter index.
    pub fn decode_capture_placeholder(index: u16) -> Option<u16> {
        (index & CAPTURE_SELF != 0).then_some(index & !CAPTURE_SELF)
    }

    /// This type with each placeholder [`Type::capture_self_placeholder`]
    /// makes for `owner`'s `i`-th parameter replaced by `with(i)`, where
    /// that gives a type, at any depth, and with `null` where the placeholder
    /// has it, as in `T : List<T?>`. The bounds of a capture of another
    /// class are walked too; a capture of `owner`'s own keeps its bounds,
    /// whose placeholder stands for that capture itself. The type itself,
    /// not a rebuilt copy, when no such placeholder occurs in it.
    pub fn replace_capture_placeholders(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        with: &dyn Fn(u16) -> Option<Type<'db>>,
    ) -> Self {
        if !self.find_capture_placeholder(db, owner, |index| with(index).is_some()) {
            return self;
        }
        self.rewrite(
            db,
            |ty| match ty.kind(db) {
                TypeKind::TypeParam { owner: o, index } if *o == owner => {
                    let replacement = Self::decode_capture_placeholder(*index).and_then(with);
                    Rewrite::To(match replacement {
                        Some(with) if ty.nullability(db) == Nullability::Nullable => {
                            with.or_null(db)
                        }
                        Some(with) => with,
                        None => ty,
                    })
                }
                TypeKind::Captured { owner: o, .. } if *o == owner => Rewrite::To(ty),
                _ if ty.has_type_param(db) => Rewrite::Inside,
                _ => Rewrite::To(ty),
            },
            |ty, kind, warning| Type::new_with_warning(db, kind, ty.nullability(db), warning),
        )
    }

    /// Whether `wanted` holds for the parameter index of a placeholder
    /// [`Type::capture_self_placeholder`] makes for `owner`, among those
    /// [`Type::replace_capture_placeholders`] replaces.
    fn find_capture_placeholder(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        mut wanted: impl FnMut(u16) -> bool,
    ) -> bool {
        self.find_part(db, |ty| match ty.kind(db) {
            TypeKind::TypeParam { owner: o, index } if *o == owner => {
                match Self::decode_capture_placeholder(*index) {
                    Some(index) if wanted(index) => Search::Found,
                    _ => Search::Skip,
                }
            }
            TypeKind::Captured { owner: o, .. } if *o == owner => Search::Skip,
            _ if ty.has_type_param(db) => Search::Inside,
            _ => Search::Skip,
        })
    }
}

/// Where the bounds of each parameter stand in `bounds`.
fn positions_by_index(bounds: &[CaptureBounds<'_>]) -> FxHashMap<u16, usize> {
    let indices = bounds.iter().map(|bound| bound.index);
    indices.enumerate().map(|(at, index)| (index, at)).collect()
}

/// `bounds` with the error type for the upper bound of each capture that is
/// its own bound, directly or through the captures its bound is.
fn with_cyclic_bounds_unknown<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    bounds: &[CaptureBounds<'db>],
    positions: &FxHashMap<u16, usize>,
) -> Vec<CaptureBounds<'db>> {
    // The parameters whose captures `ty` is, not those it only names.
    let captures_of = |ty: Type<'db>| -> Vec<usize> {
        let parts = match ty.kind(db) {
            TypeKind::Intersection(parts) => &parts[..],
            _ => &[ty],
        };
        let captures = parts.iter().filter_map(|part| match part.kind(db) {
            TypeKind::TypeParam { owner: o, index } if *o == owner => {
                positions.get(&Type::decode_capture_placeholder(*index)?)
            }
            _ => None,
        });
        captures.copied().collect()
    };
    let is: Vec<Vec<usize>> = bounds.iter().map(|b| captures_of(b.upper)).collect();
    let component = strongly_connected_components(&is);
    let mut sizes = vec![0; bounds.len()];
    for &component in &component {
        sizes[component] += 1;
    }
    bounds
        .iter()
        .enumerate()
        .map(|(at, b)| CaptureBounds {
            upper: if sizes[component[at]] > 1 || is[at].contains(&at) {
                Type::new_error(db)
            } else {
                b.upper
            },
            ..*b
        })
        .collect()
}
