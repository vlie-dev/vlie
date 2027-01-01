// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin declaration semantic checks.

pub mod delegation;
pub mod generics;
pub mod modifiers;
pub mod operators;
pub mod receivers;
pub mod redeclaration;
pub mod redundant;
pub mod resolution;
pub mod resolution_labels;
pub mod type_parameters;
pub mod visibility;

/// A Kotlin constructor or type parameter has one successor in its
/// declaration's chain. Constructor errors include the path to the
/// cycle, while an upper bound is cyclic only on the cycle itself.
#[derive(Clone, Copy)]
pub enum CyclePolicy {
    /// Mark only nodes in the cycle.
    Members,
    /// Mark the cycle and all nodes whose successor chain enters it.
    IncludePaths,
}

/// Mark nodes in the successor graph that meet `policy`.
///
/// # Panics
/// Panics if a successor index is outside `edges`.
pub fn cyclic_nodes(edges: &[Option<usize>], policy: CyclePolicy) -> Vec<bool> {
    #[derive(Clone, Copy)]
    enum State {
        New,
        Active(usize),
        Done,
    }

    let mut states = vec![State::New; edges.len()];
    let mut cyclic = vec![false; edges.len()];
    let mut path = Vec::new();
    for start in 0..edges.len() {
        let mut current = Some(start);
        while let Some(index) = current {
            match states[index] {
                State::New => {
                    #[cfg(test)]
                    CHAIN_VISITS.set(CHAIN_VISITS.get() + 1);
                    states[index] = State::Active(path.len());
                    path.push(index);
                    current = edges[index];
                }
                State::Active(at) => {
                    for &member in &path[at..] {
                        cyclic[member] = true;
                    }
                    break;
                }
                State::Done => break,
            }
        }
        let enters_cycle = matches!(policy, CyclePolicy::IncludePaths)
            && current.is_some_and(|index| cyclic[index]);
        for index in path.drain(..) {
            states[index] = State::Done;
            cyclic[index] |= enters_cycle;
        }
    }
    cyclic
}

#[cfg(test)]
thread_local! {
    static CHAIN_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The complete Kotlin check registry for the declaration-owner probes.
/// The declaration rules use this crate's instrumented test implementations.
#[cfg(test)]
pub(crate) fn checks() -> &'static [Box<dyn vlie_analysis_semantic_context::semantic::SemanticCheck>]
{
    use std::sync::OnceLock;
    use vlie_analysis_inheritance_kotlin::semantic::{
        construction, expansive_inheritance, inheritance,
    };
    use vlie_analysis_semantic_context::semantic::SemanticCheck;

    static KOTLIN: OnceLock<Vec<Box<dyn SemanticCheck>>> = OnceLock::new();
    KOTLIN.get_or_init(|| {
        vec![
            Box::new(redeclaration::KotlinRedeclarationCheck),
            Box::new(redeclaration::KotlinClassifierRedeclarationCheck),
            Box::new(redeclaration::KotlinConflictingOverloadsCheck),
            Box::new(construction::KotlinCyclicConstructorDelegationCheck),
            Box::new(construction::KotlinInstanceAccessBeforeSuperCallCheck),
            Box::new(resolution::KotlinUnresolvedTypeRefCheck),
            Box::new(resolution::KotlinAmbiguousClassifierCheck),
            Box::new(resolution::KotlinExpressionExpectedPackageCheck),
            Box::new(resolution_labels::KotlinUnresolvedLabelCheck),
            Box::new(generics::KotlinGenericsArityCheck),
            Box::new(generics::KotlinTypeArgBoundsCheck),
            Box::new(generics::KotlinProjectionConflictCheck),
            Box::new(generics::KotlinTypeParamBoundErrorsCheck),
            Box::new(generics::KotlinNullableKClassTypeArgCheck),
            Box::new(generics::KotlinTypeParameterInCatchClauseCheck),
            Box::new(generics::KotlinCompanionExtensionReceiverCheck),
            Box::new(expansive_inheritance::KotlinExpansiveInheritanceCheck),
            Box::new(inheritance::KotlinCyclicInheritanceCheck),
            Box::new(inheritance::KotlinSupertypeListCheck),
            // Theme 14 class-kind semantics — model-level facets that
            // resolve declarations (K14007/K14025/K14026/K14028/K14029/K14033).
            Box::new(inheritance::KotlinFunInterfaceInheritedMembersCheck),
            Box::new(inheritance::KotlinValueClassRecursiveContainmentCheck),
            Box::new(inheritance::KotlinSealedSupertypeInLocalClassCheck),
            Box::new(inheritance::KotlinDataClassInheritedMemberCheck),
            Box::new(inheritance::KotlinOverrideRulesCheck),
            Box::new(inheritance::KotlinOverrideDefaultValueCheck),
            Box::new(inheritance::KotlinSuperCallErrorCheck),
            Box::new(delegation::KotlinDelegatedPropertyDeclarationCheck),
            Box::new(delegation::KotlinDelegateAnnotationTargetCheck),
            Box::new(visibility::KotlinExposedVisibilityCheck),
            Box::new(visibility::KotlinInaccessibleTypeCheck),
            Box::new(receivers::KotlinNoThisCheck),
            Box::new(receivers::KotlinSuperNotAvailableCheck),
            Box::new(receivers::KotlinAmbiguousSuperCheck),
            Box::new(operators::KotlinInfixModifierCheck),
            Box::new(redundant::KotlinRedundantReturnUnitTypeCheck),
            Box::new(redundant::KotlinRedundantSetterParameterTypeCheck),
        ]
    })
}
