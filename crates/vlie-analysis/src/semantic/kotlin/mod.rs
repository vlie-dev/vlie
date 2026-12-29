// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's semantic checks, one module per diagnostic theme, and the
//! registry the driver runs on every Kotlin source and script file.

use std::sync::OnceLock;

use super::SemanticCheck;

mod construction;
mod delegation;
mod expansive_inheritance;
mod generics;
mod inheritance;
pub(super) mod modifiers;
mod operators;
mod receivers;
mod redeclaration;
mod redundant;
mod resolution;
mod resolution_labels;
pub(super) mod type_parameters;
mod visibility;

/// Every Kotlin semantic check, in the order the driver runs them.
pub(super) fn checks() -> &'static [Box<dyn SemanticCheck>] {
    static KOTLIN: OnceLock<Vec<Box<dyn SemanticCheck>>> = OnceLock::new();
    KOTLIN.get_or_init(|| {
        vec![
            Box::new(redeclaration::KotlinRedeclarationCheck),
            Box::new(redeclaration::KotlinClassifierRedeclarationCheck),
            Box::new(redeclaration::KotlinConflictingOverloadsCheck),
            Box::new(construction::KotlinCyclicConstructorDelegationCheck),
            Box::new(construction::KotlinInstanceAccessBeforeSuperCallCheck),
            Box::new(resolution::KotlinUnresolvedTypeRefCheck),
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
            Box::new(operators::KotlinAssignmentOperatorCheck),
            Box::new(operators::KotlinOperatorArityCheck),
            Box::new(operators::KotlinCompareToOperatorCheck),
            Box::new(operators::KotlinInfixModifierCheck),
            Box::new(redundant::KotlinRedundantReturnUnitTypeCheck),
            Box::new(redundant::KotlinRedundantSetterParameterTypeCheck),
        ]
    })
}

#[cfg(test)]
mod tests {
    use rustc_hash::FxHashMap;

    use super::checks;

    /// Each diagnostic code registered in the Kotlin semantic tier has one owner.
    #[test]
    fn kotlin_semantic_codes_have_unique_owners() {
        let mut owners = FxHashMap::default();
        for check in checks() {
            for &code in check.codes() {
                assert_eq!(
                    owners.insert(code.code(), check.name()),
                    None,
                    "duplicate owner for {code:?}"
                );
            }
        }
    }
}
