---
artifact: requirements
topic: kotlin-diagnostics-redeclaration
revised: 2026-12-29
---

# Kotlin Diagnostics Redeclaration requirements

## REQ-5801

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [crates/vlie-analysis/src/semantic/kotlin/redeclaration/package.rs,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_002.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/Redeclaration_003.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/DistinctDeclarationsOfOneName.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFilePropertyRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFilePropertyRedeclarationFirst.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFilePrivateAndPublicPropertyRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFilePublicAndPrivatePropertyClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileHiddenPropertyClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileTypeAliasReceiverPropertyRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileContextTypeAliasPropertyRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFilePrivatePropertyClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileDifferentPackagesClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileSeparateModulesClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileExpectActualClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/MemberTypeAliasReceiverRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/MemberTypeAliasShadowedByNestedClassClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/MemberRenamedImportedTypeAliasClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/MemberRenamedImportedTypeAliasRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ScriptTopLevelRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/RedeclarationRecovery.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/UnnamedLocalsAreNotRedeclarations.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/LocalPropertyRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/UnderscoreMemberRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/UnnamedScriptPropertiesAreNotRedeclarations.kt]

When two Kotlin callable or property declarations in one scope share a
name, the semantic analysis MUST report K05001 Redeclaration at every
colliding site. A declaration deprecated with `DeprecationLevel.HIDDEN`
MUST NOT collide. A local or script property spelled `_` declares no
name and MUST NOT collide.

## REQ-5802

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [crates/vlie-analysis/src/semantic/kotlin/redeclaration/package.rs,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_002.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ClassifierRedeclaration_003.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileClassifierRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileTypeAliasAndClassRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileClassAndTypeAliasRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileDifferentPackagesClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileSeparateModulesClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/CrossFileExpectActualClean.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/NestedClassifierRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/QuotedClassifierRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ScriptTopLevelRedeclaration.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/RedeclarationRecovery.kt]

When two Kotlin classifiers among classes, objects, and typealiases
share a name in one scope, the semantic analysis MUST report K05002
ClassifierRedeclaration at every colliding site.

## REQ-5803

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloadsGenericAndNullable.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloadsInClass.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ConflictingOverloadsSameParams.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/DeeplyNestedGenericOverload.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/DistinctDeclarationsOfOneName.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/DistinctFunctionAliasExtensionOverloads.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/FunctionAliasParameterOverloads.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/FunctionAliasShadowedByTypeParameter.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/FunctionAliasTargetShadowedInClass.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/ImportedGenericFunctionAliasOverloads.kt,
  tests/diagnostics/kotlin/05-redeclaration-and-conflicts/QuotedConflictingOverloads.kt]

When two Kotlin functions in one scope share a name, the number of their
type parameters, and a fully resolved parameter-type and receiver
signature after typealias expansion, the semantic analysis MUST report
K05003 ConflictingOverloads at every colliding site. Distinct expanded
function types MUST remain distinct, including their parameter and
result types. Alias bodies MUST retain their declaration-scope type
identities, and arguments MUST resolve in the scope of the use. Type
parameters MUST shadow aliases of the same name. JVM names MUST NOT
change source-signature equality. A function deprecated with
`DeprecationLevel.HIDDEN` MUST NOT conflict.
