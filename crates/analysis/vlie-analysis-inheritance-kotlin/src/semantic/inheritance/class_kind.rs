// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-kind checks over resolved inherited members and types (theme K14).

use super::*;

// ── K14025 KValueClassRecursiveContainment ──────────────────────────────────

/// The type of the one parameter that the primary constructor of a value class
/// has (K14010). The collector lists a primary constructor first.
fn value_class_param_type(item: &ClassItem) -> Option<&TypeRef> {
    match item.members.first()? {
        MemberItem::Constructor(ctor) if ctor.modifiers.contains(Modifiers::PRIMARY) => {
            match &ctor.params[..] {
                [only] => Some(&only.type_ref),
                _ => None,
            }
        }
        _ => None,
    }
}

/// K14025 — a `value`/inline class whose primary-constructor parameter type
/// leads, through a chain of value classes, to itself or into a cycle.
///
/// The walk starts at the value class and follows the type of the one
/// parameter of each class it reaches, resolved where that class is declared,
/// as a chain can span files. It ends without a report at a type that doesn't
/// resolve, at one that isn't a value class of one parameter and at one from a
/// class file. It passes no class twice, so it always ends.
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

        let mut visited = FxHashSet::from_iter([start]);
        let mut current = start;
        loop {
            let Some(next) = class_item_of(cx, current)
                .filter(|item| item.modifiers.is_value_class())
                .and_then(value_class_param_type)
                .and_then(|param| {
                    vlie_name_resolution::resolve_type_ref_in_class_in(
                        cx.db(),
                        cx.view(),
                        current,
                        param,
                    )
                })
            else {
                return;
            };

            // A chain that comes back to any class it has passed never ends,
            // whether or not that class is the one it started from.
            if !visited.insert(next) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KValueClassRecursiveContainment,
                    name_node.text_range(),
                    [name],
                ));
                return;
            }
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
/// Complements `vlie-parse-queries`'s CST check (`FunInterfaceInvalidMembers`), which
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
        if !this_item.modifiers.contains(Modifiers::FUN) {
            return;
        }
        // Standalone `fun interface` declarations (no supertypes) are handled
        // completely by `vlie-parse-queries`'s CST check.
        if this_item.superclass.is_none() && this_item.interfaces.is_empty() {
            return;
        }
        // If the interface directly declares more than one abstract method,
        // `vlie-parse-queries` already emitted K14007; skip to avoid duplicates.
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
            out.push(Diagnostic::new(
                DiagnosticKind::KFunInterfaceInvalidMembers,
                name_node.text_range(),
            ));
        }
    }
}

// ── K14029 KSealedSupertypeInLocalClass ─────────────────────────────────────

/// K14029 — a local class, a local object or an anonymous object extends a
/// `sealed` class or interface. Sealed hierarchies must be closed at compile
/// time within known files, which a local subclass defeats. A class that
/// extends several is reported at the first, as kotlinc does.
///
/// An unresolved supertype suppresses the check for that edge.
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
        &[
            SyntaxKind::KT_CLASS_DECL,
            SyntaxKind::KT_OBJECT_DECL,
            SyntaxKind::KT_OBJECT_LITERAL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !is_local(node) {
            return;
        }
        let Some(list) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)
        else {
            return;
        };
        let local_name = if node.kind() == SyntaxKind::KT_OBJECT_LITERAL {
            SmolStr::new_static("object")
        } else {
            owner_name(node).unwrap_or_default()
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
            let type_ref = vlie_item_tree::kotlin_type_ref(&ty);
            let Some(tid) = cx.resolve_type_ref_at(&ty, &type_ref) else {
                continue;
            };
            let decl = cx.type_decl(tid);
            if !decl.modifiers(cx.db()).contains(Modifiers::SEALED) {
                continue;
            }
            out.push(Diagnostic::with_args(
                DiagnosticKind::KSealedSupertypeInLocalClass,
                ty.text_range(),
                [supertype_name(&ty, &type_ref), local_name],
            ));
            return;
        }
    }
}

// ── K14033/K14034 DataClassError (inherited-member facets, G6) ──────────────

/// The inherited members that each generated member of a class overrides,
/// without those that a member the class writes itself overrides.
///
/// `members` gives every declared member once, whether the compiler generates
/// it, and the inherited members it overrides. Nothing else is read, so the
/// work doesn't grow with what the class inherits. A generated member that is
/// left with nothing to override isn't in the result.
pub fn generated_overrides<M, E: IntoIterator<Item = usize>>(
    members: impl IntoIterator<Item = (M, bool, E)>,
) -> Vec<(M, Vec<usize>)> {
    let mut written = FxHashSet::default();
    let mut generated = Vec::new();
    for (member, is_generated, overridden) in members {
        if is_generated {
            generated.push((member, overridden.into_iter().collect::<Vec<_>>()));
        } else {
            written.extend(overridden);
        }
    }
    for (_, overridden) in &mut generated {
        overridden.retain(|inherited| !written.contains(inherited));
    }
    generated.retain(|(_, overridden)| !overridden.is_empty());
    generated
}

/// K14033 and K14034 check the data class's generated methods against
/// the inherited declarations that they override. The collector supplies
/// the methods only when every primary parameter is a property. A method
/// the class writes itself owns its exact signature (K14021).
///
/// - A member with another signature (parameter count or types, or type
///   parameters) is an overload and is left alone. One with the generated
///   signature conflicts (`K14033`) when it is `final`, or when its return
///   type isn't a supertype of the generated member's: that of the property
///   for a `componentN`, and the class for `copy`. A final member is named
///   before one of another type, whatever order the supertypes have.
/// - Every parameter of the generated `copy` has a default value, which an
///   override can't give, so `copy` also breaks `K14034` over any inherited
///   member of its signature. `componentN` has no parameters.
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
        let Some(table) = supertype_table(cx, node) else {
            return;
        };
        if !table.complete {
            return;
        }

        // Override edges already account for visibility, substitution,
        // Java platform types and the generated parameter list. A written
        // overload only takes precedence on the same inherited edge.
        let members = table
            .declared
            .iter()
            .zip(&table.overrides)
            .filter_map(|(member, edges)| {
                let item = this_item.members.get(member.index as usize)?;
                Some((
                    member,
                    item.is_generated(),
                    edges.overridden.iter().copied(),
                ))
            });
        let mut comparer = Comparer::new(cx.db(), cx.view(), tid);
        for (member, overridden) in generated_overrides(members) {
            let mut inherited = overridden.iter().map(|&index| &table.inherited[index]);
            let first = inherited.clone().next();
            let conflict = inherited
                .clone()
                .find(|above| above.is_final)
                .or_else(|| inherited.find(|above| !comparer.conforms(member, above)));
            if let Some(conflict) = conflict {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDataClassInheritedMemberConflict,
                    name_node.text_range(),
                    [
                        SmolStr::new(member.name.as_str()),
                        conflict.owner_name(cx.db()),
                    ],
                ));
            }
            if let Some(first) = first.filter(|_| member.name.as_str() == "copy") {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDataClassCopyOverrideDefaultValues,
                    name_node.text_range(),
                    [first.owner_name(cx.db())],
                ));
            }
        }
    }
}
