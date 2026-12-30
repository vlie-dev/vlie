// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Capture conversion's fresh type variables (JLS 5.1.10): what a
//! [`TypeKind::Captured`] stores, and the bounds read from it.

use super::{Type, TypeKind};
use crate::InferVarId;
use crate::nullability::Nullability;
use crate::type_arg::TypeArg;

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
    pub fn capture_group(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        site: CaptureSite,
        bounds: &[CaptureBounds<'db>],
    ) -> Vec<Self> {
        Self::capture_group_with_nullability(db, owner, site, bounds, Nullability::Unknown)
    }

    /// Like [`Type::capture_group`], creating every capture in the group (and
    /// every settled sibling substituted into another capture's bounds) with
    /// `nullability`.
    pub fn capture_group_with_nullability(
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        site: CaptureSite,
        bounds: &[CaptureBounds<'db>],
        nullability: Nullability,
    ) -> Vec<Self> {
        let bounds = with_cyclic_bounds_unknown(db, owner, bounds);
        let count = bounds.len();
        let names = |bound: &CaptureBounds<'db>, index: u16| {
            let replaced = |i: u16| (i == index).then(|| Type::new_error(db));
            std::iter::once(bound.upper)
                .chain(bound.lower)
                .any(|t| t.replace_capture_placeholders(db, owner, &replaced) != t)
        };
        // `reaches[i][j]`: the bounds of `i` lead to `j`, itself included.
        let mut reaches: Vec<Vec<bool>> = bounds
            .iter()
            .enumerate()
            .map(|(i, bound)| {
                (0..count)
                    .map(|j| i == j || names(bound, bounds[j].index))
                    .collect()
            })
            .collect();
        for through in 0..count {
            let onward = reaches[through].clone();
            for row in reaches.iter_mut().filter(|row| row[through]) {
                for (reached, &next) in row.iter_mut().zip(&onward) {
                    *reached |= next;
                }
            }
        }
        // A capture leads to all that one it names leads to, so ordering by
        // how many each reaches puts every capture after those its bounds
        // name, but for the ones of its own cycle, which reach as many.
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by_key(|&i| reaches[i].iter().filter(|&&reached| reached).count());
        let mut captures: Vec<Option<Self>> = vec![None; count];
        for i in order {
            let in_cycle = |j: usize| reaches[i][j] && reaches[j][i];
            let settled = |index: u16| {
                let j = bounds.iter().position(|b| b.index == index)?;
                captures[j].filter(|_| !in_cycle(j))
            };
            let settle = |bound: &CaptureBounds<'db>| CaptureBounds {
                index: bound.index,
                upper: bound
                    .upper
                    .replace_capture_placeholders(db, owner, &settled),
                lower: bound
                    .lower
                    .map(|t| t.replace_capture_placeholders(db, owner, &settled)),
            };
            let own = settle(&bounds[i]);
            let siblings = (0..count)
                .filter(|&j| j != i && in_cycle(j))
                .map(|j| settle(&bounds[j]))
                .collect();
            captures[i] = Some(Self::of_capture_bounds(
                db,
                owner,
                site,
                own,
                siblings,
                nullability,
            ));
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
    /// that gives a type, at any depth. The bounds of a capture of another
    /// class are walked too; a capture of `owner`'s own keeps its bounds,
    /// whose placeholder stands for that capture itself. The type itself,
    /// not a rebuilt copy, when no such placeholder occurs in it.
    pub fn replace_capture_placeholders(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        with: &dyn Fn(u16) -> Option<Type<'db>>,
    ) -> Self {
        let replaced = |o: vlie_salsa::TypeId<'db>, i: u16| {
            o == owner && i & CAPTURE_SELF != 0 && with(i & !CAPTURE_SELF).is_some()
        };
        if !self.mentions_type_param_where(db, &replaced) {
            return self;
        }
        self.replace_placeholders_below(db, owner, with, &replaced)
    }

    /// [`Type::replace_capture_placeholders`] past its one search for a
    /// placeholder: each level tests the flags alone, so a part with no type
    /// parameter is kept as it is, and one with another class's rebuilds to
    /// the same interned type.
    fn replace_placeholders_below(
        self,
        db: &'db dyn vlie_salsa::Db,
        owner: vlie_salsa::TypeId<'db>,
        with: &dyn Fn(u16) -> Option<Type<'db>>,
        replaced: &dyn Fn(vlie_salsa::TypeId<'db>, u16) -> bool,
    ) -> Self {
        if !self.has_type_param(db) {
            return self;
        }
        let recur = |t: Type<'db>| t.replace_placeholders_below(db, owner, with, replaced);
        let kind = match self.kind(db) {
            TypeKind::TypeParam { owner: o, index } if replaced(*o, *index) => {
                return with(index & !CAPTURE_SELF).unwrap_or(self);
            }
            TypeKind::Applied { base, args, outer } => TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|a| match a {
                        TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(recur),
            },
            TypeKind::Array(e) => TypeKind::Array(recur(*e)),
            TypeKind::Intersection(parts) => {
                TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => TypeKind::Function {
                receiver: receiver.map(recur),
                params: params.iter().map(|p| recur(*p)).collect(),
                ret: recur(*ret),
                suspend: *suspend,
            },
            TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                lower: recur(*lower),
                upper: recur(*upper),
            },
            TypeKind::Alias {
                alias_id,
                expansion,
            } => TypeKind::Alias {
                alias_id: *alias_id,
                expansion: recur(*expansion),
            },
            captured @ TypeKind::Captured { owner: o, .. } if *o != owner => {
                captured.map_capture_bounds(recur)
            }
            _ => return self,
        };
        Type::new(db, kind, self.nullability(db))
    }
}

/// `bounds` with the error type for the upper bound of each capture that is
/// its own bound, directly or through the captures its bound is.
fn with_cyclic_bounds_unknown<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    bounds: &[CaptureBounds<'db>],
) -> Vec<CaptureBounds<'db>> {
    // The parameters whose captures `ty` is, not those it only names.
    let captures_of = |ty: Type<'db>| {
        let parts = match ty.kind(db) {
            TypeKind::Intersection(parts) => parts.to_vec(),
            _ => vec![ty],
        };
        parts.into_iter().filter_map(|part| match part.kind(db) {
            TypeKind::TypeParam { owner: o, index } if *o == owner => {
                Type::decode_capture_placeholder(*index)
            }
            _ => None,
        })
    };
    let bounded_by_itself = |index: u16| {
        let mut reached: Vec<u16> = Vec::new();
        let mut pending = vec![index];
        while let Some(at) = pending.pop() {
            let Some(bound) = bounds.iter().find(|b| b.index == at) else {
                continue;
            };
            for next in captures_of(bound.upper) {
                if next == index {
                    return true;
                }
                if !reached.contains(&next) {
                    reached.push(next);
                    pending.push(next);
                }
            }
        }
        false
    };
    bounds
        .iter()
        .map(|b| CaptureBounds {
            upper: if bounded_by_itself(b.index) {
                Type::new_error(db)
            } else {
                b.upper
            },
            ..*b
        })
        .collect()
}

#[cfg(test)]
mod tests;
