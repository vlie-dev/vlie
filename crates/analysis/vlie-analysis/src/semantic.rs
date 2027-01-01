// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic analysis entry point wiring Java and Kotlin semantic checks into
//! the memoized [`semantic_diagnostics`] Salsa query.

use std::sync::Arc;
use std::sync::OnceLock;

use vlie_analysis_annotations_java::{annotation_values, annotations, deprecation};
use vlie_analysis_compilation::extensions;
use vlie_analysis_declarations_java::{
    checked, class_kind, construction, context, exceptions, generics, redeclaration, resolution,
    serial, unused_imports,
};
use vlie_analysis_documentation_java::doc_comment;
use vlie_analysis_declarations_kotlin::semantic as kotlin_declarations;
use vlie_analysis_inheritance_kotlin::semantic as kotlin_inheritance;
use vlie_analysis_inheritance_java::{inheritance, name_clash};
use vlie_analysis_modules::modules;
use vlie_analysis_types_java::{
    auxiliary, class_file_access, compatibility, declared_types, identity, lambda_params,
    overloads, raw_types, redundant,
};

use vlie_core::Language;
use vlie_diagnostics::Diagnostic;
use vlie_salsa::{Db, SourceFile};

pub use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor,
};

/// The built-in semantic checks for `language`: each language keeps its own
/// rules and registry, so no check runs on, or tests for, another language.
pub fn builtin_semantic_checks(language: Language) -> &'static [Box<dyn SemanticCheck>] {
    match language {
        Language::Java => java_checks(),
        Language::Kotlin | Language::KotlinScript => kotlin_checks(),
        _ => &[],
    }
}

/// Every Java semantic check, in the order the driver runs them.
fn java_checks() -> &'static [Box<dyn SemanticCheck>] {
    static JAVA: OnceLock<Vec<Box<dyn SemanticCheck>>> = OnceLock::new();
    JAVA.get_or_init(|| {
        vec![
            Box::new(generics::GenericsArityCheck),
            Box::new(generics::MalformedBoundsCheck),
            Box::new(generics::GenericArrayCreationCheck),
            Box::new(generics::CreationFormCheck),
            Box::new(generics::SelectFromTypeVarCheck),
            Box::new(generics::GenericThrowableCheck),
            Box::new(generics::NestedTypeSelectionCheck),
            Box::new(generics::TypeArgBoundsCheck),
            Box::new(generics::TypeFormCheck),
            Box::new(compatibility::NotAVariableCheck),
            Box::new(compatibility::ClassFileLimitsCheck),
            Box::new(redeclaration::RedeclarationCheck),
            Box::new(redeclaration::SameBinaryNameCheck),
            Box::new(redeclaration::MemberRedeclarationCheck),
            Box::new(redeclaration::FileNameCheck),
            Box::new(resolution::JavaUnresolvedDeclarationTypeCheck),
            Box::new(extensions::ExtensionFailedCheck),
            Box::new(lambda_params::MixedLambdaAttributionCheck),
            Box::new(redeclaration::CrossUnitDuplicateCheck),
            Box::new(context::ReceiverParameterCheck),
            Box::new(context::StaticContextTypeCheck),
            Box::new(context::AssignmentToThisCheck),
            Box::new(context::LocalClassStaticInstantiationCheck),
            Box::new(context::SuperclassEnclosingInstanceCheck),
            Box::new(context::NonDenotableEnclosingTypeCheck),
            Box::new(inheritance::CyclicInheritanceCheck),
            Box::new(inheritance::RepeatedInterfaceCheck),
            Box::new(inheritance::CannotInheritFromFinalCheck),
            Box::new(inheritance::InvalidSupertypeCheck),
            Box::new(inheritance::InterfaceRoleCheck),
            Box::new(inheritance::EnumSubclassCheck),
            Box::new(inheritance::NotAnOverrideCheck),
            Box::new(inheritance::OverrideRulesCheck),
            Box::new(inheritance::AbstractMethodNotImplementedCheck),
            Box::new(inheritance::NameClashSameErasureCheck),
            Box::new(inheritance::InheritsGenericWithDifferentArgsCheck),
            Box::new(inheritance::ConcreteInheritanceConflictCheck),
            Box::new(name_clash::InheritedNameClashCheck),
            Box::new(inheritance::DefaultOverridesObjectMemberCheck),
            Box::new(inheritance::AnonymousDiamondMethodCheck),
            Box::new(inheritance::EqualsWithoutHashCodeCheck),
            Box::new(overloads::PotentiallyAmbiguousOverloadCheck),
            Box::new(annotations::NotAnAnnotationTypeCheck),
            Box::new(annotations::AnnotationElementShapeCheck),
            Box::new(annotations::CyclicAnnotationElementCheck),
            Box::new(annotations::AnnotationMissingElementCheck),
            Box::new(annotation_values::AnnotationValueNameCheck),
            Box::new(annotation_values::AnnotationElementValueCheck),
            Box::new(annotations::AnnotationTargetCheck),
            Box::new(annotations::RepeatableAnnotationCheck),
            Box::new(annotations::RepeatableContainerCheck),
            Box::new(annotations::TypeAnnotationCheck),
            Box::new(annotations::AnnotationDeclarationCheck),
            Box::new(annotations::AnnotationUseCheck),
            Box::new(class_kind::InvalidRecordComponentCheck),
            Box::new(class_kind::InvalidPermitsClauseCheck),
            Box::new(class_kind::RecordMemberCheck),
            Box::new(class_kind::IllegalSealedSubtypeCheck),
            Box::new(class_kind::SealedStructureCheck),
            Box::new(class_kind::LocalAndEnumClassRulesCheck),
            Box::new(class_kind::ImplicitClassMainCheck),
            Box::new(class_file_access::ClassFileAccessCheck),
            Box::new(class_file_access::InaccessibleTypeUseCheck),
            Box::new(exceptions::ExceptionOrderCheck),
            Box::new(exceptions::InterruptibleCloseCheck),
            Box::new(construction::ReferenceBeforeCtorCheck),
            Box::new(construction::RecursiveConstructorCheck),
            Box::new(construction::ConstructorInvocationPlacementCheck),
            Box::new(construction::SuperInEnumCtorCheck),
            Box::new(construction::SuperCallInObjectCheck),
            Box::new(deprecation::ProfileImportCheck),
            Box::new(construction::QualifiedForwardReferenceCheck),
            Box::new(construction::IllegalEnumStaticReferenceCheck),
            Box::new(modules::ModuleDirectiveCheck),
            Box::new(modules::ModuleDirectiveOperandCheck),
            Box::new(modules::DuplicateModuleCheck),
            Box::new(modules::PackageInModuleInfoCheck),
            Box::new(checked::OverrideThrowsCheck),
            Box::new(checked::CatchParameterTypeCheck),
            Box::new(serial::SerialVersionUidCheck),
            Box::new(serial::SerialMemberCheck),
            Box::new(deprecation::DeprecatedTypeUseCheck),
            Box::new(deprecation::DeprecatedOverrideCheck),
            Box::new(deprecation::DeprecatedAnnotationElementCheck),
            Box::new(deprecation::IneffectiveDeprecatedAnnotationCheck),
            Box::new(auxiliary::AuxiliaryClassUseCheck),
            Box::new(raw_types::RawTypeUseCheck),
            Box::new(identity::RequiresIdentityTypeCheck),
            Box::new(redundant::PotentialLambdaCheck),
            Box::new(unused_imports::UnusedImportCheck),
            Box::new(doc_comment::MissingDocumentationCheck),
            Box::new(doc_comment::DocReferenceCheck),
            Box::new(declared_types::DeclaredTypeAdviceCheck),
        ]
    })
}

/// Every Kotlin semantic check, in the order the driver runs them.
fn kotlin_checks() -> &'static [Box<dyn SemanticCheck>] {
    static KOTLIN: OnceLock<Vec<Box<dyn SemanticCheck>>> = OnceLock::new();
    KOTLIN.get_or_init(|| {
        vec![
            Box::new(kotlin_declarations::redeclaration::KotlinRedeclarationCheck),
            Box::new(kotlin_declarations::redeclaration::KotlinClassifierRedeclarationCheck),
            Box::new(kotlin_declarations::redeclaration::KotlinConflictingOverloadsCheck),
            Box::new(kotlin_inheritance::construction::KotlinCyclicConstructorDelegationCheck),
            Box::new(kotlin_inheritance::construction::KotlinInstanceAccessBeforeSuperCallCheck),
            Box::new(kotlin_declarations::resolution::KotlinUnresolvedTypeRefCheck),
            Box::new(kotlin_declarations::resolution::KotlinAmbiguousClassifierCheck),
            Box::new(kotlin_declarations::resolution::KotlinExpressionExpectedPackageCheck),
            Box::new(kotlin_declarations::resolution_labels::KotlinUnresolvedLabelCheck),
            Box::new(kotlin_declarations::generics::KotlinGenericsArityCheck),
            Box::new(kotlin_declarations::generics::KotlinTypeArgBoundsCheck),
            Box::new(kotlin_declarations::generics::KotlinProjectionConflictCheck),
            Box::new(kotlin_declarations::generics::KotlinTypeParamBoundErrorsCheck),
            Box::new(kotlin_declarations::generics::KotlinNullableKClassTypeArgCheck),
            Box::new(kotlin_declarations::generics::KotlinTypeParameterInCatchClauseCheck),
            Box::new(kotlin_declarations::generics::KotlinCompanionExtensionReceiverCheck),
            Box::new(kotlin_inheritance::expansive_inheritance::KotlinExpansiveInheritanceCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinCyclicInheritanceCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinSupertypeListCheck),
            // Theme 14 class-kind semantics — model-level facets that
            // resolve declarations (K14007/K14025/K14026/K14028/K14029/K14033).
            Box::new(kotlin_inheritance::inheritance::KotlinFunInterfaceInheritedMembersCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinValueClassRecursiveContainmentCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinSealedSupertypeInLocalClassCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinDataClassInheritedMemberCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinOverrideRulesCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinOverrideDefaultValueCheck),
            Box::new(kotlin_inheritance::inheritance::KotlinSuperCallErrorCheck),
            Box::new(kotlin_declarations::delegation::KotlinDelegatedPropertyDeclarationCheck),
            Box::new(kotlin_declarations::delegation::KotlinDelegateAnnotationTargetCheck),
            Box::new(kotlin_declarations::visibility::KotlinExposedVisibilityCheck),
            Box::new(kotlin_declarations::visibility::KotlinInaccessibleTypeCheck),
            Box::new(kotlin_declarations::receivers::KotlinNoThisCheck),
            Box::new(kotlin_declarations::receivers::KotlinSuperNotAvailableCheck),
            Box::new(kotlin_declarations::receivers::KotlinAmbiguousSuperCheck),
            Box::new(kotlin_declarations::operators::KotlinInfixModifierCheck),
            Box::new(kotlin_declarations::redundant::KotlinRedundantReturnUnitTypeCheck),
            Box::new(kotlin_declarations::redundant::KotlinRedundantSetterParameterTypeCheck),
        ]
    })
}

/// Semantic-analysis diagnostics for a file (the `semantic analysis` emission
/// backend).
///
/// Instantiates every applicable [`builtin_semantic_checks`] visitor, then runs
/// them all over **one** shared pre-order walk of the CST before flushing every
/// visitor's [`finish`](SemanticVisitor::finish).
#[salsa::tracked(lru = 128, returns(clone))]
pub fn semantic_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let checks = builtin_semantic_checks(file.language(db));
    vlie_analysis_semantic_context::semantic::run_semantic_checks(db, file, checks)
}

/// Set this module's memo capacity.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    semantic_diagnostics::set_lru_capacity(db, cap);
}
