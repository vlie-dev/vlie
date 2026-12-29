// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin overriding and inheritance semantic checks (themes `K13` and
//! `K14`): supertype-list, override and member-conflict rules over the
//! resolved model, with ranges from the CST.

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_common::{Diagnostic, DiagnosticKind, Language, SyntaxKind};

use vlie_def::{
    ClassItem, ClassKind, DeclKind, DeclarationNodeTable, MemberItem, Modifiers, PackageName,
    TypeRef,
};
use vlie_infer::{Comparer, OverrideTable, TableMember};
use vlie_parser::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};

use crate::semantic::common::{
    MAX_SUPERTYPE_NODES, class_item_of, declared_class, last_ident, significant_text,
};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, is_header_type_parameter};

use super::generics::type_param_names_in_scope;
use super::modifiers::{has_modifier, is_expect};
use super::receivers;

mod override_rules;
mod super_calls;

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
    Some(vlie_infer::override_table(cx.db(), cx.view(), tid))
}

/// The members a type declares and inherits, `Any`'s aside.
fn members_of<'a, 'db>(
    table: &'a OverrideTable<'db>,
) -> impl Iterator<Item = &'a TableMember<'db>> {
    table
        .declared
        .iter()
        .chain(&table.inherited)
        .filter(|m| !m.from_any && !m.inaccessible)
}

/// Whether `tid` is a Java declaration, in source or on the classpath.
fn declared_in_java(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    vlie_def::declaring_language(cx.db(), cx.view(), tid) == Some(Language::Java)
}

/// The simple name (`KT_NAME` → `IDENT`) of a Kotlin class or object
/// declaration.
fn owner_name(node: &SyntaxNode) -> Option<SmolStr> {
    let name_node = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
    name_node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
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

// ── K14025 KValueClassRecursiveContainment ──────────────────────────────────

/// The primary constructor of `item`, if it has exactly one parameter — the
/// shape a value class's primary constructor must have, structurally enforced
/// by `K14010 ValueClassInvalidParameters`. When present, the primary
/// constructor is always the first member the collector emits (see
/// `collect_class` in `crates/vlie-def/src/collector/kotlin/decl.rs`).
fn value_class_param_type(item: &ClassItem) -> Option<&TypeRef> {
    match item.members.first()? {
        MemberItem::Constructor(ctor) if ctor.params.len() == 1 => Some(&ctor.params[0].type_ref),
        _ => None,
    }
}

/// K14025 — a `value`/inline class whose primary-constructor parameter type
/// leads, through a chain of value classes, to itself or into a cycle.
///
/// A BFS-style walk over parameter types (rather than supertypes, as
/// [`KotlinCyclicInheritanceCheck`] walks over supertypes): starting from the
/// value class's single primary-constructor parameter type, resolve it; if it
/// is itself a source value class, read *that* class's parameter type and
/// repeat, re-resolving each step against the declaring file's own import map
/// (a chain can span files). The walk bails (emits nothing) the instant any
/// step's type does not resolve to a source declaration, is not itself a
/// value class with exactly one structurally-valid primary-constructor
/// parameter, or is opaque/classpath — sound-by-bailing, exactly like the
/// cyclic-inheritance check. A visited-`TypeId` set guarantees termination
/// without a depth cap; a chain that passes through a **non**-value-class type
/// (a plain class or interface) also bails, since only a chain of value
/// classes can recur.
pub struct KotlinValueClassRecursiveContainmentCheck;

impl SemanticCheck for KotlinValueClassRecursiveContainmentCheck {
    fn name(&self) -> &'static str {
        "KotlinValueClassRecursiveContainmentCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KValueClassRecursiveContainment]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinValueClassRecursiveContainmentVisitor)
    }
}

struct KotlinValueClassRecursiveContainmentVisitor;

impl SemanticVisitor for KotlinValueClassRecursiveContainmentVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(name) = last_ident(&name_node) else {
            return;
        };
        let Some(start) = declared_class(cx, node) else {
            return;
        };
        if !cx.type_decl(start).modifiers(cx.db()).is_value_class() {
            return;
        }

        let mut visited = vec![start];
        let mut current = start;
        let mut budget = MAX_SUPERTYPE_NODES;
        loop {
            if budget == 0 {
                return;
            }
            budget -= 1;

            let Some(item) = class_item_of(cx, current) else {
                return;
            };
            if !item.modifiers.is_value_class() {
                return;
            }
            let Some(param_type) = value_class_param_type(&item) else {
                return;
            };
            let Some(next) =
                vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), current, param_type)
            else {
                return;
            };

            // A chain that comes back to any class it has passed never ends,
            // whether or not that class is the one it started from.
            if visited.contains(&next) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KValueClassRecursiveContainment,
                    name_node.text_range(),
                    [name],
                ));
                return;
            }
            visited.push(next);
            current = next;
        }
    }
}

// ── K14007 KFunInterfaceInvalidMembers (inherited-member facet) ──────────────

/// How many abstract signatures a `fun interface` has after overriding;
/// `None` when the hierarchy is incomplete.
fn sam_abstract_count(table: &OverrideTable<'_>) -> Option<usize> {
    // An undecided signature may or may not be one the count already has.
    let undecided = table.overrides.iter().any(|o| o.uncertain)
        || table.slots.iter().any(|slot| slot.uncertain);
    if !table.complete || undecided {
        return None;
    }
    let inherited = table
        .slots
        .iter()
        .filter(|slot| !slot.declared)
        .filter(|slot| {
            let mut members = slot.members.iter().map(|&m| &table.inherited[m]);
            // A Java interface may restate a method of `Any`, which leaves it
            // implemented; a Kotlin interface that does so asks for it again.
            let of_any = members.clone().any(|m| m.from_any);
            !members.clone().any(|m| m.property)
                && members.any(|m| m.is_abstract && !(of_any && m.is_java))
        })
        .count();
    let declared = table
        .declared
        .iter()
        .filter(|member| !member.property && member.is_abstract)
        .count();
    Some(inherited + declared)
}

/// K14007 — a Kotlin `fun interface` with supertypes whose effective abstract
/// method count across its full supertype closure is not equal to 1.
///
/// Complements `vlie-parser`'s CST check (`FunInterfaceInvalidMembers`), which
/// handles standalone `fun interface` declarations and any `fun interface`
/// declaring more than one abstract method directly. This pass resolves
/// inherited signatures and applies overrides in supertype order. An
/// incomplete signature or hierarchy leaves the count unknown.
pub struct KotlinFunInterfaceInheritedMembersCheck;

impl SemanticCheck for KotlinFunInterfaceInheritedMembersCheck {
    fn name(&self) -> &'static str {
        "KotlinFunInterfaceInheritedMembersCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KFunInterfaceInvalidMembers]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinFunInterfaceInheritedMembersVisitor)
    }
}

struct KotlinFunInterfaceInheritedMembersVisitor;

impl SemanticVisitor for KotlinFunInterfaceInheritedMembersVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::KT_INTERFACE_KW)
        {
            return;
        }
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        if this_item.kind != vlie_def::ClassKind::Interface
            || !this_item.modifiers.contains(Modifiers::FUN)
        {
            return;
        }
        // Standalone `fun interface` declarations (no supertypes) are handled
        // completely by `vlie-parser`'s CST check.
        if this_item.superclass.is_none() && this_item.interfaces.is_empty() {
            return;
        }
        // If the interface directly declares more than one abstract method,
        // `vlie-parser` already emitted K14007; skip to avoid duplicates.
        let own_abstract_raw = this_item
            .members
            .iter()
            .filter(|m| {
                matches!(
                    m,
                    MemberItem::Method(f) if f.modifiers.contains(Modifiers::ABSTRACT)
                )
            })
            .count();
        if own_abstract_raw > 1 {
            return;
        }

        if supertype_table(cx, node)
            .and_then(|table| sam_abstract_count(&table))
            .is_some_and(|count| count != 1)
        {
            let range = name_node
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text_range())
                .unwrap_or_else(|| name_node.text_range());
            out.push(Diagnostic::new(
                DiagnosticKind::KFunInterfaceInvalidMembers,
                range,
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
        let mut seen: Vec<TypeId<'_>> = Vec::new();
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
            let written = significant_text(&ty);
            if type_param_names_in_scope(node)
                .iter()
                .any(|param| param.as_str() == written)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSupertypeNotAClassOrInterface,
                    ty.text_range(),
                    [SmolStr::new(written)],
                ));
                continue;
            }

            // Resolve the supertype; the conditions below need its declaration.
            let type_ref = vlie_def::kotlin_type_ref(&ty);
            let Some(tid) = cx.resolve_type_ref_at(&ty, &type_ref) else {
                // A type parameter is no class: the one name a header
                // resolves to none that is still wrong as a supertype.
                if let TypeRef::Named {
                    qualifier, name, ..
                } = &type_ref
                    && qualifier.is_empty()
                    && is_header_type_parameter(&ty, name.as_str())
                {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KSupertypeNotAClassOrInterface,
                        ty.text_range(),
                        [SmolStr::new(name.as_str())],
                    ));
                }
                continue;
            };
            let name = || last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));

            let decl = cx.type_decl(tid);
            let kind = decl.kind(cx.db());

            // K16001: `by` delegation must target an interface. The checks of
            // the supertype itself follow, as kotlinc reports both.
            if has_by
                && !kind.is_interface_like()
                && !matches!(kind, DeclKind::TypeAlias | DeclKind::Error)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDelegationNotToInterface,
                    ty.text_range(),
                    [name()],
                ));
            }

            // Listed twice: reported beside whatever else the edge breaks, as
            // a repeated class is also a second class.
            if seen.contains(&tid) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSupertypeAppearsTwice,
                    ty.text_range(),
                    [name()],
                ));
            } else {
                seen.push(tid);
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
                let sealed_fim = vlie_resolve::file_import_map(cx.db(), sealed_sf);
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

// ── K14029 KSealedSupertypeInLocalClass ─────────────────────────────────────

/// Whether `node` sits inside an executable scope — a statement block or a
/// lambda body — rather than at the top level or a class/object/interface
/// body. Mirrors `is_in_executable_scope` in
/// `crates/vlie-parser/src/analysis/kotlin/class_object.rs` (the syntax-check
/// arm's structural local-scope signal), ported here because this check also
/// needs resolution to confirm the supertype is `sealed`.
fn is_in_executable_scope(node: &SyntaxNode) -> bool {
    node.ancestors().any(|anc| {
        matches!(
            anc.kind(),
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR
        )
    })
}

/// K14029 — a local class or object (declared inside an executable scope)
/// extends a `sealed` class or interface. Sealed hierarchies must be closed at
/// compile time within known files, which a local subclass defeats.
///
/// A hybrid check: [`is_in_executable_scope`] is the structural local-scope
/// signal, combined with a resolution step confirming the supertype is
/// actually `sealed` (`Modifiers::SEALED` on the resolved declaration). An
/// unresolved supertype suppresses the check for that edge.
pub struct KotlinSealedSupertypeInLocalClassCheck;

impl SemanticCheck for KotlinSealedSupertypeInLocalClassCheck {
    fn name(&self) -> &'static str {
        "KotlinSealedSupertypeInLocalClassCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KSealedSupertypeInLocalClass]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinSealedSupertypeInLocalClassVisitor)
    }
}

struct KotlinSealedSupertypeInLocalClassVisitor;

impl SemanticVisitor for KotlinSealedSupertypeInLocalClassVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL, SyntaxKind::KT_OBJECT_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !is_in_executable_scope(node) {
            return;
        }
        let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        else {
            return;
        };
        let Some(local_name) = owner_name(node) else {
            return;
        };
        for spec in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        {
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
            let type_ref = vlie_def::kotlin_type_ref(&ty);
            let Some(tid) = cx.resolve_type_ref_at(&ty, &type_ref) else {
                continue;
            };
            let decl = cx.type_decl(tid);
            if !decl.modifiers(cx.db()).contains(Modifiers::SEALED) {
                continue;
            }
            let sealed_name =
                last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));
            out.push(Diagnostic::with_args(
                DiagnosticKind::KSealedSupertypeInLocalClass,
                ty.text_range(),
                [sealed_name, local_name.clone()],
            ));
        }
    }
}

// ── K14033/K14034 DataClassError (inherited-member facets, G6) ──────────────

/// The primary-constructor parameter count for a `data class`'s own
/// `ClassItem`, when it declares one — the primary constructor is always the
/// first member the collector emits (see `collect_class` in
/// `crates/vlie-def/src/collector/kotlin/decl.rs`), the same convention
/// [`value_class_param_type`] relies on for value classes. `None` when the
/// class has no primary constructor at all (already flagged structurally by
/// `K14004 DataClassWithoutPrimaryConstructor`).
fn data_class_primary_ctor_arity(item: &ClassItem) -> Option<usize> {
    match item.members.first()? {
        MemberItem::Constructor(ctor) => Some(ctor.params.len()),
        _ => None,
    }
}

/// `K14033 DataClassInheritedMemberConflict` / `K14034
/// DataClassCopyOverrideDefaultValues` — the two model-level `data class`
/// facets that needed the flattened inherited-member set (G6): a synthesized
/// `copy`/`componentN` member conflicting with a member of the same name
/// **inherited** from a
/// supertype (as opposed to one declared in the class's own body, which is
/// [`DataClassOwnMemberConflict`](../../../../project/specs/SPC-1650-kotlin-class-kind-diagnostics.md)
/// (`K14021`)), and `copy`'s always-present default parameter values
/// conflicting with an inherited, otherwise-overridable `copy`.
///
/// Reads the class's override table: for each name the
/// compiler would synthesize (`copy`, and `component1`..`componentN` for a
/// primary constructor of `N` parameters), skip it if the class declares that
/// name itself (own-body territory, `K14021`'s concern — the compiler never
/// synthesizes a member the class already declares), then look up the first
/// inherited method of that name (staying silent when the table is
/// incomplete):
///
/// - A member with another signature (parameter count or types, or type
///   parameters) is an overload and is left alone. One with the generated
///   signature that is `final` cannot be overridden, so `K14033` fires.
/// - For `copy` specifically, when the inherited member's signature matches
///   *and* it is overridable: the synthesized `copy` would then be a legal
///   override by shape, but every one of its `N` parameters always carries a
///   default value (each maps to a primary-constructor property), and Kotlin
///   never allows an overriding function to declare default parameter
///   values — so `K14034` fires instead. `componentI` never carries
///   parameters, so this second facet cannot arise for it.
///
/// Compiler ref: FIR `DATA_CLASS_OVERRIDE_CONFLICT` (`K14033`),
/// `DATA_CLASS_OVERRIDE_DEFAULT_VALUES` (`K14034`).
pub struct KotlinDataClassInheritedMemberCheck;

impl SemanticCheck for KotlinDataClassInheritedMemberCheck {
    fn name(&self) -> &'static str {
        "KotlinDataClassInheritedMemberCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KDataClassInheritedMemberConflict,
            DiagnosticKind::KDataClassCopyOverrideDefaultValues,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinDataClassInheritedMemberVisitor)
    }
}

struct KotlinDataClassInheritedMemberVisitor;

impl SemanticVisitor for KotlinDataClassInheritedMemberVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        if !this_item.modifiers.contains(Modifiers::DATA) {
            return;
        }
        let Some(n) = data_class_primary_ctor_arity(&this_item) else {
            return;
        };
        if n == 0 {
            // No primary-constructor properties: already flagged structurally
            // by `K14004`; nothing is synthesized to conflict with here.
            return;
        }

        // Names the class declares directly in its own body — `K14021`'s
        // territory. A self-declared `copy`/`componentN` replaces the
        // synthesized one entirely, so no inherited member of that name is
        // ever synthesized against.
        let own_names: rustc_hash::FxHashSet<&str> = this_item
            .members
            .iter()
            .filter(|m| !m.is_generated())
            .filter_map(|m| match m {
                MemberItem::Method(f) => Some(f.name.as_str()),
                _ => None,
            })
            .collect();

        let Some(table) = supertype_table(cx, node) else {
            return;
        };
        if !table.complete {
            return;
        }

        // The generated `copy` takes the primary constructor's property types.
        let copy_types: Vec<_> = this_item
            .members
            .first()
            .into_iter()
            .flat_map(|m| match m {
                MemberItem::Constructor(ctor) => &ctor.params[..],
                _ => &[],
            })
            .map(|param| {
                table
                    .declared
                    .iter()
                    .find(|m| m.property && m.name == param.name)
                    .and_then(|m| m.ty)
            })
            .collect();

        let mut targets: Vec<(String, usize)> = vec![(String::from("copy"), n)];
        targets.extend((1..=n as u32).map(|i| (format!("component{i}"), 0)));

        for (target_name, expected_arity) in targets {
            if own_names.contains(target_name.as_str()) {
                continue;
            }
            // Only a member of the generated signature conflicts; any other
            // is an overload.
            let Some(inherited) = table.inherited.iter().find(|m| {
                !m.from_any
                    && !m.property
                    && !m.extension
                    && m.receivers.is_empty()
                    && m.name.as_str() == target_name
                    && m.parameters.len() == expected_arity
                    && m.type_parameters() == 0
                    && m.parameters.iter().zip(&copy_types).all(|(p, own)| {
                        !p.vararg
                            && matches!((p.ty, *own), (Some(a), Some(b))
                                if a == b
                                    || m.is_java
                                        && a.with_nullability_stripped(cx.db())
                                            == b.with_nullability_stripped(cx.db()))
                    })
            }) else {
                continue;
            };
            let owner = inherited.owner_name(cx.db());
            if inherited.is_final {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDataClassInheritedMemberConflict,
                    name_node.text_range(),
                    [SmolStr::new(target_name.as_str()), owner],
                ));
            } else if target_name == "copy" {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDataClassCopyOverrideDefaultValues,
                    name_node.text_range(),
                    [owner],
                ));
            }
        }
    }
}
