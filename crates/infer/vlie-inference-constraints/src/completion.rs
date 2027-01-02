// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How much of a constraint system one solve completes.

/// K2's `ConstraintSystemCompletionMode` for Kotlin constraint systems.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum KotlinCompletionMode {
    /// K2 `FULL`: resolve fork points, fix all ready variables, and pin
    /// remaining uninferred variables to `Error`.
    Full,
    /// K2 `PARTIAL`: probe fork-point satisfiability without committing,
    /// leave variables related to the call's return type open for the
    /// enclosing call, fix unrelated variables only when they carry proper
    /// non-declared constraints, and leave remaining variables open.
    Partial,
    /// K2 `UNTIL_FIRST_LAMBDA`: resolve fork points so lambda input types are
    /// known, fix ready variables except postponed-output-only variables
    /// bounded only by a non-function upper bound, and leave uninferred
    /// variables open.
    UntilFirstLambda,
    /// K2 `PCLA_POSTPONED_CALL`: resolve fork points and fix ready variables
    /// with proper constraints inside a builder-inference (PCLA) lambda,
    /// leaving uninferred variables open instead of pinning them to `Error`.
    PclaPostponedCall,
}

/// How much of the system a solve must complete.
///
/// Java uses [`Self::Full`] (§18.5.2) and [`Self::Applicability`] (§18.5.1);
/// Kotlin uses K2's [`KotlinCompletionMode`] via [`Self::Kotlin`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CompletionMode {
    /// Java §18.5.2 full completion: analyze every postponed atom and fix
    /// leftovers to the unresolved type.
    Full,
    /// Java §18.5.1 applicability completion: stop before `StepSet::All`,
    /// leaving upper-bound-only variables open for the enclosing call.
    Applicability,
    /// Kotlin K2 completion mode (`ConstraintSystemCompletionMode`).
    Kotlin(KotlinCompletionMode),
}

impl CompletionMode {
    /// Whether this mode leaves return-type / applicability variables open for
    /// an enclosing call.
    pub fn is_partial(self) -> bool {
        matches!(
            self,
            Self::Applicability | Self::Kotlin(KotlinCompletionMode::Partial)
        )
    }

    /// Whether a variable that can't be resolved is fixed to `Error` instead of
    /// staying open.
    pub(crate) fn fixes_uninferred_to_error(self) -> bool {
        matches!(self, Self::Full | Self::Kotlin(KotlinCompletionMode::Full))
    }
}
