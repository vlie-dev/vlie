// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin overriding and inheritance semantic checks (themes `K13` and
//! `K14`): supertype-list, override and member-conflict rules over the
//! resolved model, with ranges from the CST.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::{Comparer, OverrideTable, TableMember};
use vlie_item_tree::{
    ClassItem, ClassKind, DeclarationNodeTable, MemberItem, Modifiers, PackageName, TypeRef,
};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::{
    MAX_SUPERTYPE_NODES, class_item_of, declared_class, last_ident, significant_text,
};
use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, is_header_type_parameter,
    kotlin_type_parameter_at,
};

use vlie_analysis_declarations_kotlin::semantic::modifiers::{has_modifier, is_expect};
use vlie_analysis_declarations_kotlin::semantic::receivers;

/// Class kind checks.
pub mod class_kind;
mod override_rules;
/// Super calls checks.
pub mod super_calls;

pub use class_kind::{
    KotlinDataClassInheritedMemberCheck, KotlinFunInterfaceInheritedMembersCheck,
    KotlinSealedSupertypeInLocalClassCheck, KotlinValueClassRecursiveContainmentCheck,
};
pub use override_rules::{KotlinOverrideDefaultValueCheck, KotlinOverrideRulesCheck};
pub use super_calls::KotlinSuperCallErrorCheck;

/// The override table of the class `node` declares, when it names a
/// supertype: only then has it anything to inherit.
fn supertype_table<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
) -> Option<Arc<OverrideTable<'db>>> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)?;
    let tid = declared_class(cx, node)?;
    Some(vlie_inference_bodies::override_table(
        cx.db(),
        cx.view(),
        tid,
    ))
}

/// Accessible members other than `Any`'s. An inherited member carries
/// its position in the table so callers can read slot facts directly.
fn members_of<'a, 'db>(
    table: &'a OverrideTable<'db>,
) -> impl Iterator<Item = (Option<usize>, &'a TableMember<'db>)> {
    table
        .declared
        .iter()
        .chain(table.delegated.iter().map(|d| &d.member))
        .map(|member| (None, member))
        .chain(
            table
                .inherited
                .iter()
                .enumerate()
                .map(|(i, member)| (Some(i), member)),
        )
        .filter(|(_, m)| !m.from_any && !m.inaccessible)
}

/// Whether `tid` is a Java declaration, in source or on the classpath.
fn declared_in_java(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    vlie_declaration_index::declaring_language(cx.db(), cx.view(), tid) == Some(Language::Java)
}

/// The simple name (`KT_NAME` → `IDENT`) of a Kotlin class or object
/// declaration.
fn owner_name(node: &SyntaxNode) -> Option<SmolStr> {
    let name_node = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
    name_node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
}

/// A dotted display string for a package (`"com.example"`), or `"<default>"`
/// for the default (unnamed) package.
fn package_display(pkg: &Option<PackageName>) -> SmolStr {
    match pkg {
        Some(p) => SmolStr::new(
            p.segments()
                .iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join("."),
        ),
        None => SmolStr::new_static("<default>"),
    }
}

// ── K13001 KCyclicInheritance ────────────────────────────────────────────────

/// K13001 — a Kotlin class, interface, or object whose supertype closure includes
/// itself (`class A : B(); class B : A()`).
///
/// A supertype that does not resolve ends its branch of the override table's
/// walk, so the check never fires on incomplete information.
pub struct KotlinCyclicInheritanceCheck;

impl SemanticCheck for KotlinCyclicInheritanceCheck {
    fn name(&self) -> &'static str {
        "KotlinCyclicInheritanceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KCyclicInheritance]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinCyclicInheritanceVisitor)
    }
}

struct KotlinCyclicInheritanceVisitor;

impl SemanticVisitor for KotlinCyclicInheritanceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        // Kotlin classes and interfaces are both `KT_CLASS_DECL`; objects can also
        // carry supertypes.
        &[SyntaxKind::KT_CLASS_DECL, SyntaxKind::KT_OBJECT_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(name) = last_ident(&name_node) else {
            return;
        };
        if supertype_table(cx, node).is_some_and(|table| table.cyclic) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KCyclicInheritance,
                name_node.text_range(),
                [name],
            ));
        }
    }
}

// ── K13002–K13019 supertype list and super calls ──────────────

/// K13002, K13013–K13018 — a structurally invalid Kotlin supertype list, each condition under its own code. The conditions sound
/// without member signatures or the type aspect are checked here:
///
/// - **nullable supertype** (`class B : A?`) — a pure CST property; the supertype
///   node is a `KT_NULLABLE_TYPE`, always an error, no resolution needed;
/// - **invalid kind** — the supertype is an object, or a type parameter;
/// - **final class** (`class B : A()` with `A` an enum or annotation class, or
///   neither `open`/`abstract`/`sealed`)
///   — read from the resolved decl's modifiers, sound for source and bytecode
///   (which maps `Modality::Final`) alike;
/// - **supertype listed twice** (`class C : I, I`) — two references resolving to
///   the same declaration.
///
/// The `MANY_CLASSES_IN_SUPERTYPE_LIST` / mixed-functional-kinds / type-aspect
/// conditions are added as the inheritance model fills in.
pub struct KotlinSupertypeListCheck;

impl SemanticCheck for KotlinSupertypeListCheck {
    fn name(&self) -> &'static str {
        "KotlinSupertypeListCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KMissingDependencyClass,
            DiagnosticKind::KDelegationInInterface,
            DiagnosticKind::KDelegationInExpectClass,
            DiagnosticKind::KSupertypeInitializedInInterface,
            DiagnosticKind::KNullableSupertype,
            DiagnosticKind::KSingletonInSupertype,
            DiagnosticKind::KSupertypeNotAClassOrInterface,
            DiagnosticKind::KFinalSupertype,
            DiagnosticKind::KManyClassesInSupertypeList,
            DiagnosticKind::KSupertypeAppearsTwice,
            DiagnosticKind::KSealedInheritorInDifferentPackage,
            DiagnosticKind::KSealedInheritorInDifferentModule,
            DiagnosticKind::KDelegationNotToInterface,
            DiagnosticKind::KClassInSupertypeForEnum,
            DiagnosticKind::KValueClassIllegalSupertype,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinSupertypeListVisitor)
    }
}

struct KotlinSupertypeListVisitor;

impl SemanticVisitor for KotlinSupertypeListVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_SUPER_TYPE_LIST]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let fim = cx.import_map();
        let mut seen = FxHashSet::default();
        let mut missing_dependencies = FxHashSet::default();
        // A class may extend at most one class; every extendable class supertype
        // beyond the first is `MANY_CLASSES_IN_SUPERTYPE_LIST`.
        let mut class_count = 0usize;
        // An interface's supertypes are never initialized: a constructor call in
        // its supertype list is `SUPERTYPE_INITIALIZED_IN_INTERFACE`.
        let in_interface = node.parent().is_some_and(|p| {
            p.kind() == SyntaxKind::KT_CLASS_DECL
                && p.children_with_tokens()
                    .any(|c| c.kind() == SyntaxKind::KT_INTERFACE_KW)
        });
        // An `enum class` implicitly extends `kotlin.Enum`, so it may only
        // implement interfaces; any class supertype is `CLASS_IN_SUPERTYPE_FOR_ENUM`.
        // `enum` is a soft keyword tokenized as an `IDENT` in the modifier list.
        let in_enum = node.parent().is_some_and(|p| {
            p.kind() == SyntaxKind::KT_CLASS_DECL
                && p.children()
                    .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
                    .any(|ml| {
                        ml.children_with_tokens().any(|e| {
                            e.as_token().is_some_and(|t| {
                                t.kind() == SyntaxKind::IDENT && t.text() == "enum"
                            })
                        })
                    })
        });
        // A `value`/inline class may only implement interfaces (K14026); both
        // soft keywords are tokenized as `IDENT`, same as `enum` above.
        let in_value_class = node.parent().is_some_and(|p| {
            p.kind() == SyntaxKind::KT_CLASS_DECL
                && !p
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::KT_INTERFACE_KW)
                && !p
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
                    .any(|ml| {
                        ml.children_with_tokens().any(|e| {
                            e.as_token().is_some_and(|t| {
                                t.kind() == SyntaxKind::IDENT
                                    && matches!(t.text(), "enum" | "annotation")
                            })
                        })
                    })
                && p.children()
                    .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
                    .any(|ml| {
                        ml.children_with_tokens().any(|e| {
                            e.as_token().is_some_and(|t| {
                                t.kind() == SyntaxKind::IDENT
                                    && matches!(t.text(), "value" | "inline")
                            })
                        })
                    })
        });
        // An `expect` declaration has no implementation, so it cannot
        // implement a supertype by delegation.
        let in_expect = node.parent().is_some_and(|p| is_expect(&p));

        for spec in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        {
            // The supertype's type node is the first type-kind child.
            let Some(ty) = spec.children().find(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_NULLABLE_TYPE
                        | SyntaxKind::KT_FUNCTION_TYPE
                )
            }) else {
                continue;
            };

            // A `by` clause makes this an interface-delegation specifier
            // (`: I by d`). `by` is a soft keyword tokenized as an `IDENT`.
            let has_by = spec.children_with_tokens().any(|c| {
                c.as_token()
                    .is_some_and(|t| t.kind() == SyntaxKind::IDENT && t.text() == "by")
            });

            // K16002 and K16005: neither an interface nor an `expect`
            // declaration may use `by`, and one that is both reports both.
            // Pure CST, so they fire when the delegate type is unresolved.
            if has_by && (in_interface || in_expect) {
                let name = last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));
                for (violated, kind) in [
                    (in_interface, DiagnosticKind::KDelegationInInterface),
                    (in_expect, DiagnosticKind::KDelegationInExpectClass),
                ] {
                    if violated {
                        out.push(Diagnostic::with_args(kind, ty.text_range(), [name.clone()]));
                    }
                }
                continue;
            }

            // An interface cannot initialize a supertype (`interface I : Base()`).
            if in_interface
                && spec
                    .children()
                    .any(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
            {
                let name = last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSupertypeInitializedInInterface,
                    ty.text_range(),
                    [name],
                ));
                continue;
            }

            // Nullable supertype — pure structural, always invalid.
            if ty.kind() == SyntaxKind::KT_NULLABLE_TYPE {
                let name = SmolStr::new(significant_text(&ty));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KNullableSupertype,
                    ty.text_range(),
                    [name],
                ));
                continue;
            }

            // A type parameter names no class or interface.
            let type_ref = vlie_item_tree::kotlin_type_ref(&ty);
            if kotlin_type_parameter_at(&ty, &type_ref)
                || matches!(type_ref.unannotated(), TypeRef::Named { qualifier, name, .. } if qualifier.is_empty() && is_header_type_parameter(&ty, name.as_str()))
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSupertypeNotAClassOrInterface,
                    ty.text_range(),
                    [SmolStr::new(significant_text(&ty))],
                ));
                continue;
            }

            // Resolve the supertype; the conditions below need its declaration.
            let Some(tid) = cx.resolve_type_ref_at(&ty, &type_ref) else {
                continue;
            };
            // FIR checks the dependency when a declaration inherits from
            // the binary type. A named import by itself is valid even if
            // the class file's superclass is missing from this classpath.
            if matches!(tid.origin(cx.db()), DeclOrigin::Bytecode)
                && let Some(missing) = vlie_declaration_index::classpath_class_missing_dependency(
                    cx.db(),
                    cx.file().file_id(cx.db()),
                    tid,
                )
                && missing_dependencies.insert(missing.clone())
                && let Some(owner) = node.parent()
            {
                let subclass_name = owner_name(&owner).unwrap_or_default();
                let range = owner
                    .children()
                    .find(|c| c.kind() == SyntaxKind::KT_NAME)
                    .map_or(ty.text_range(), |name| {
                        text_size::TextRange::new(
                            owner.text_range().start(),
                            name.text_range().end(),
                        )
                    });
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KMissingDependencyClass,
                    range,
                    [missing, subclass_name],
                ));
            }
            let name = || last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));

            let decl = cx.type_decl(tid);
            let kind = decl.kind(cx.db());

            // K16001: `by` delegation must target an interface. The checks of
            // the supertype itself follow, as kotlinc reports both.
            if has_by && !kind.is_interface_like() && !matches!(kind, DeclKind::Error) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDelegationNotToInterface,
                    ty.text_range(),
                    [name()],
                ));
            }

            // Listed twice: reported beside whatever else the edge breaks, as
            // a repeated class is also a second class.
            if !seen.insert(tid) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSupertypeAppearsTwice,
                    ty.text_range(),
                    [name()],
                ));
            }

            // K14028: a direct subclass/subinterface of a `sealed` type
            // declared in a different package. Orthogonal to the branches
            // below (a mismatched-package edge can also be independently
            // invalid for another reason), so this does not `continue`. Only
            // a source-declared sealed supertype is checked: a sealed type
            // from a class file is handled below, with its module.
            if decl.modifiers(cx.db()).contains(Modifiers::SEALED)
                && let DeclOrigin::Source(sealed_file) = decl.origin()
                && let Some(sealed_sf) = cx.db().lookup_file(sealed_file)
            {
                let sealed_fim = vlie_name_resolution::file_import_map(cx.db(), sealed_sf);
                if fim.package != sealed_fim.package {
                    let subclass_name = node
                        .parent()
                        .and_then(|p| owner_name(&p))
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KSealedInheritorInDifferentPackage,
                        ty.text_range(),
                        [subclass_name, package_display(&sealed_fim.package), name()],
                    ));
                }
            }

            // K14036: a direct subclass/subinterface of a `sealed` type
            // declared in a different Gradle/build module than the sealed type
            // itself. Orthogonal to K14028 above (a module-boundary violation
            // is independent of a package-boundary violation), so this does
            // not `continue` either. Module identity is only known when the
            // `ModuleAssignments` Salsa input has been populated — today, only
            // gold/unit-test fixtures set it (see
            // `project/specs/SPC-1650-kotlin-class-kind-diagnostics.md`'s
            // `SealedTypeError` card); production bootstrap does not bridge
            // `.vlie/project.json`'s per-module ids into it yet. Both sides
            // must resolve to a *known*, unequal module id — an unknown module
            // on either side never fires, so the check is sound by
            // under-reporting in every environment (including every
            // production workspace today) where module identity is not
            // populated.
            if decl.modifiers(cx.db()).contains(Modifiers::SEALED)
                && let DeclOrigin::Source(sealed_file) = decl.origin()
                && let Some(assignments) = cx.db().module_assignments()
            {
                let current_file = cx.file().file_id(cx.db());
                let current_module = assignments.module_of(cx.db(), current_file);
                let sealed_module = assignments.module_of(cx.db(), sealed_file);
                if let (Some(current_module), Some(sealed_module)) = (current_module, sealed_module)
                    && current_module != sealed_module
                {
                    let subclass_name = node
                        .parent()
                        .and_then(|p| owner_name(&p))
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KSealedInheritorInDifferentModule,
                        ty.text_range(),
                        [subclass_name, sealed_module, name()],
                    ));
                }
            }

            // A sealed Kotlin type from a class file belongs to a library's
            // module, so no source declaration may extend it (K14036), and
            // its package still has to match (K14028). Extending a sealed
            // Java type is a different rule.
            if decl.modifiers(cx.db()).contains(Modifiers::SEALED)
                && matches!(decl.origin(), DeclOrigin::Bytecode)
                && !declared_in_java(cx, tid)
            {
                let subclass_name = node
                    .parent()
                    .and_then(|p| owner_name(&p))
                    .unwrap_or_default();
                let package = SmolStr::new(tid.fqn(cx.db()).package.as_str());
                let package = if package.is_empty() {
                    SmolStr::new_static("<default>")
                } else {
                    package
                };
                if package != package_display(&fim.package) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KSealedInheritorInDifferentPackage,
                        ty.text_range(),
                        [subclass_name.clone(), package, name()],
                    ));
                }
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSealedInheritorInDifferentModule,
                    ty.text_range(),
                    [subclass_name, SmolStr::new_static("<library>"), name()],
                ));
            }

            // An object is a singleton: nothing extends or implements it.
            if matches!(kind, DeclKind::Object | DeclKind::CompanionObject) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSingletonInSupertype,
                    ty.text_range(),
                    [name()],
                ));
                continue;
            }

            // A final class cannot be a superclass. An enum class, an annotation
            // class and a record are final. A Kotlin source class is final
            // unless marked `open`, `abstract`, or `sealed`; a Java class, and
            // any classpath class, unless its modifiers say `final` (bytecode
            // maps `Modality::Final`, and leaves an open one unmarked).
            // Interfaces are always implementable.
            let always_final = matches!(
                kind,
                DeclKind::Enum | DeclKind::AnnotationDecl | DeclKind::Record
            );
            if always_final || kind.is_class_like() {
                let mods = decl.modifiers(cx.db());
                let extendable = !always_final
                    && if declared_in_java(cx, tid) || matches!(decl.origin(), DeclOrigin::Bytecode)
                    {
                        !mods.contains(Modifiers::FINAL)
                    } else {
                        mods.contains(Modifiers::OPEN)
                            || mods.contains(Modifiers::ABSTRACT)
                            || mods.contains(Modifiers::SEALED)
                    };
                if !extendable {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KFinalSupertype,
                        ty.text_range(),
                        [name()],
                    ));
                }
                // An enum class implicitly extends `kotlin.Enum`, so any class
                // supertype is `CLASS_IN_SUPERTYPE_FOR_ENUM`; kotlinc reports
                // a final one under both codes.
                if in_enum {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KClassInSupertypeForEnum,
                        ty.text_range(),
                        [name()],
                    ));
                    continue;
                }
                // K14026: a `value`/inline class may only implement
                // interfaces. The same double-emit-avoiding extendable gate
                // as the enum branch above: a `final` class supertype is
                // already reported by the final-class branch, so this fires
                // only on the otherwise-silent extendable case.
                if in_value_class && extendable {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KValueClassIllegalSupertype,
                        ty.text_range(),
                        [name()],
                    ));
                    continue;
                }
                // A valid (extendable) class supertype; only one is allowed.
                class_count += 1;
                if class_count > 1 {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KManyClassesInSupertypeList,
                        ty.text_range(),
                        [name()],
                    ));
                }
            }
        }
    }
}
