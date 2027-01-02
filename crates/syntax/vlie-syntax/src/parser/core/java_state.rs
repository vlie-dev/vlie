// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java parser state and lookahead memos carried on [`super::Parser`].

use std::cell::RefCell;

use rustc_hash::FxHashMap;
use vlie_diagnostics::DiagnosticKind;

/// Which methods of a Java declaration have a body (JLS 8.4.7, 9.4 and 9.6.1).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum MethodBodies {
    /// Every method requires a body unless abstract or native.
    #[default]
    All,
    /// Only concrete methods (default/static/private) carry bodies.
    Concrete,
    /// No method may carry a body (e.g. annotation type).
    None,
}

/// Which tokens a Java scan of a type argument list passes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TypeArgs {
    /// Only those a type argument can hold (JLS 4.5.1), where a `<` may
    /// compare instead.
    Strict,
    /// Any but `;`, a brace and the end of the file, where the grammar
    /// admits a type, so a malformed argument stays inside the list.
    Tolerant,
}

/// What a Java scan found for one `<`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Angle {
    /// The position after the token that closes the list, and whether that
    /// token closes no enclosing list with it.
    pub close: Option<(usize, bool)>,
    /// Whether a name stands right after another one or after an inner list, as
    /// it does where the closer is missing: `List<Integer value`.
    pub adjacent_names: bool,
}

/// Memo of Java `<...>` scans keyed by `(position, token_view_end, mode)`.
#[derive(Debug, Default)]
pub struct AngleMemo(pub RefCell<FxHashMap<(usize, usize, TypeArgs), Angle>>);

/// Memo of Java modifier-prefix scans keyed by `(position, token_view_end)`.
#[derive(Debug, Default)]
pub struct ModifierMemo(pub RefCell<FxHashMap<(usize, usize), Result<usize, usize>>>);

/// A modifier that starts no statement, at which a Java body ends so that it
/// and what follows read as the next member.
#[derive(Copy, Clone, Debug)]
pub struct StrayModifier {
    /// The error it is reported as.
    pub error: DiagnosticKind,
    /// Its start offset.
    pub start: u32,
    /// Its end offset.
    pub end: u32,
    /// The start and the end of the annotations before it, when nothing else
    /// stands between the body's end and it.
    pub annotations: Option<(u32, u32)>,
}

/// Where a Java member body ends in full and diet mode.
#[derive(Copy, Clone, Debug)]
pub struct MemberBodyEnd {
    /// Absolute position of the first token outside the body.
    pub position: usize,
    /// The modifier that forced the body to end.
    pub stray_modifier: Option<StrayModifier>,
}

/// Memo of Java member body ends keyed by opening `{` position.
#[derive(Default)]
pub struct BodyEnds(pub RefCell<FxHashMap<usize, MemberBodyEnd>>);

/// What the forward scans of one Java file have found so far, for constructs
/// that a later scan may enter again at a token inside them.
#[derive(Default)]
pub struct Scans {
    /// Memoized `<...>` type argument scans.
    pub angles: AngleMemo,
    /// Memoized modifier prefix scans.
    pub modifiers: ModifierMemo,
    /// Memoized member body ends.
    pub bodies: BodyEnds,
}
