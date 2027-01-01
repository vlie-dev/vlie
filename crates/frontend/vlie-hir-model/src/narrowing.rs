// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The places a smart cast refines and the facts it holds about them.

use vlie_type_model::Type;

use crate::{BindingId, FunctionLoc, MemberId, ParameterlessLambda, ScopeIdx};

/// One value a `when` subject can have, named apart from any body, so that
/// a fact about it holds in the bodies of local classes too.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum WhenCase<'db> {
    Boolean(bool),
    Null,
    /// An object, or a class of a sealed hierarchy.
    Class(vlie_salsa::TypeId<'db>),
    Enum(MemberId<'db>),
}

/// One fact a type test or a null check establishes about a place.
#[derive(Clone, Debug, PartialEq)]
pub enum Narrowing<'db> {
    /// The place was proven to hold an instance of this type (`is T`).
    IsType(Type<'db>),
    /// The type test excluded this type on this path.
    IsNotType(Type<'db>),
    /// The place was proven unequal to this value. It casts nothing; a
    /// `when` needs no branch for the value.
    NotEqualTo(WhenCase<'db>),
    /// The place was proven non-null.
    NotNull,
    /// The place was proven null, which leaves its type as it is.
    Null,
}

/// Which receiver a narrowed property belongs to.
///
/// Two receivers of the same class — such as nested `with(a) { with(b) { ... } }`
/// or an extension `fun P.ext(b: P) { with(b) { ... } }` — can refer to
/// different objects, so facts about one never carry over to another.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropertyReceiver<'db> {
    /// A class dispatch receiver (`this`, `this@Class`, or an enclosing class).
    Dispatch(vlie_salsa::TypeId<'db>),
    /// The written name of a classifier as a static qualifier. A class
    /// name reaching its companion and the companion's own name are
    /// different data-flow receivers in Kotlin.
    Classifier(vlie_salsa::TypeId<'db>),
    /// The extension receiver of a Kotlin function or property body.
    Extension(FunctionLoc<'db>),
    /// The implicit receiver of a Kotlin function literal (`scope` in `owner`).
    Lambda {
        /// The body declaring the function literal.
        owner: FunctionLoc<'db>,
        /// The `ScopeKind::Lambda` scope of that literal.
        scope: ScopeIdx<'db>,
    },
}

/// The non-qualified root place of a [`NarrowTarget::Qualified`] chain.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NarrowRoot<'db> {
    /// A local of the body under inference.
    Local(BindingId<'db>),
    /// A local of `owner`, the body around the class the body under
    /// inference is a member of.
    Captured {
        /// The body that declares the local.
        owner: FunctionLoc<'db>,
        /// The local in that body.
        binding: BindingId<'db>,
    },
    /// The implicit parameter `it` of a Kotlin lambda.
    ImplicitIt(ParameterlessLambda<'db>),
    /// A property on a specific receiver.
    Property {
        /// Which receiver holds the property.
        receiver: PropertyReceiver<'db>,
        /// The property's name.
        name: smol_str::SmolStr,
    },
    /// The receiver itself, read as `this` or a classifier name.
    Receiver(PropertyReceiver<'db>),
}
/// A place whose type a [`Narrowing`] refines.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum NarrowTarget<'db> {
    /// A local of the body under inference.
    Local(BindingId<'db>),
    /// A local of `owner`, the body around the class the body under
    /// inference is a member of.
    Captured {
        /// The body that declares the local.
        owner: FunctionLoc<'db>,
        /// The local in that body.
        binding: BindingId<'db>,
    },
    /// The implicit parameter `it` of a Kotlin lambda.
    ImplicitIt(ParameterlessLambda<'db>),
    /// A property, whose name identifies one slot only within a specific
    /// receiver.
    Property {
        /// Which receiver holds the property.
        receiver: PropertyReceiver<'db>,
        /// The property's name.
        name: smol_str::SmolStr,
    },
    /// A receiver itself, including `this` and classifier qualifiers.
    /// No write changes it.
    Receiver(PropertyReceiver<'db>),
    /// A property read through a flat root place and non-empty property
    /// segment chain, as `a.b` or `this.a.b.c` reads one. Storing the segments
    /// flat keeps `Clone`, `Eq`, `Hash`, `Debug`, and `Drop` non-recursive for
    /// arbitrarily long chains (`REQ-9889`).
    Qualified {
        /// The non-qualified place the chain starts from.
        root: Box<NarrowRoot<'db>>,
        /// One or more property names read in order from `root`.
        segments: Box<[smol_str::SmolStr]>,
    },
}

impl<'db> NarrowTarget<'db> {
    /// Build a target reading `extra` property segments off `base`. When
    /// `extra` is empty, returns `base` unchanged.
    pub fn qualified(
        base: NarrowTarget<'db>,
        extra: impl IntoIterator<Item = smol_str::SmolStr>,
    ) -> NarrowTarget<'db> {
        let mut iter = extra.into_iter().peekable();
        if iter.peek().is_none() {
            return base;
        }
        // An implicit receiver's first property is the same place as a
        // written `this.name` or an unqualified reference to `name`.
        let base = match base {
            NarrowTarget::Receiver(receiver) => {
                let Some(name) = iter.next() else {
                    return base;
                };
                NarrowTarget::Property { receiver, name }
            }
            base => base,
        };
        if iter.peek().is_none() {
            return base;
        }
        match base.try_into_root() {
            Err((root, segments)) => {
                let mut combined = segments.into_vec();
                combined.extend(iter);
                NarrowTarget::Qualified {
                    root,
                    segments: combined.into_boxed_slice(),
                }
            }
            Ok(root) => NarrowTarget::Qualified {
                root: Box::new(root),
                segments: iter.collect::<Vec<_>>().into_boxed_slice(),
            },
        }
    }

    fn try_into_root(
        self,
    ) -> Result<NarrowRoot<'db>, (Box<NarrowRoot<'db>>, Box<[smol_str::SmolStr]>)> {
        match self {
            NarrowTarget::Local(b) => Ok(NarrowRoot::Local(b)),
            NarrowTarget::Captured { owner, binding } => {
                Ok(NarrowRoot::Captured { owner, binding })
            }
            NarrowTarget::ImplicitIt(it) => Ok(NarrowRoot::ImplicitIt(it)),
            NarrowTarget::Property { receiver, name } => {
                Ok(NarrowRoot::Property { receiver, name })
            }
            NarrowTarget::Receiver(receiver) => Ok(NarrowRoot::Receiver(receiver)),
            NarrowTarget::Qualified { root, segments } => Err((root, segments)),
        }
    }

    /// Reconstruct a non-qualified [`NarrowTarget`] from a [`NarrowRoot`].
    pub fn from_root(root: NarrowRoot<'db>) -> NarrowTarget<'db> {
        match root {
            NarrowRoot::Local(b) => NarrowTarget::Local(b),
            NarrowRoot::Captured { owner, binding } => NarrowTarget::Captured { owner, binding },
            NarrowRoot::ImplicitIt(it) => NarrowTarget::ImplicitIt(it),
            NarrowRoot::Property { receiver, name } => NarrowTarget::Property { receiver, name },
            NarrowRoot::Receiver(receiver) => NarrowTarget::Receiver(receiver),
        }
    }

    /// Borrow the root and trailing segments of this target without allocating.
    fn root_matches(&self, other: &NarrowTarget<'db>) -> bool {
        match (self, other) {
            (NarrowTarget::Local(a), NarrowTarget::Local(b)) => a == b,
            (
                NarrowTarget::Captured {
                    owner: ao,
                    binding: ab,
                },
                NarrowTarget::Captured {
                    owner: bo,
                    binding: bb,
                },
            ) => ao == bo && ab == bb,
            (NarrowTarget::ImplicitIt(a), NarrowTarget::ImplicitIt(b)) => a == b,
            (
                NarrowTarget::Property {
                    receiver: ar,
                    name: an,
                },
                NarrowTarget::Property {
                    receiver: br,
                    name: bn,
                },
            ) => ar == br && an == bn,
            (NarrowTarget::Receiver(a), NarrowTarget::Receiver(b)) => a == b,
            (NarrowTarget::Qualified { root: a, .. }, NarrowTarget::Qualified { root: b, .. }) => {
                a == b
            }
            (NarrowTarget::Qualified { root, .. }, non_qualified)
            | (non_qualified, NarrowTarget::Qualified { root, .. }) => {
                root_equals_target(root, non_qualified)
            }
            _ => false,
        }
    }

    /// The trailing property segments of a qualified place, or empty for a
    /// non-qualified root place.
    pub fn segments(&self) -> &[smol_str::SmolStr] {
        match self {
            NarrowTarget::Qualified { segments, .. } => segments,
            _ => &[],
        }
    }

    /// Whether this place is `other` or is read through it, so that a write
    /// to `other` changes it.
    pub fn is_within(&self, other: &NarrowTarget<'db>) -> bool {
        self.suffix_after(other).is_some()
    }

    /// The number of property reads from a local or implicit receiver.
    pub fn path_len(&self) -> usize {
        self.segments().len() + usize::from(self.property_root().is_some())
    }

    /// Read the same trailing properties on a replacement of `prefix`.
    /// A property on `this` includes its name when the prefix is the
    /// receiver, even though its canonical root is a `Property`.
    pub fn replace_prefix(&self, prefix: &Self, replacement: Self) -> Option<Self> {
        let (first, rest) = self.suffix_after(prefix)?;
        Some(Self::qualified(
            replacement,
            first.into_iter().chain(rest).cloned(),
        ))
    }

    fn property_root(&self) -> Option<(PropertyReceiver<'db>, &smol_str::SmolStr)> {
        match self {
            NarrowTarget::Property { receiver, name } => Some((*receiver, name)),
            NarrowTarget::Qualified { root, .. } => match root.as_ref() {
                NarrowRoot::Property { receiver, name } => Some((*receiver, name)),
                _ => None,
            },
            _ => None,
        }
    }

    fn suffix_after<'a>(
        &'a self,
        prefix: &Self,
    ) -> Option<(Option<&'a smol_str::SmolStr>, &'a [smol_str::SmolStr])> {
        if let NarrowTarget::Receiver(receiver) = prefix
            && let Some((owner, name)) = self.property_root()
            && *receiver == owner
        {
            return Some((Some(name), self.segments()));
        }
        if !self.root_matches(prefix) {
            return None;
        }
        Some((None, self.segments().strip_prefix(prefix.segments())?))
    }

    /// The local binding this place starts at, if its root is
    /// [`NarrowRoot::Local`].
    pub fn root_local(&self) -> Option<BindingId<'db>> {
        match self {
            NarrowTarget::Local(local) => Some(*local),
            NarrowTarget::Qualified { root, .. } => match root.as_ref() {
                NarrowRoot::Local(local) => Some(*local),
                _ => None,
            },
            _ => None,
        }
    }

    /// This place read through `map(root)` in place of its root, or `None`
    /// when `map` gives none.
    pub fn map_root(
        &self,
        map: impl FnOnce(&NarrowRoot<'db>) -> Option<NarrowRoot<'db>>,
    ) -> Option<NarrowTarget<'db>> {
        match self {
            NarrowTarget::Qualified { root, segments } => {
                let mapped = map(root)?;
                Some(Self::qualified(
                    Self::from_root(mapped),
                    segments.iter().cloned(),
                ))
            }
            non_qualified => {
                let root = non_qualified.clone().try_into_root().ok()?;
                map(&root).map(NarrowTarget::from_root)
            }
        }
    }
}

fn root_equals_target<'db>(root: &NarrowRoot<'db>, target: &NarrowTarget<'db>) -> bool {
    match (root, target) {
        (NarrowRoot::Local(a), NarrowTarget::Local(b)) => a == b,
        (
            NarrowRoot::Captured {
                owner: ao,
                binding: ab,
            },
            NarrowTarget::Captured {
                owner: bo,
                binding: bb,
            },
        ) => ao == bo && ab == bb,
        (NarrowRoot::ImplicitIt(a), NarrowTarget::ImplicitIt(b)) => a == b,
        (
            NarrowRoot::Property {
                receiver: ar,
                name: an,
            },
            NarrowTarget::Property {
                receiver: br,
                name: bn,
            },
        ) => ar == br && an == bn,
        (NarrowRoot::Receiver(a), NarrowTarget::Receiver(b)) => a == b,
        _ => false,
    }
}

/// The facts that hold at one point of a body.
pub type Facts<'db> = Box<[(NarrowTarget<'db>, Narrowing<'db>)]>;

/// Directed copies of a value, in the order they were established.
pub type ValueAliases<'db> = Box<[(NarrowTarget<'db>, NarrowTarget<'db>)]>;

#[cfg(test)]
mod tests {
    use la_arena::{Idx, RawIdx};
    use smol_str::SmolStr;
    use vlie_core::FileId;
    use vlie_declaration_types::ItemLoc;
    use vlie_salsa::VlieDatabase;

    use crate::{FunctionLoc, NarrowRoot, NarrowTarget, PropertyReceiver};

    #[test]
    fn narrowing_qualified_and_map_root_canonicalize_consistently() {
        let db = VlieDatabase::new();
        let func = FunctionLoc::of_member(&db, FileId::new(1), ItemLoc::top_level(0), 0);
        let recv = PropertyReceiver::Extension(func);
        let b0 = Idx::from_raw(RawIdx::from_u32(0));
        let b1 = Idx::from_raw(RawIdx::from_u32(1));

        let via_qualified = NarrowTarget::qualified(
            NarrowTarget::Receiver(recv),
            [SmolStr::new_inline("a"), SmolStr::new_inline("b")],
        );
        let via_map_root = NarrowTarget::qualified(
            NarrowTarget::Local(b0),
            [SmolStr::new_inline("a"), SmolStr::new_inline("b")],
        )
        .map_root(|_| Some(NarrowRoot::Receiver(recv)))
        .expect("mapped root");
        assert_eq!(via_qualified, via_map_root);
        assert_eq!(
            via_qualified,
            NarrowTarget::Qualified {
                root: Box::new(NarrowRoot::Property {
                    receiver: recv,
                    name: SmolStr::new_inline("a"),
                }),
                segments: Box::new([SmolStr::new_inline("b")]),
            }
        );

        assert_eq!(
            NarrowTarget::Local(b0).map_root(|_| Some(NarrowRoot::Local(b1))),
            Some(NarrowTarget::Local(b1))
        );
        assert_eq!(NarrowTarget::Local(b0).map_root(|_| None), None);
        assert_eq!(
            NarrowTarget::qualified(NarrowTarget::Local(b0), std::iter::empty()),
            NarrowTarget::Local(b0)
        );
    }
}
