// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether two parameter types are one, or have one erasure.

use super::*;

/// Whether both hold, `None` when that isn't known.
pub(in crate::implementation) fn both(a: Option<bool>, b: Option<bool>) -> Option<bool> {
    match (a, b) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// Whether the types are one, up to type arguments and nullability.
pub(super) fn same_type(mine: &Parameter<'_>, theirs: &Parameter<'_>, boxes: bool) -> Option<bool> {
    let known = |parameter: &Parameter<'_>| !matches!(parameter.erasure, Erasure::Unknown);
    match (mine.variable, theirs.variable) {
        (None, None) => same_erasure(mine, theirs, boxes),
        (Some(l), Some(r)) if l == r => same_erasure(mine, theirs, boxes),
        _ if !known(mine) || !known(theirs) => None,
        _ => Some(false),
    }
}

/// Whether the types erase to one. With `boxes` a primitive stands for its box
/// and also, where the supertype gives the type, the box for the primitive.
pub(super) fn same_erasure(
    mine: &Parameter<'_>,
    theirs: &Parameter<'_>,
    boxes: bool,
) -> Option<bool> {
    let argument = theirs.argument;
    match (&mine.erasure, &theirs.erasure) {
        (Erasure::Unknown, _) | (_, Erasure::Unknown) => None,
        (Erasure::Known(mine), Erasure::Known(theirs)) => Some(
            mine == theirs
                || boxes && (is_box_of(theirs, mine) || argument && is_box_of(mine, theirs)),
        ),
        (Erasure::Written(written), Erasure::Known(known))
        | (Erasure::Known(known), Erasure::Written(written)) => {
            Some(written_matches(written, known))
        }
        (Erasure::Written(mine), Erasure::Written(theirs)) => Some(same_spelling(mine, theirs)),
    }
}

/// Whether the type `written` in source, by its simple name, is the one the
/// descriptor `erasure` names; an array matches element by element.
pub(super) fn written_matches(written: &TypeRef, erasure: &str) -> bool {
    match written.unannotated() {
        TypeRef::Named { name, .. } => erasure.strip_suffix(';').is_some_and(|binary| {
            binary.ends_with(&format!("/{name}"))
                || binary.ends_with(&format!("${name}"))
                || binary == format!("L{name}")
        }),
        TypeRef::Primitive(p) => erasure.len() == 1 && erasure.starts_with(primitive_letter(*p)),
        TypeRef::Array { element, .. } => erasure
            .strip_prefix('[')
            .is_some_and(|inner| written_matches(element, inner)),
        _ => false,
    }
}

/// Whether two types that don't resolve are written alike. A qualified name
/// can be the one that the other file imports.
fn same_spelling(mine: &TypeRef, theirs: &TypeRef) -> bool {
    match (mine.unannotated(), theirs.unannotated()) {
        (TypeRef::Array { element: l, .. }, TypeRef::Array { element: r, .. }) => {
            same_spelling(l, r)
        }
        (
            TypeRef::Named {
                name: l,
                qualifier: lq,
                ..
            },
            TypeRef::Named {
                name: r,
                qualifier: rq,
                ..
            },
        ) => l == r && (lq.is_empty() || rq.is_empty() || lq == rq),
        _ => false,
    }
}

/// Whether a type argument is a wildcard, and of which kind.
pub(super) fn variance(argument: &TypeRef) -> Option<Option<&vlie_item_tree::WildcardBound>> {
    match argument.unannotated() {
        TypeRef::Wildcard { bound } => Some(bound.as_ref().map(|(kind, _)| kind)),
        _ => None,
    }
}

/// The type a type argument is or is bounded by.
pub(super) fn bound_of(argument: &TypeRef) -> &TypeRef {
    match argument.unannotated() {
        TypeRef::Wildcard {
            bound: Some((_, bound)),
        } => bound,
        other => other,
    }
}
