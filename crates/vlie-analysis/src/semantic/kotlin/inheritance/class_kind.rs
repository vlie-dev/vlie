// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-kind checks over resolved inherited members and types (theme K14).

use super::*;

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
/// `KotlinCyclicInheritanceCheck` walks over supertypes): starting from the
/// value class's single primary-constructor parameter type, resolve it; if it
/// is itself a source value class, read *that* class's parameter type and
/// repeat, re-resolving each step against the declaring file's own import map
/// (a chain can span files). The walk bails (emits nothing) the instant any
/// step's type does not resolve to a source declaration, is not itself a
/// value class with exactly one structurally-valid primary-constructor
/// parameter, or is opaque/classpath — sound-by-bailing, exactly like the
/// cyclic-inheritance check. A visited-`TypeId` set and node budget guarantee
/// termination; a chain that passes through a **non**-value-class type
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

        let mut visited = FxHashSet::from_iter([start]);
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
/// A hybrid check: `is_in_executable_scope` is the structural local-scope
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
            let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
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
/// `value_class_param_type` relies on for value classes. `None` when the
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
/// `DataClassOwnMemberConflict`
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
        let own_names: FxHashSet<&str> = this_item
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
        targets.extend((1..=n).map(|i| (format!("component{i}"), 0)));

        for (target_name, expected_arity) in targets {
            if own_names.contains(target_name.as_str()) {
                continue;
            }
            // Only a member of the generated signature conflicts; any other
            // is an overload.
            let Some(inherited) = table.inherited.iter().find(|m| {
                !m.from_any
                    && !m.inaccessible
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
