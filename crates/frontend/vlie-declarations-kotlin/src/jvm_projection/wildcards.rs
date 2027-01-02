// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which type arguments of a projected signature are wildcards: kotlinc's
//! `TypeMappingMode`, with `@JvmWildcard`, `@JvmSuppressWildcards` and the
//! declaration-site variance of the built-in types.

use vlie_item_tree::item_tree::{Annotation, Name, TypeParam, TypeRef, WildcardBound};

/// How kotlinc maps a type: whether a type argument becomes the wildcard of
/// its parameter's declaration-site variance, `List<? extends Number>` for
/// `List<Number>`, and how the types inside an argument are mapped.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum WildcardPolicy {
    /// A parameter, which takes a wildcard unless it would say nothing: a
    /// final class has no subtype, and `Any` no supertype.
    Parameter,
    /// A result, which Java reads best without wildcards.
    Return,
    /// What a contravariant argument of a result holds, mapped as a
    /// parameter's type is, whatever it holds in turn.
    Contravariant,
    /// A supertype clause, whose own arguments can't be wildcards (JLS 8.1.4).
    Supertype,
    /// Every wildcard: a type parameter's bound, or a type under
    /// `@JvmSuppressWildcards(false)`.
    Always,
    /// No wildcard: a type under `@JvmSuppressWildcards`.
    Never,
}

impl WildcardPolicy {
    /// The policy `@JvmSuppressWildcards` among `annotations` states, which
    /// holds for everything inside what it annotates.
    pub(super) fn written(annotations: &[Annotation]) -> Option<Self> {
        jvm_suppress_wildcards(annotations).map(
            |suppress| {
                if suppress { Self::Never } else { Self::Always }
            },
        )
    }

    /// The policy for what an argument holds, `variance` being the
    /// argument's: its parameter's own, or the projection's.
    pub(super) fn inside(self, variance: Option<WildcardBound>) -> Self {
        match (self, variance) {
            (Self::Parameter, None) => Self::Return,
            (Self::Return, Some(WildcardBound::Super)) => Self::Contravariant,
            (Self::Supertype, _) => Self::Always,
            (policy, _) => policy,
        }
    }

    /// Whether an argument takes no wildcard of its parameter's variance.
    fn skips(self) -> bool {
        matches!(self, Self::Return | Self::Supertype | Self::Never)
    }

    /// Whether an argument takes none where the wildcard would allow no
    /// further type.
    fn skips_most_precise(self) -> bool {
        matches!(self, Self::Parameter | Self::Contravariant)
    }
}

/// The variance of an argument projected as `projection` for a parameter
/// declared with `variance`.
pub(super) fn effective_variance(
    variance: Option<WildcardBound>,
    projection: Option<WildcardBound>,
) -> Option<WildcardBound> {
    match (variance, projection) {
        (None, written) | (written, None) => written,
        (Some(declared), Some(written)) if declared == written => Some(declared),
        // `Consumer<out T>` can give nothing to its parameter.
        _ => Some(WildcardBound::Extends),
    }
}

/// A type argument as Kotlin writes it, its projection and annotations apart
/// from its type.
pub(super) struct Argument<'a> {
    /// `out` or `in`, when it is written.
    pub(super) projection: Option<WildcardBound>,
    pub(super) ty: &'a TypeRef,
    suppress: Option<bool>,
    wildcard: bool,
}

impl<'a> Argument<'a> {
    /// `ty` as an argument with no projection and no annotation of its own.
    pub(super) fn plain(ty: &'a TypeRef) -> Self {
        Argument {
            projection: None,
            ty,
            suppress: None,
            wildcard: false,
        }
    }

    /// The argument `written`, or `None` for a star projection.
    pub(super) fn of(written: &'a TypeRef) -> Option<Self> {
        let mut argument = Self::plain(written);
        loop {
            match argument.ty {
                TypeRef::Annotated {
                    annotations, inner, ..
                } => {
                    argument.suppress = argument
                        .suppress
                        .or_else(|| jvm_suppress_wildcards(annotations));
                    argument.wildcard |=
                        annotations.iter().any(|a| a.simple_name_is("JvmWildcard"));
                    argument.ty = inner;
                }
                TypeRef::Wildcard {
                    bound: Some((bound, inner)),
                } => {
                    argument.projection = Some(*bound);
                    argument.ty = inner;
                }
                TypeRef::Wildcard { bound: None } => return None,
                _ => return Some(argument),
            }
        }
    }

    /// The wildcard the argument is, for a parameter declared with `variance`
    /// of a type `policy` maps, and the policy for what the argument holds.
    /// `is_most_precise` tells whether a wildcard would allow no further type.
    pub(super) fn wildcard(
        &self,
        policy: WildcardPolicy,
        variance: Option<WildcardBound>,
        is_most_precise: impl FnOnce(WildcardBound) -> bool,
    ) -> (Option<WildcardBound>, WildcardPolicy) {
        let (own, inside) = match self.suppress {
            Some(true) => (WildcardPolicy::Never, WildcardPolicy::Never),
            Some(false) => (WildcardPolicy::Always, WildcardPolicy::Always),
            None if self.wildcard => (WildcardPolicy::Always, policy),
            None => (
                policy,
                policy.inside(effective_variance(variance, self.projection)),
            ),
        };
        let bound = match variance {
            None => self.projection,
            Some(_) if own.skips() => None,
            Some(declared) => {
                let effective = effective_variance(variance, self.projection);
                let skipped = effective == Some(declared)
                    && own.skips_most_precise()
                    && is_most_precise(declared);
                effective.filter(|_| !skipped)
            }
        };
        (bound, inside)
    }
}

/// Lexical naming scope passed through JVM type projection.
pub(super) struct MappingScope<'a> {
    pub(super) class_scope: &'a [Name],
    pub(super) in_header: bool,
    pub(super) type_params: &'a [TypeParam],
}

impl MappingScope<'_> {
    /// The type parameter `name` names, the innermost one.
    pub(super) fn type_param(&self, name: &Name) -> Option<&TypeParam> {
        self.type_params.iter().rev().find(|tp| tp.name == *name)
    }
}

fn jvm_suppress_wildcards(annotations: &[Annotation]) -> Option<bool> {
    let ann = annotations
        .iter()
        .find(|a| a.simple_name_is("JvmSuppressWildcards"))?;
    Some(
        ann.arguments
            .first()
            .and_then(|arg| arg.boolean)
            .unwrap_or(true),
    )
}

/// Declaration-site variance of Kotlin built-in types whose JVM representations
/// map to Java interfaces (which do not carry Kotlin declaration-site variance).
pub(super) fn builtin_variance(owner: &str, index: usize) -> Option<WildcardBound> {
    match (owner, index) {
        (
            "kotlin.collections.List"
            | "kotlin.collections.Set"
            | "kotlin.collections.Collection"
            | "kotlin.collections.Iterable"
            | "kotlin.collections.MutableIterable"
            | "kotlin.collections.Iterator"
            | "kotlin.collections.MutableIterator"
            | "kotlin.collections.ListIterator",
            0,
        )
        | ("kotlin.collections.Map", 1)
        | ("kotlin.collections.Map.Entry", 0 | 1) => Some(WildcardBound::Extends),
        ("kotlin.Comparable", 0) => Some(WildcardBound::Super),
        _ => None,
    }
}
