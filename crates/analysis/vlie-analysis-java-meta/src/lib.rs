// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java metadata, annotation, deprecation, documentation-comment, module,
//! overload, and auxiliary semantic checks, together with the ordered Java
//! semantic check registry ([`checks`]).

#[cfg(test)]
use vlie_test_support as _;

use std::sync::OnceLock;

pub mod annotation_values;
pub mod annotations;
pub mod auxiliary;
pub mod class_file_access;
pub mod compatibility;
pub mod declared_types;
pub mod deprecation;
pub mod doc_comment;
pub mod extensions;
pub mod identity;
pub mod lambda_params;
pub mod modules;
pub mod overloads;
pub mod raw_types;
pub mod redundant;
pub mod unused_imports;

use vlie_analysis_java_decl::{
    checked, class_kind, construction, context, exceptions, generics, in_unread_permits_clause,
    inheritance, name_clash, permits_clause_parsed, redeclaration, resolution, serial,
};
use vlie_analysis_jpms::{documentation, semantic};
use vlie_analysis_nav::suppression;

use semantic::SemanticCheck;

/// Every Java semantic check, in the order the driver runs them.
pub fn checks() -> &'static [Box<dyn SemanticCheck>] {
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
            Box::new(doc_comment::references::DocReferenceCheck),
            Box::new(declared_types::DeclaredTypeAdviceCheck),
        ]
    })
}
