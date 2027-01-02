// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin overriding and inheritance semantic checks (themes `K13` and
//! `K14`): supertype-list, override and member-conflict rules over the
//! resolved model, with ranges from the CST.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_index::TypeDecl;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::{Comparer, OverrideTable, TableMember};
use vlie_item_tree::{ClassItem, ClassKind, DeclarationNodeTable, MemberItem, Modifiers, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId, WellKnownType};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::common::{
    class_item_of, declared_class, last_ident, significant_text,
};
use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, is_header_type_parameter,
    kotlin_type_parameter_at,
};

use vlie_analysis_declarations_kotlin::semantic::modifiers::{has_modifier, is_expect};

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

/// Whether `node` is an anonymous object, or a declaration within one or
/// within executable code. kotlinc calls these local.
fn is_local(node: &SyntaxNode) -> bool {
    node.ancestors().any(|around| {
        matches!(
            around.kind(),
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR | SyntaxKind::KT_OBJECT_LITERAL
        )
    })
}

/// The simple name that the supertype `ty` is written with, without its type
/// arguments, or its whole text when it names no classifier.
fn supertype_name(ty: &SyntaxNode, type_ref: &TypeRef) -> SmolStr {
    match type_ref.unannotated() {
        TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
        _ => SmolStr::new(significant_text(ty)),
    }
}

/// The package of the checked file, as a message shows it.
fn own_package(cx: &SemanticContext<'_>) -> SmolStr {
    let imports = cx.import_map();
    let segments = imports.package.iter().flat_map(|name| name.segments());
    package_display(
        &segments
            .map(|segment| segment.as_str())
            .collect::<Vec<_>>()
            .join("."),
    )
}

/// A package as a message shows it: `<default>` for the unnamed one.
fn package_display(package: &str) -> SmolStr {
    if package.is_empty() {
        SmolStr::new_static("<default>")
    } else {
        SmolStr::new(package)
    }
}

/// The module that declares `origin`, when it isn't the module of the checked
/// file. A class file belongs to a library's. A module that isn't known for
/// either file gives no answer.
fn other_module_of(cx: &SemanticContext<'_>, origin: &DeclOrigin) -> Option<SmolStr> {
    let DeclOrigin::Source(declaring) = origin else {
        return Some(SmolStr::new_static("<library>"));
    };
    let assignments = cx.db().module_assignments()?;
    let own = assignments.module_of(cx.db(), cx.file().file_id(cx.db()))?;
    assignments
        .module_of(cx.db(), *declaring)
        .filter(|module| *module != own)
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

/// K13002, K13013–K13018 and the edges of themes 14 and 16: what a Kotlin
/// supertype list can't hold, each condition under its own code.
///
/// A nullable supertype, a type parameter, an initializer in an interface and
/// a `by` clause where none is allowed show in the source. The other
/// conditions read the declaration the supertype resolves to, in source or in
/// a class file, and stay silent when it doesn't resolve. One supertype can
/// break several rules, which kotlinc reports side by side; only a type
/// parameter has nothing further to check.
pub struct KotlinSupertypeListCheck;

impl SemanticCheck for KotlinSupertypeListCheck {
    fn name(&self) -> &'static str {
        "KotlinSupertypeListCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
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
        let Some(owner) = node.parent() else {
            return;
        };
        let mut seen = FxHashSet::default();
        // Only one supertype may be a class. kotlinc counts one that can't be
        // extended, and counts in an interface, an enum class and a value
        // class too.
        let mut has_class = false;
        let is_class = owner.kind() == SyntaxKind::KT_CLASS_DECL;
        // An interface's supertypes are never initialized: a constructor call in
        // its supertype list is `SUPERTYPE_INITIALIZED_IN_INTERFACE`.
        let in_interface = is_class
            && owner
                .children_with_tokens()
                .any(|c| c.kind() == SyntaxKind::KT_INTERFACE_KW);
        // An `enum class` implicitly extends `kotlin.Enum`, so it may only
        // implement interfaces; any class supertype is `CLASS_IN_SUPERTYPE_FOR_ENUM`.
        let in_enum = is_class && has_modifier(&owner, "enum");
        // A `value`/inline class may only implement interfaces (K14026).
        let in_value_class = is_class
            && !in_interface
            && !in_enum
            && !has_modifier(&owner, "annotation")
            && (has_modifier(&owner, "value") || has_modifier(&owner, "inline"));
        // An `expect` declaration has no implementation, so it cannot
        // implement a supertype by delegation.
        let in_expect = is_expect(&owner);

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
            let type_ref = vlie_item_tree::kotlin_type_ref(&ty);
            let name = || supertype_name(&ty, &type_ref);

            // A `by` clause makes this an interface-delegation specifier
            // (`: I by d`). `by` is a soft keyword tokenized as an `IDENT`.
            let has_by = spec.children_with_tokens().any(|c| {
                c.as_token()
                    .is_some_and(|t| t.kind() == SyntaxKind::IDENT && t.text() == "by")
            });

            // K16002, K16005 and K13002 show in the source: neither an
            // interface nor an `expect` declaration may use `by`, and an
            // interface can't initialize a supertype (`interface I : Base()`).
            // They fire when the supertype doesn't resolve, and the rules for
            // the supertype itself apply beside them.
            let initialized = spec
                .children()
                .any(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST);
            for (violated, kind) in [
                (
                    has_by && in_interface,
                    DiagnosticKind::KDelegationInInterface,
                ),
                (
                    has_by && in_expect,
                    DiagnosticKind::KDelegationInExpectClass,
                ),
                (
                    initialized && in_interface,
                    DiagnosticKind::KSupertypeInitializedInInterface,
                ),
            ] {
                if violated {
                    out.push(Diagnostic::with_args(kind, ty.text_range(), [name()]));
                }
            }

            // A type parameter names no class or interface, also as `T?`.
            if names_type_parameter(cx, &ty, &type_ref) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSupertypeNotAClassOrInterface,
                    ty.text_range(),
                    [name()],
                ));
                continue;
            }

            if ty.kind() == SyntaxKind::KT_NULLABLE_TYPE {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KNullableSupertype,
                    ty.text_range(),
                    [SmolStr::new(significant_text(&ty))],
                ));
            }

            // Resolve the supertype; the conditions below need its declaration.
            let Some(tid) = cx.resolve_type_ref_at(&ty, &type_ref) else {
                continue;
            };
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

            // Only a declaration in the package and the module of a `sealed`
            // Kotlin type extends it. Extending a sealed Java type is a
            // different rule, and so is a local class (K14029). An edge can
            // also break the rules below.
            if decl.modifiers(cx.db()).contains(Modifiers::SEALED)
                && !declared_in_java(cx, tid)
                && !is_local(&owner)
            {
                let subclass =
                    || owner_name(&owner).unwrap_or_else(|| SmolStr::new_static("Companion"));
                let package = package_display(tid.fqn(cx.db()).package.as_str());
                if package != own_package(cx) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KSealedInheritorInDifferentPackage,
                        ty.text_range(),
                        [subclass(), package, name()],
                    ));
                }
                if let Some(module) = other_module_of(cx, &decl.origin())
                    && !decl.modifiers(cx.db()).contains(Modifiers::EXPECT)
                {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KSealedInheritorInDifferentModule,
                        ty.text_range(),
                        [subclass(), module, name()],
                    ));
                }
            }

            // Every other kind than an interface is a class here.
            if kind.is_interface_like() || matches!(kind, DeclKind::Error) {
                continue;
            }
            // An object is a singleton: nothing extends or implements it.
            if matches!(kind, DeclKind::Object | DeclKind::CompanionObject) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSingletonInSupertype,
                    ty.text_range(),
                    [name()],
                ));
            } else if !is_extendable(cx, tid, &decl) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KFinalSupertype,
                    ty.text_range(),
                    [name()],
                ));
            }
            // An enum class extends `kotlin.Enum` and a value class nothing,
            // so each may only implement interfaces.
            for (violated, kind) in [
                (in_enum, DiagnosticKind::KClassInSupertypeForEnum),
                (in_value_class, DiagnosticKind::KValueClassIllegalSupertype),
            ] {
                if violated {
                    out.push(Diagnostic::with_args(kind, ty.text_range(), [name()]));
                }
            }
            // `Any` under an alias is no class of the list for kotlinc, though
            // `Any` itself is.
            if tid.is(cx.db(), WellKnownType::KotlinAny)
                && cx.type_alias_loc_at(&ty, &type_ref).is_some()
            {
                continue;
            }
            if std::mem::replace(&mut has_class, true) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KManyClassesInSupertypeList,
                    ty.text_range(),
                    [name()],
                ));
            }
        }
    }
}

/// Whether the supertype `ty` is written as a type parameter in scope, which
/// no nearer local class hides.
fn names_type_parameter(cx: &SemanticContext<'_>, ty: &SyntaxNode, type_ref: &TypeRef) -> bool {
    let TypeRef::Named {
        qualifier, name, ..
    } = type_ref.unannotated()
    else {
        return false;
    };
    qualifier.is_empty()
        && (kotlin_type_parameter_at(ty, type_ref) || is_header_type_parameter(ty, name.as_str()))
        && !cx.local_type_in_scope(ty, name.as_str())
}

/// Whether the class `tid` can have a subclass. An enum class, an annotation
/// class and a record can't. A Kotlin source class can when it is marked
/// `open`, `abstract` or `sealed`. A Java class, and any class of a class
/// file, can unless its modifiers say `final`: bytecode maps
/// `Modality::Final`, and leaves an open class unmarked.
fn is_extendable(cx: &SemanticContext<'_>, tid: TypeId<'_>, decl: &TypeDecl) -> bool {
    if matches!(
        decl.kind(cx.db()),
        DeclKind::Enum | DeclKind::AnnotationDecl | DeclKind::Record
    ) {
        return false;
    }
    let modifiers = decl.modifiers(cx.db());
    if declared_in_java(cx, tid) || matches!(decl.origin(), DeclOrigin::Bytecode) {
        !modifiers.contains(Modifiers::FINAL)
    } else {
        modifiers.contains(Modifiers::OPEN)
            || modifiers.contains(Modifiers::ABSTRACT)
            || modifiers.contains(Modifiers::SEALED)
    }
}
