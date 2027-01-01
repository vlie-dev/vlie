// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's semantic checks, one module per diagnostic theme, and the
//! registry the driver runs on every Kotlin source and script file.

use std::sync::OnceLock;

use vlie_analysis_semantic_context::semantic::SemanticCheck;

mod construction;
mod delegation;
mod expansive_inheritance;
mod generics;
mod inheritance;
pub(crate) mod modifiers;
mod operators;
mod receivers;
mod redeclaration;
mod redundant;
pub(crate) mod resolution;
mod resolution_labels;
pub(crate) mod type_parameters;
mod visibility;

/// Every Kotlin semantic check, in the order the driver runs them.
pub fn checks() -> &'static [Box<dyn SemanticCheck>] {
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

/// A Kotlin constructor or type parameter has one successor in its
/// declaration's chain. Constructor errors include the path to the
/// cycle, while an upper bound is cyclic only on the cycle itself.
#[derive(Clone, Copy)]
enum CyclePolicy {
    Members,
    IncludePaths,
}

fn cyclic_nodes(edges: &[Option<usize>], policy: CyclePolicy) -> Vec<bool> {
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

    #[test]
    fn companion_receiver_diagnostics_share_classifier_resolution() {
        use vlie_diagnostics::DiagnosticKind;
        use vlie_salsa::TestDb;

        let source = r#"
class Container<T> {
    companion object Named {
        fun T.flagged() {}
        fun <T> T.generic() {}
        fun <T> helper() { fun T.localExtension() {} }
    }
}
class Shadow<T> {
    companion object {
        class T
        fun T.extension() {}
    }
}
"#;
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let diagnostics = crate::all_diagnostics(db.db(), file);
        let receivers: Vec<_> = diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter
                        | DiagnosticKind::KUnresolvedTypeRef
                )
            })
            .collect();
        assert_eq!(receivers.len(), 1, "{receivers:?}");
        assert_eq!(
            receivers[0].kind,
            DiagnosticKind::KCompanionExtensionReceiverIsTypeParameter
        );
        assert_eq!(
            usize::from(receivers[0].range.start()),
            source.find("T.flagged").unwrap()
        );
        assert_eq!(&source[receivers[0].range], "T");
    }
}
