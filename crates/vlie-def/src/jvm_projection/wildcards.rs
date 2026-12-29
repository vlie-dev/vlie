// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-to-JVM declaration-site variance wildcard policy (`@JvmWildcard`,
//! `@JvmSuppressWildcards`, and built-in collection/comparable variance).

use crate::item_tree::{Annotation, Name, WildcardBound};

/// Enclosing `@JvmSuppressWildcards` policy carried from file, class, member,
/// parameter, and type-annotation scopes into JVM type projection.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum WildcardPolicy {
    /// No explicit `@JvmSuppressWildcards` annotation governs this scope:
    /// emit declaration-site wildcards in parameter/setter positions and
    /// suppress them in return, getter, field, and invariant-argument positions.
    Default,
    /// Explicitly suppressed by `@JvmSuppressWildcards` / `@JvmSuppressWildcards(true)`.
    Suppress,
    /// Explicitly enabled by `@JvmSuppressWildcards(false)`, which enables
    /// declaration-site wildcards in return, getter, and field positions too.
    Enable,
}

impl WildcardPolicy {
    /// Apply any `@JvmSuppressWildcards` annotation in `annotations` on top of
    /// `self`.
    pub(super) fn apply(self, annotations: &[Annotation]) -> Self {
        match jvm_suppress_wildcards(annotations) {
            Some(true) => Self::Suppress,
            Some(false) => Self::Enable,
            None => self,
        }
    }

    /// Effective policy when entering a return, property getter, or field
    /// position: explicit `@JvmSuppressWildcards(false)` stays active, while
    /// the positional default suppresses wildcards.
    pub(super) fn for_return_or_field(self) -> Self {
        match self {
            Self::Enable => Self::Enable,
            Self::Default | Self::Suppress => Self::Suppress,
        }
    }

    /// Effective policy when entering an argument of an invariant type
    /// parameter (such as `MutableList<E>` or `Array<T>`).
    pub(super) fn for_invariant_arg(annotations: &[Annotation]) -> Self {
        Self::Suppress.apply(annotations)
    }

    /// Whether declaration-site wildcards are emitted by default under `self`.
    pub(super) fn emits_use_site(self) -> bool {
        matches!(self, Self::Default | Self::Enable)
    }
}

/// Lexical naming scope passed through JVM type projection.
pub(super) struct MappingScope<'a> {
    pub(super) package: &'a [Name],
    pub(super) class_scope: &'a [Name],
    pub(super) type_params: &'a [Name],
}

impl MappingScope<'_> {
    pub(super) fn is_type_param(&self, name: &Name) -> bool {
        self.type_params
            .iter()
            .any(|tp| tp.as_str() == name.as_str())
    }
}

pub(super) fn jvm_suppress_wildcards(annotations: &[Annotation]) -> Option<bool> {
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
            | "kotlin.collections.Iterator"
            | "kotlin.collections.ListIterator"
            | "kotlin.sequences.Sequence",
            0,
        )
        | ("kotlin.collections.Map", 1)
        | ("kotlin.collections.Map.Entry", 0 | 1) => Some(WildcardBound::Extends),
        ("kotlin.Comparable", 0) => Some(WildcardBound::Super),
        _ => None,
    }
}
