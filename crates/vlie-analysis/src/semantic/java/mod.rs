// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java's semantic checks, one module per diagnostic theme, and the registry
//! the driver runs on every Java file.

use std::sync::OnceLock;

use super::SemanticCheck;

pub(crate) mod annotation_values;
pub(crate) mod annotations;
mod auxiliary;
pub(crate) mod checked;
mod class_file_access;
mod class_kind;
mod compatibility;
pub(crate) mod construction;
mod context;
mod declared_types;
pub(crate) mod deprecation;
mod doc_comment;
mod exceptions;
mod extensions;
mod generics;
mod identity;
pub(crate) mod inheritance;
mod lambda_params;
mod modules;
mod name_clash;
mod overloads;
mod raw_types;
mod redeclaration;
mod redundant;
mod resolution;
mod serial;
mod string_limits;
mod unused_imports;

/// Whether `node` is the implicit class the parser builds for a compact
/// source file (JLS 7.3): a top-level class with no `class` keyword. A class
/// whose name failed to parse, such as `class 123 {}`, has the keyword and
/// no name, and is an ordinary class.
pub(super) fn is_implicit_class(node: &vlie_parser::SyntaxNode) -> bool {
    use vlie_common::SyntaxKind;
    node.kind() == SyntaxKind::CLASS_DECL
        && node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::SOURCE_FILE)
        && !node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::CLASS_KW)
}

/// Whether the file's target Java release parses `sealed` classes and
/// `permits` clauses (`JavaFeature::SealedClasses.parsed_in`).
pub(super) fn permits_clause_parsed(cx: &super::SemanticContext<'_>) -> bool {
    vlie_common::JavaFeature::SealedClasses.parsed_in(&vlie_salsa::resolve_target_versions(
        cx.db(),
        cx.file().file_id(cx.db()),
    ))
}

/// Whether `node` lies inside a `permits` clause that the file's Java
/// release does not parse.
pub(super) fn in_unread_permits_clause(
    node: &vlie_parser::SyntaxNode,
    cx: &super::SemanticContext<'_>,
) -> bool {
    !permits_clause_parsed(cx)
        && node
            .ancestors()
            .any(|a| a.kind() == vlie_common::SyntaxKind::PERMITS_LIST)
}

/// Every Java semantic check, in the order the driver runs them.
pub(super) fn checks() -> &'static [Box<dyn SemanticCheck>] {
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
            Box::new(string_limits::StringConstantLimitsCheck),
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
            // javac reports a class extending `Record` as it enters the
            // class's supertypes and one extending `Enum` before it
            // attributes the body, so either error hides the
            // `does.not.override.abstract` its body check gives at the same
            // position.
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
