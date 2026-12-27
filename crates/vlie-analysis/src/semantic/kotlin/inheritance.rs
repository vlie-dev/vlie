// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin overriding and inheritance semantic checks (themes `K13` and
//! `K14`): supertype-list, override and member-conflict rules over the
//! resolved model, with ranges from the CST.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language, SyntaxKind};
use vlie_def::{ClassItem, DeclKind, MemberItem, Modifiers, Name, PackageName, TypeRef};
use vlie_parser::SyntaxNode;
use vlie_salsa::{DeclOrigin, TypeId};

use crate::semantic::common::{
    MAX_SUPERTYPE_NODES, applied, class_item_of, declared_class, is_interface, last_ident,
    params_match, significant_text,
};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::receivers;

/// Whether a `KT_CLASS_DECL` carries the `enum` soft keyword in its modifier
/// list, tokenized as a plain `IDENT`.
fn class_is_enum(class: &SyntaxNode) -> bool {
    class
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|ml| ml.children_with_tokens())
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "enum")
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
/// Structural: it resolves each supertype reference to its declaration and walks
/// the closure, needing no member signatures or type inference — the sound subset
/// of theme 13. A supertype that does not resolve (e.g. an unavailable dependency)
/// simply stops that branch of the walk, so the check never fires on incomplete
/// information.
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
        let Some(start) = declared_class(cx, node) else {
            return;
        };

        // Iterative supertype BFS from `start`; a cycle exists iff we reach it
        // again. Every id shares this call's `'db`.
        let mut worklist = vec![start];
        let mut seen = vec![start];
        let mut budget = MAX_SUPERTYPE_NODES;
        let mut cyclic = false;
        while let Some(tid) = worklist.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(item) = class_item_of(cx, tid) else {
                continue;
            };
            for sref in item.superclass.iter().chain(item.interfaces.iter()) {
                let Some(sid) =
                    vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), tid, sref)
                else {
                    continue;
                };
                if sid == start {
                    cyclic = true;
                    break;
                }
                if !seen.contains(&sid) {
                    seen.push(sid);
                    worklist.push(sid);
                }
            }
            if cyclic {
                break;
            }
        }

        if cyclic {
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

/// K14025 — a `value`/inline class whose primary-constructor parameter type is
/// itself, directly or through a chain of other value classes.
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
        if !cx
            .type_decl(start)
            .modifiers(cx.db())
            .contains(Modifiers::VALUE)
        {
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
            if !item.modifiers.contains(Modifiers::VALUE) {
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

            if next == start {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KValueClassRecursiveContainment,
                    name_node.text_range(),
                    [name],
                ));
                return;
            }
            if visited.contains(&next) {
                // A cycle exists but does not pass through `start` — not this
                // class's concern; stay sound and silent.
                return;
            }
            visited.push(next);
            current = next;
        }
    }
}

// ── K14007 KFunInterfaceInvalidMembers (inherited-member facet) ──────────────

#[derive(PartialEq, Eq, Hash)]
struct SamSignature<'db> {
    name: Name,
    receiver: Option<vlie_types::Type<'db>>,
    params: Vec<(vlie_types::Type<'db>, bool)>,
    suspend: bool,
}

impl<'db> SamSignature<'db> {
    fn is_any_method(&self, db: &dyn vlie_salsa::Db) -> bool {
        if self.receiver.is_some() || self.suspend {
            return false;
        }
        match (self.name.as_str(), self.params.as_slice()) {
            ("hashCode" | "toString", []) => true,
            ("equals", [(ty, false)]) => {
                ty.nullability(db) == vlie_types::Nullability::Nullable
                    && matches!(ty.kind(db), vlie_types::TypeKind::Applied { base, .. }
                        if Some(*base) == vlie_def::resolve_type_id(db, "kotlin", "Any"))
            }
            _ => false,
        }
    }

    /// Compare a Java signature in the Kotlin reader's type system,
    /// including platform nullability and generic arguments.
    fn matches_java(&self, other: &Self, checker: &mut vlie_infer::SubtypeChecker<'db>) -> bool {
        self.name == other.name
            && self.receiver == other.receiver
            && self.suspend == other.suspend
            && self.params.len() == other.params.len()
            && self.params.iter().zip(&other.params).all(
                |(&(kotlin, k_vararg), &(java, j_vararg))| {
                    k_vararg == j_vararg && checker.kotlin_override_parameter_matches(kotlin, java)
                },
            )
    }
}

/// Kotlin functional interfaces count distinct abstract signatures after
/// overriding. Process ancestors before descendants so even an abstract
/// redeclaration of a default replaces the inherited implementation.
fn sam_abstract_count<'db>(cx: &SemanticContext<'db>, class: TypeId<'db>) -> Option<usize> {
    let mut methods: rustc_hash::FxHashMap<SamSignature<'db>, (bool, TypeId<'db>)> =
        rustc_hash::FxHashMap::default();
    let mut seen = rustc_hash::FxHashSet::default();
    let mut pending = vec![(applied(cx.db(), class), None::<ClassItem>)];
    while let Some((receiver, ready)) = pending.pop() {
        let resolve = |ty: &TypeRef| vlie_infer::kotlin_member_type(cx.db(), receiver, ty);
        let vlie_types::TypeKind::Applied { base, .. } = receiver.kind(cx.db()) else {
            return None;
        };
        let Some(item) = ready else {
            if !seen.insert(*base) {
                continue;
            }
            if seen.len() > MAX_SUPERTYPE_NODES {
                return None;
            }
            let item = class_item_of(cx, *base)?;
            let mut parents = Vec::new();
            for parent in item.superclass.iter().chain(item.interfaces.iter()) {
                if let TypeRef::Function {
                    receiver,
                    params,
                    suspend,
                    ..
                } = parent
                {
                    let params = receiver
                        .iter()
                        .map(Box::as_ref)
                        .chain(params.iter())
                        .map(|ty| Some((resolve(ty)?, false)))
                        .collect::<Option<_>>()?;
                    methods
                        .entry(SamSignature {
                            name: Name::new("invoke"),
                            receiver: None,
                            params,
                            suspend: *suspend,
                        })
                        .or_insert((true, *base));
                } else {
                    parents.push(resolve(parent)?);
                }
            }
            pending.push((receiver, Some(item)));
            pending.extend(parents.into_iter().map(|parent| (parent, None)));
            continue;
        };
        let kotlin_owner = matches!(
            vlie_def::declaring_language(cx.db(), cx.view(), *base),
            Some(Language::Kotlin | Language::KotlinScript)
        );
        for member in &item.members {
            let MemberItem::Method(f) = member else {
                continue;
            };
            if f.visibility == vlie_def::Visibility::Private
                || f.modifiers.contains(Modifiers::STATIC)
            {
                continue;
            }
            let signature = SamSignature {
                name: f.name.clone(),
                receiver: match &f.receiver_type {
                    Some(ty) => Some(resolve(ty)?),
                    None => None,
                },
                params: f
                    .params
                    .iter()
                    .map(|p| {
                        Some((
                            resolve(&p.type_ref)?,
                            p.modifiers.contains(Modifiers::VARARG),
                        ))
                    })
                    .collect::<Option<_>>()?,
                suspend: f.modifiers.contains(Modifiers::SUSPEND),
            };
            if !signature.is_any_method(cx.db()) {
                if kotlin_owner && f.modifiers.contains(Modifiers::OVERRIDE) {
                    let parents =
                        vlie_infer::parameterized_supertypes(cx.db(), cx.view(), receiver);
                    let java_ancestors: rustc_hash::FxHashSet<_> = parents
                        .iter()
                        .filter_map(|parent| match parent.kind(cx.db()) {
                            vlie_types::TypeKind::Applied { base, .. }
                                if vlie_def::declaring_language(cx.db(), cx.view(), *base)
                                    == Some(Language::Java) =>
                            {
                                Some(*base)
                            }
                            _ => None,
                        })
                        .collect();
                    let mut checker = vlie_infer::SubtypeChecker::with_distinct_rigid(
                        cx.db(),
                        cx.view(),
                        rustc_hash::FxHashSet::from_iter([class, *base]),
                    );
                    methods.retain(|inherited, (_, owner)| {
                        !java_ancestors.contains(owner)
                            || !signature.matches_java(inherited, &mut checker)
                    });
                }
                methods.insert(
                    signature,
                    (f.modifiers.contains(Modifiers::ABSTRACT), *base),
                );
            }
        }
    }
    // Two unrelated inherited methods with the same JVM signature count
    // once (e.g. Java int and Kotlin Int). Require exact JVM parameter
    // erasures here as well as compatible Kotlin types: a Java Integer
    // and a Kotlin Int remain distinct without an overriding declaration.
    let (java, kotlin): (Vec<_>, Vec<_>) = methods
        .into_iter()
        .filter_map(|(signature, (is_abstract, owner))| is_abstract.then_some((signature, owner)))
        .partition(|(_, owner)| {
            vlie_def::declaring_language(cx.db(), cx.view(), *owner) == Some(Language::Java)
        });
    let mut checker = vlie_infer::SubtypeChecker::with_distinct_rigid(
        cx.db(),
        cx.view(),
        rustc_hash::FxHashSet::from_iter([class]),
    );
    let unmatched_java =
        java.iter()
            .filter(|(java, _)| {
                !kotlin.iter().any(|(kotlin, _)| {
                    kotlin.matches_java(java, &mut checker)
                        && kotlin.params.iter().zip(&java.params).all(
                            |(&(kotlin, _), &(java, _))| {
                                let left =
                                    vlie_infer::parameter_erasure_name(cx.db(), cx.view(), kotlin);
                                let right =
                                    vlie_infer::parameter_erasure_name(cx.db(), cx.view(), java);
                                left.is_some() && left == right
                            },
                        )
                })
            })
            .count();
    Some(kotlin.len() + unmatched_java)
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

        if sam_abstract_count(cx, tid).is_some_and(|count| count != 1) {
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

// ── K13003 KNothingToOverride ────────────────────────────────────────────────

/// Members of `kotlin.Any` — every Kotlin class implicitly inherits them, so an
/// `override` of one is always legal even when no explicit supertype is written.
const ANY_MEMBERS: &[&str] = &["equals", "hashCode", "toString"];

/// K13003 — a Kotlin member marked `override` whose name matches no member across
/// the class's transitive supertype closure.
///
/// Runs over the resolved member model: it enumerates every member name declared
/// by the class's resolvable supertypes and fires when an `override` member's name
/// is absent. Matching is by **name only**, which keeps the check sound — a super
/// member that differs only in signature still suppresses the diagnostic, so the
/// check never reports a false `overrides nothing` where kotlinc would instead
/// report a signature-level mismatch. Soundness is further guarded by bailing out
/// whenever any supertype is opaque (not a source class we can read members of),
/// since a hidden inherited member could then be the real override target.
pub struct KotlinNothingToOverrideCheck;

impl SemanticCheck for KotlinNothingToOverrideCheck {
    fn name(&self) -> &'static str {
        "KotlinNothingToOverrideCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNothingToOverride]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinNothingToOverrideVisitor)
    }
}

struct KotlinNothingToOverrideVisitor;

impl KotlinNothingToOverrideVisitor {
    /// Collect every member name (functions and properties) declared across
    /// `tid`'s transitive supertypes. Returns `None` if any supertype reference
    /// fails to resolve to a source class, so the override target might be hidden
    /// and the check must stay silent.
    fn supertype_member_names(
        cx: &SemanticContext<'_>,
        tid: TypeId<'_>,
    ) -> Option<rustc_hash::FxHashSet<String>> {
        let fim = cx.import_map();
        let mut names = rustc_hash::FxHashSet::default();
        let mut seen = vec![tid];
        let mut worklist = vec![tid];
        let mut budget = MAX_SUPERTYPE_NODES;
        while let Some(cur) = worklist.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let item = class_item_of(cx, cur)?;
            for sref in item.superclass.iter().chain(item.interfaces.iter()) {
                // A bare supertype name resolves in `cur`'s own class scope
                // first (JLS §6.5.5.1): `class Dog extends Animal` nested in
                // `ExistingPropertyTest` names *that* `Animal`, not another
                // compilation unit's same-named nested class.
                let sid = vlie_resolve::resolve_type_ref_to_id_in_class_scope(
                    cx.db(),
                    &fim,
                    sref,
                    &cur.fqn(cx.db()).class_path,
                )?;
                let sitem = class_item_of(cx, sid)?;
                for m in sitem.members.iter() {
                    match m {
                        vlie_def::MemberItem::Method(f) => {
                            names.insert(f.name.as_str().to_string());
                        }
                        vlie_def::MemberItem::Property(p) => {
                            names.insert(p.name.as_str().to_string());
                        }
                        _ => {}
                    }
                }
                if !seen.contains(&sid) {
                    seen.push(sid);
                    worklist.push(sid);
                }
            }
        }
        Some(names)
    }
}

/// Whether `node`'s modifier list carries the `override` soft keyword.
fn member_has_override(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|ml| ml.children_with_tokens())
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "override")
}

impl SemanticVisitor for KotlinNothingToOverrideVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // The class's own `override` members, read from its direct body (nested
        // classes and enum-entry bodies live under their own declarations and are
        // not visited here).
        let overriding: Vec<(SmolStr, SyntaxNode)> = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .into_iter()
            .flat_map(|body| body.children())
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
                )
            })
            .filter(member_has_override)
            .filter_map(|m| {
                let name_node = m.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
                let name = last_ident(&name_node)?;
                Some((name, name_node))
            })
            .collect();
        if overriding.is_empty() {
            return;
        }
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(super_names) = Self::supertype_member_names(cx, tid) else {
            return;
        };
        for (mname, name_node) in overriding {
            if ANY_MEMBERS.contains(&mname.as_str()) || super_names.contains(mname.as_str()) {
                continue;
            }
            out.push(Diagnostic::with_args(
                DiagnosticKind::KNothingToOverride,
                name_node.text_range(),
                [mname],
            ));
        }
    }
}

// ── K13004 KOverridingFinalMember ────────────────────────────────────────────

/// Whether a super member with these `modifiers` is overridable, declared in
/// a type whose members are `open_by_default` ([`members_open_by_default`]).
/// A Kotlin class's member is overridable when it is `open`, `abstract`, or
/// itself an `override` (all implicitly open); an interface's or a Java
/// class's when it isn't `final`.
fn super_member_overridable(modifiers: Modifiers, open_by_default: bool) -> bool {
    if open_by_default {
        return !modifiers.contains(Modifiers::FINAL);
    }
    modifiers.contains(Modifiers::OPEN)
        || modifiers.contains(Modifiers::ABSTRACT)
        || modifiers.contains(Modifiers::OVERRIDE)
}

/// Whether the members of `tid` are open unless marked `final`, as an
/// interface's are and, to Kotlin, a Java class's (JLS 8.4.3.3).
fn members_open_by_default(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    is_interface(cx, tid) || declared_in_java(cx, tid)
}

/// Whether `tid` is a Java declaration, in source or on the classpath.
fn declared_in_java(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    vlie_def::declaring_language(cx.db(), cx.view(), tid) == Some(Language::Java)
}

/// Outcome of matching an `override` member against the supertype closure.
enum OverrideTarget {
    /// No matching super member was found in any readable source supertype.
    None,
    /// At least one matching super member is overridable — the override is legal.
    Overridable,
    /// Every matching super member is a `final` class member — overriding it is
    /// an error. Carries the simple name of one declaring supertype for the
    /// message.
    AllFinal(SmolStr),
}

/// Classify how `(name, params)` — an `override` member of the class `tid` —
/// matches members across `tid`'s resolvable supertype closure. `params` is
/// `Some` for functions (matched by name + erased signature) and `None` for
/// properties (matched by name).
///
/// Sound by construction: a match in an opaque (non-source) supertype cannot be
/// inspected, so the walk returns [`OverrideTarget::Overridable`] the moment a
/// supertype reference resolves to a non-source class, suppressing the
/// diagnostic. It reports [`OverrideTarget::AllFinal`] only when every matching
/// member found is a readable `final` class member.
fn classify_override_target(
    cx: &SemanticContext<'_>,
    tid: TypeId<'_>,
    name: &str,
    params: Option<&[vlie_def::ParamItem]>,
) -> OverrideTarget {
    let mut seen = vec![tid];
    let mut worklist = vec![tid];
    let mut budget = MAX_SUPERTYPE_NODES;
    let mut found_final: Option<SmolStr> = None;
    let mut found_any = false;
    while let Some(cur) = worklist.pop() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let Some(item) = class_item_of(cx, cur) else {
            continue;
        };
        for sref in item.superclass.iter().chain(item.interfaces.iter()) {
            let Some(sid) =
                vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), cur, sref)
            else {
                // Unresolved supertype: a hidden member could be the real,
                // overridable target — stay silent.
                return OverrideTarget::Overridable;
            };
            let Some(sitem) = class_item_of(cx, sid) else {
                // Opaque (classpath) supertype: members unreadable — stay silent.
                return OverrideTarget::Overridable;
            };
            let open_by_default = members_open_by_default(cx, sid);
            for m in sitem.members.iter() {
                let modifiers = match (m, params) {
                    (vlie_def::MemberItem::Method(f), Some(p))
                        if f.name.as_str() == name && params_match(cx, &f.params, sid, p, tid) =>
                    {
                        f.modifiers
                    }
                    (vlie_def::MemberItem::Property(pr), None) if pr.name.as_str() == name => {
                        pr.modifiers
                    }
                    _ => continue,
                };
                found_any = true;
                if super_member_overridable(modifiers, open_by_default) {
                    return OverrideTarget::Overridable;
                }
                if found_final.is_none() {
                    found_final = sitem.name.as_ref().map(|n| SmolStr::new(n.as_str()));
                }
            }
            if !seen.contains(&sid) {
                seen.push(sid);
                worklist.push(sid);
            }
        }
    }
    match (found_any, found_final) {
        (true, Some(owner)) => OverrideTarget::AllFinal(owner),
        (true, None) => OverrideTarget::Overridable,
        (false, _) => OverrideTarget::None,
    }
}

/// K13004 — a Kotlin member marked `override` whose matched supertype member is
/// `final` (a class member that is neither `open`, `abstract`, nor itself an
/// `override`, and not declared in an interface).
pub struct KotlinOverridingFinalMemberCheck;

impl SemanticCheck for KotlinOverridingFinalMemberCheck {
    fn name(&self) -> &'static str {
        "KotlinOverridingFinalMemberCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KOverridingFinalMember]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinOverridingFinalMemberVisitor)
    }
}

struct KotlinOverridingFinalMemberVisitor;

impl SemanticVisitor for KotlinOverridingFinalMemberVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Only classes with an `override` member are worth resolving.
        let has_override_member = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .into_iter()
            .flat_map(|body| body.children())
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
                )
            })
            .any(|m| member_has_override(&m));
        if !has_override_member {
            return;
        }
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };

        for member in node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .into_iter()
            .flat_map(|body| body.children())
        {
            if !matches!(
                member.kind(),
                SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
            ) || !member_has_override(&member)
            {
                continue;
            }
            let Some(name_node) = member.children().find(|c| c.kind() == SyntaxKind::KT_NAME)
            else {
                continue;
            };
            let Some(name) = last_ident(&name_node) else {
                continue;
            };
            // Functions match by name + erased signature; the resolved param
            // types come from this class's own member model. Properties match by
            // name only.
            let params = if member.kind() == SyntaxKind::KT_FUN_DECL {
                let Some(model_params) = this_item.members.iter().find_map(|m| match m {
                    vlie_def::MemberItem::Method(f) if f.name.as_str() == name.as_str() => {
                        Some(f.params.clone())
                    }
                    _ => None,
                }) else {
                    continue;
                };
                Some(model_params)
            } else {
                None
            };
            if let OverrideTarget::AllFinal(owner) =
                classify_override_target(cx, tid, &name, params.as_deref())
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KOverridingFinalMember,
                    name_node.text_range(),
                    [name, owner],
                ));
            }
        }
    }
}

// ── K13005 KAbstractMemberNotImplemented ─────────────────────────────────────

/// A signature key for abstract/concrete member matching: functions by name and
/// parameter count, properties by name. Kept deliberately coarse (no erased
/// parameter types) so signature-level differences under-report rather than
/// risk a false "not implemented" — consistent with the rest of theme 13.
fn member_sig_key(m: &vlie_def::MemberItem) -> Option<(String, &Name)> {
    match m {
        vlie_def::MemberItem::Method(f) => {
            Some((format!("f:{}/{}", f.name.as_str(), f.params.len()), &f.name))
        }
        vlie_def::MemberItem::Property(p) => Some((format!("p:{}", p.name.as_str()), &p.name)),
        _ => None,
    }
}

/// K13005 — a non-abstract Kotlin class that inherits an abstract member and
/// leaves it without a concrete implementation.
///
/// Sound by construction: the walk enumerates abstract requirements and concrete
/// implementations across the whole supertype closure, but bails out (emitting
/// nothing) the moment any supertype is opaque — unresolved or a non-source class
/// — because a hidden concrete member could satisfy the requirement, or a hidden
/// abstract one could exist. Requirements are keyed coarsely (name + arity), so a
/// signature-level gap under-reports rather than risk a false positive. Only
/// plain non-abstract `class` declarations are checked; abstract/sealed classes,
/// interfaces, enums, objects, and annotation classes are exempt.
pub struct KotlinAbstractMemberNotImplementedCheck;

impl SemanticCheck for KotlinAbstractMemberNotImplementedCheck {
    fn name(&self) -> &'static str {
        "KotlinAbstractMemberNotImplementedCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAbstractMemberNotImplemented]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinAbstractMemberNotImplementedVisitor)
    }
}

struct KotlinAbstractMemberNotImplementedVisitor;

impl SemanticVisitor for KotlinAbstractMemberNotImplementedVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(class_name) = last_ident(&name_node) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        // Only a plain, concrete, instantiable `class` must implement inherited
        // abstract members. Abstract/sealed classes and every other kind are
        // exempt.
        if this_item.kind != vlie_def::ClassKind::Class
            || this_item.modifiers.contains(Modifiers::ABSTRACT)
            || this_item.modifiers.contains(Modifiers::SEALED)
            || this_item.modifiers.contains(Modifiers::EXPECT)
        {
            return;
        }
        // Interface delegation (`class C : I by x`) generates implementations for
        // the delegated interface's members, so no abstract member is left
        // unimplemented — suppress the whole check for such a class.
        if !this_item.delegates.is_empty() {
            return;
        }

        // Abstract requirements (key -> display name) and concrete implementations
        // gathered across the closure. Order-stable so the reported member is
        // deterministic.
        let mut abstract_reqs: Vec<(String, SmolStr)> = Vec::new();
        let mut abstract_seen: rustc_hash::FxHashSet<String> = Default::default();
        let mut concrete: rustc_hash::FxHashSet<String> = Default::default();

        // This class's own members are implementations (or, if abstract, would
        // have exited above — so here they are concrete).
        for m in this_item.members.iter() {
            if let Some((key, _)) = member_sig_key(m) {
                concrete.insert(key);
            }
        }

        let mut seen = vec![tid];
        let mut worklist = vec![tid];
        let mut budget = MAX_SUPERTYPE_NODES;
        while let Some(cur) = worklist.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(item) = class_item_of(cx, cur) else {
                continue;
            };
            for sref in item.superclass.iter().chain(item.interfaces.iter()) {
                let Some(sid) =
                    vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), cur, sref)
                else {
                    return; // opaque supertype — suppress
                };
                let Some(sitem) = class_item_of(cx, sid) else {
                    return; // classpath supertype — suppress
                };
                for m in sitem.members.iter() {
                    let Some((key, disp)) = member_sig_key(m) else {
                        continue;
                    };
                    let is_abstract = match m {
                        vlie_def::MemberItem::Method(f) => {
                            f.modifiers.contains(Modifiers::ABSTRACT)
                        }
                        vlie_def::MemberItem::Property(p) => {
                            p.modifiers.contains(Modifiers::ABSTRACT)
                        }
                        _ => false,
                    };
                    if is_abstract {
                        if abstract_seen.insert(key.clone()) {
                            abstract_reqs.push((key, SmolStr::new(disp.as_str())));
                        }
                    } else {
                        concrete.insert(key);
                    }
                }
                if !seen.contains(&sid) {
                    seen.push(sid);
                    worklist.push(sid);
                }
            }
        }

        // Report the first unimplemented abstract member (deterministic order).
        if let Some((_, member_name)) = abstract_reqs
            .iter()
            .find(|(key, _)| !concrete.contains(key))
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KAbstractMemberNotImplemented,
                name_node.text_range(),
                [class_name, member_name.clone()],
            ));
        }
    }
}

// ── K13006 KInheritedMemberConflict ──────────────────────────────────────────

/// The transitive supertype closure of `tid` (excluding `tid` itself), or `None`
/// if any supertype in the closure is opaque (unresolved or a non-source class).
fn source_supertype_closure<'db>(
    cx: &SemanticContext<'db>,
    tid: TypeId<'db>,
) -> Option<Vec<TypeId<'db>>> {
    let mut closure = Vec::new();
    let mut seen = vec![tid];
    let mut worklist = vec![tid];
    let mut budget = MAX_SUPERTYPE_NODES;
    while let Some(cur) = worklist.pop() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let item = class_item_of(cx, cur)?;
        for sref in item.superclass.iter().chain(item.interfaces.iter()) {
            let sid = vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), cur, sref)?;
            // Confirm the supertype is a readable source class.
            class_item_of(cx, sid)?;
            if !seen.contains(&sid) {
                seen.push(sid);
                closure.push(sid);
                worklist.push(sid);
            }
        }
    }
    Some(closure)
}

/// Concrete (non-abstract) member signature keys declared **directly** in `sid`'s
/// own body, mapped to a display name. Restricting to directly-declared members
/// keeps the conflict decision simple and sound: inherited concrete members are
/// deliberately not counted, so the check under-reports rather than misjudge an
/// override chain it did not fully model.
fn direct_concrete_members(
    cx: &SemanticContext<'_>,
    sid: TypeId<'_>,
) -> rustc_hash::FxHashMap<String, SmolStr> {
    let mut out = rustc_hash::FxHashMap::default();
    let Some(sitem) = class_item_of(cx, sid) else {
        return out;
    };
    for m in sitem.members.iter() {
        let Some((key, disp)) = member_sig_key(m) else {
            continue;
        };
        let is_abstract = match m {
            vlie_def::MemberItem::Method(f) => f.modifiers.contains(Modifiers::ABSTRACT),
            // An interface's property without a getter has no implementation.
            vlie_def::MemberItem::Property(p) => {
                p.modifiers.contains(Modifiers::ABSTRACT)
                    || (is_interface(cx, sid) && !p.has_getter)
            }
            _ => false,
        };
        if !is_abstract {
            out.insert(key, SmolStr::new(disp.as_str()));
        }
    }
    out
}

/// K13006 — a class inherits a concrete member with the same signature from two
/// **unrelated** direct supertypes and provides no override to disambiguate.
///
/// Sound by construction: it considers only concrete members declared directly in
/// two distinct direct supertypes that are unrelated (neither appears in the
/// other's supertype closure), and suppresses entirely if any supertype in the
/// closure is opaque or if the class itself declares/overrides the member. The
/// canonical diamond of two interfaces with conflicting default methods is caught;
/// cases needing full override-chain resolution under-report.
pub struct KotlinInheritedMemberConflictCheck;

impl SemanticCheck for KotlinInheritedMemberConflictCheck {
    fn name(&self) -> &'static str {
        "KotlinInheritedMemberConflictCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInheritedMemberConflict]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInheritedMemberConflictVisitor)
    }
}

struct KotlinInheritedMemberConflictVisitor;

impl SemanticVisitor for KotlinInheritedMemberConflictVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME) else {
            return;
        };
        let Some(class_name) = last_ident(&name_node) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        // Interface delegation supplies its own implementation; leave it be.
        if !this_item.delegates.is_empty() {
            return;
        }

        // Resolve the direct supertypes; bail on any opaque one.
        let mut direct: Vec<TypeId> = Vec::new();
        for sref in this_item
            .superclass
            .iter()
            .chain(this_item.interfaces.iter())
        {
            let Some(sid) =
                vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), tid, sref)
            else {
                return;
            };
            if class_item_of(cx, sid).is_none() {
                return;
            }
            direct.push(sid);
        }
        if direct.len() < 2 {
            return;
        }

        // Members the class itself declares (an override resolves any conflict).
        let own_keys: rustc_hash::FxHashSet<String> = this_item
            .members
            .iter()
            .filter_map(|m| member_sig_key(m).map(|(k, _)| k))
            .collect();

        // Per direct supertype: its directly-declared concrete members, and its
        // full source closure (for relatedness). Bail if any closure is opaque.
        let mut concretes: Vec<rustc_hash::FxHashMap<String, SmolStr>> = Vec::new();
        let mut closures: Vec<Vec<TypeId>> = Vec::new();
        for &sid in &direct {
            let Some(closure) = source_supertype_closure(cx, sid) else {
                return;
            };
            concretes.push(direct_concrete_members(cx, sid));
            closures.push(closure);
        }

        // Compare each unrelated pair of direct supertypes.
        for i in 0..direct.len() {
            for j in (i + 1)..direct.len() {
                let related = closures[i].contains(&direct[j]) || closures[j].contains(&direct[i]);
                if related {
                    continue;
                }
                for (key, disp) in &concretes[i] {
                    if concretes[j].contains_key(key) && !own_keys.contains(key) {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::KInheritedMemberConflict,
                            name_node.text_range(),
                            [class_name, disp.clone()],
                        ));
                        return;
                    }
                }
            }
        }
    }
}

// ── K13007 KOverrideReturnTypeMismatch ───────────────────────────────────────

/// K13007 — an `override` method whose declared return type is not a subtype of
/// the overridden member's return type.
///
/// Return-type subset of the override-typing rule: it resolves the override's
/// return type and every same-name/arity super member's return type to `TypeId`s
/// and fires only when the override's type is not a subtype of **any** candidate.
/// Comparing against every candidate makes overloaded names safe — an override
/// that conforms to at least one same-shape super member is accepted. Soundness:
/// the check suppresses on any opaque supertype (a hidden candidate could be the
/// real target), and skips whenever a return type is absent (inferred) or does
/// not resolve. Nullability and generic arguments are not compared, so those
/// finer mismatches under-report rather than risk a false positive.
pub struct KotlinOverrideReturnTypeMismatchCheck;

impl SemanticCheck for KotlinOverrideReturnTypeMismatchCheck {
    fn name(&self) -> &'static str {
        "KotlinOverrideReturnTypeMismatchCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KOverrideReturnTypeMismatch]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinOverrideReturnTypeMismatchVisitor)
    }
}

struct KotlinOverrideReturnTypeMismatchVisitor;

impl SemanticVisitor for KotlinOverrideReturnTypeMismatchVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        // Collect the override methods (name, arity, resolved return type) that
        // carry an explicit, resolvable return type.
        let overrides: Vec<(SmolStr, usize, TypeId)> = this_item
            .members
            .iter()
            .filter_map(|m| match m {
                vlie_def::MemberItem::Method(f) if f.modifiers.contains(Modifiers::OVERRIDE) => {
                    let ret = f.return_type.as_ref()?;
                    let rid =
                        vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), tid, ret)?;
                    Some((SmolStr::new(f.name.as_str()), f.params.len(), rid))
                }
                _ => None,
            })
            .collect();
        if overrides.is_empty() {
            return;
        }

        // Gather every super member's (name, arity, return TypeId) across the
        // closure; bail if any supertype is opaque so no candidate is missed.
        let Some(closure) = source_supertype_closure(cx, tid) else {
            return;
        };
        let mut candidates: Vec<(SmolStr, usize, TypeId)> = Vec::new();
        for sid in closure {
            let Some(sitem) = class_item_of(cx, sid) else {
                return;
            };
            for m in sitem.members.iter() {
                if let vlie_def::MemberItem::Method(f) = m
                    && let Some(ret) = f.return_type.as_ref()
                    && let Some(rid) =
                        vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), sid, ret)
                {
                    candidates.push((SmolStr::new(f.name.as_str()), f.params.len(), rid));
                }
            }
        }

        let mut checker = vlie_infer::SubtypeChecker::new(cx.db(), cx.view());
        for (name, arity, override_ret) in overrides {
            let matching: Vec<TypeId> = candidates
                .iter()
                .filter(|(n, a, _)| n == &name && *a == arity)
                .map(|(_, _, rid)| *rid)
                .collect();
            if matching.is_empty() {
                continue;
            }
            let conforms = matching.iter().any(|&sup| {
                override_ret == sup
                    || checker.is_subtype(applied(cx.db(), override_ret), applied(cx.db(), sup))
            });
            if conforms {
                continue;
            }
            // Attach to the override's name in the CST (match by name + arity).
            if let Some(name_node) = find_member_name_node(node, &name, arity) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KOverrideReturnTypeMismatch,
                    name_node.text_range(),
                    [name],
                ));
            }
        }
    }
}

/// The `KT_NAME` node of a `KT_FUN_DECL` member of `node`'s class body matching
/// `name` and value-parameter `arity`.
fn find_member_name_node(node: &SyntaxNode, name: &str, arity: usize) -> Option<SyntaxNode> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        .into_iter()
        .flat_map(|body| body.children())
        .filter(|c| c.kind() == SyntaxKind::KT_FUN_DECL)
        .find_map(|f| {
            let name_node = f.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
            if last_ident(&name_node)?.as_str() != name {
                return None;
            }
            let param_count = f
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
                .map(|pl| {
                    pl.children()
                        .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
                        .count()
                })
                .unwrap_or(0);
            (param_count == arity).then_some(name_node)
        })
}

// ── K13008 KOverridePropertyTypeMismatch ─────────────────────────────────────

/// K13008 — an `override` property whose declared type is not a subtype of the
/// overridden property's type.
///
/// The property analogue of [`KotlinOverrideReturnTypeMismatchCheck`]: it matches
/// override properties to super properties by name, resolves both types to
/// `TypeId`s, and fires when the override's type is not a subtype of **any**
/// same-named super property's type. This under-approximates Kotlin's rule (a
/// `var` requires an invariant, exactly-equal type), so it only reports the
/// unambiguous case where the override type is not even a subtype — never a false
/// positive. Nullability and generic arguments are not compared, inferred or
/// unresolvable types are skipped, and the walk suppresses on any opaque
/// supertype.
pub struct KotlinOverridePropertyTypeMismatchCheck;

impl SemanticCheck for KotlinOverridePropertyTypeMismatchCheck {
    fn name(&self) -> &'static str {
        "KotlinOverridePropertyTypeMismatchCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KOverridePropertyTypeMismatch]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinOverridePropertyTypeMismatchVisitor)
    }
}

struct KotlinOverridePropertyTypeMismatchVisitor;

impl SemanticVisitor for KotlinOverridePropertyTypeMismatchVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        // Override properties with an explicit, resolvable type.
        let overrides: Vec<(SmolStr, TypeId)> = this_item
            .members
            .iter()
            .filter_map(|m| match m {
                vlie_def::MemberItem::Property(p) if p.modifiers.contains(Modifiers::OVERRIDE) => {
                    let ty = p.type_ref.as_ref()?;
                    let id =
                        vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), tid, ty)?;
                    Some((SmolStr::new(p.name.as_str()), id))
                }
                _ => None,
            })
            .collect();
        if overrides.is_empty() {
            return;
        }
        let Some(closure) = source_supertype_closure(cx, tid) else {
            return;
        };
        let mut candidates: Vec<(SmolStr, TypeId)> = Vec::new();
        for sid in closure {
            let Some(sitem) = class_item_of(cx, sid) else {
                return;
            };
            for m in sitem.members.iter() {
                if let vlie_def::MemberItem::Property(p) = m
                    && let Some(ty) = p.type_ref.as_ref()
                    && let Some(id) =
                        vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), sid, ty)
                {
                    candidates.push((SmolStr::new(p.name.as_str()), id));
                }
            }
        }

        let mut checker = vlie_infer::SubtypeChecker::new(cx.db(), cx.view());
        for (name, override_ty) in overrides {
            let matching: Vec<TypeId> = candidates
                .iter()
                .filter(|(n, _)| n == &name)
                .map(|(_, id)| *id)
                .collect();
            if matching.is_empty() {
                continue;
            }
            let conforms = matching.iter().any(|&sup| {
                override_ty == sup
                    || checker.is_subtype(applied(cx.db(), override_ty), applied(cx.db(), sup))
            });
            if conforms {
                continue;
            }
            if let Some(name_node) = find_property_name_node(node, &name) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KOverridePropertyTypeMismatch,
                    name_node.text_range(),
                    [name],
                ));
            }
        }
    }
}

/// The `KT_NAME` node of a `KT_PROPERTY_DECL` member of `node`'s class body whose
/// simple name is `name`.
fn find_property_name_node(node: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        .into_iter()
        .flat_map(|body| body.children())
        .filter(|c| c.kind() == SyntaxKind::KT_PROPERTY_DECL)
        .find_map(|p| {
            let name_node = p.children().find(|c| c.kind() == SyntaxKind::KT_NAME)?;
            (last_ident(&name_node)?.as_str() == name).then_some(name_node)
        })
}

// ── K13009 KVarOverriddenByVal ───────────────────────────────────────────────

/// K13009 — an `override val` property that overrides a supertype `var` property.
///
/// A `var` exposes a setter that a `val` override would drop, so Kotlin forbids
/// it. Pure modifier check over the resolved model: an override property declared
/// `val` (not `var`) whose name matches a `var` property anywhere in the source
/// supertype closure. Sound — a visible super `var` overridden by a `val` is
/// unconditionally an error, so opaque supertypes only cause under-reporting
/// (they are skipped, never assumed).
pub struct KotlinVarOverriddenByValCheck;

impl SemanticCheck for KotlinVarOverriddenByValCheck {
    fn name(&self) -> &'static str {
        "KotlinVarOverriddenByValCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KVarOverriddenByVal]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinVarOverriddenByValVisitor)
    }
}

struct KotlinVarOverriddenByValVisitor;

impl SemanticVisitor for KotlinVarOverriddenByValVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        // Override `val` properties (not `var`).
        let override_vals: Vec<SmolStr> = this_item
            .members
            .iter()
            .filter_map(|m| match m {
                vlie_def::MemberItem::Property(p)
                    if p.modifiers.contains(Modifiers::OVERRIDE) && !p.is_var =>
                {
                    Some(SmolStr::new(p.name.as_str()))
                }
                _ => None,
            })
            .collect();
        if override_vals.is_empty() {
            return;
        }

        // Names of `var` properties across the source supertype closure. Opaque
        // supertypes are skipped (never assumed), which only under-reports.
        let mut super_var_names: rustc_hash::FxHashSet<String> = Default::default();
        let mut seen = vec![tid];
        let mut worklist = vec![tid];
        let mut budget = MAX_SUPERTYPE_NODES;
        while let Some(cur) = worklist.pop() {
            if budget == 0 {
                break;
            }
            budget -= 1;
            let Some(item) = class_item_of(cx, cur) else {
                continue;
            };
            for sref in item.superclass.iter().chain(item.interfaces.iter()) {
                let Some(sid) =
                    vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), cur, sref)
                else {
                    continue;
                };
                if let Some(sitem) = class_item_of(cx, sid) {
                    for m in sitem.members.iter() {
                        if let vlie_def::MemberItem::Property(p) = m
                            && p.is_var
                        {
                            super_var_names.insert(p.name.as_str().to_string());
                        }
                    }
                }
                if !seen.contains(&sid) {
                    seen.push(sid);
                    worklist.push(sid);
                }
            }
        }

        for name in override_vals {
            if super_var_names.contains(name.as_str())
                && let Some(name_node) = find_property_name_node(node, &name)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KVarOverriddenByVal,
                    name_node.text_range(),
                    [name],
                ));
            }
        }
    }
}

// ── K13010 KSuspendOverrideMismatch ──────────────────────────────────────────

/// K13010 — an `override` method whose `suspend` modifier disagrees with the
/// member it overrides (a `suspend` override of a non-suspend member, or vice
/// versa).
///
/// It matches override methods to same-name/arity super methods and fires only
/// when the override's `suspend`-ness differs from **every** candidate — an
/// override matching at least one same-shape super method's suspend modifier is
/// accepted, which keeps overloaded names safe. Suppresses on any opaque
/// supertype, where a hidden candidate could match.
pub struct KotlinSuspendOverrideMismatchCheck;

impl SemanticCheck for KotlinSuspendOverrideMismatchCheck {
    fn name(&self) -> &'static str {
        "KotlinSuspendOverrideMismatchCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KSuspendOverrideMismatch]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinSuspendOverrideMismatchVisitor)
    }
}

struct KotlinSuspendOverrideMismatchVisitor;

impl SemanticVisitor for KotlinSuspendOverrideMismatchVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, tid) else {
            return;
        };
        // Override methods: (name, arity, is_suspend).
        let overrides: Vec<(SmolStr, usize, bool)> = this_item
            .members
            .iter()
            .filter_map(|m| match m {
                vlie_def::MemberItem::Method(f) if f.modifiers.contains(Modifiers::OVERRIDE) => {
                    Some((
                        SmolStr::new(f.name.as_str()),
                        f.params.len(),
                        f.modifiers.contains(Modifiers::SUSPEND),
                    ))
                }
                _ => None,
            })
            .collect();
        if overrides.is_empty() {
            return;
        }
        let Some(closure) = source_supertype_closure(cx, tid) else {
            return;
        };
        // Super methods: (name, arity, is_suspend).
        let mut candidates: Vec<(SmolStr, usize, bool)> = Vec::new();
        for sid in closure {
            let Some(sitem) = class_item_of(cx, sid) else {
                return;
            };
            for m in sitem.members.iter() {
                if let vlie_def::MemberItem::Method(f) = m {
                    candidates.push((
                        SmolStr::new(f.name.as_str()),
                        f.params.len(),
                        f.modifiers.contains(Modifiers::SUSPEND),
                    ));
                }
            }
        }

        for (name, arity, is_suspend) in overrides {
            let mut matched = false;
            let mut any_agrees = false;
            for (n, a, sup_suspend) in &candidates {
                if n == &name && *a == arity {
                    matched = true;
                    if *sup_suspend == is_suspend {
                        any_agrees = true;
                        break;
                    }
                }
            }
            if matched
                && !any_agrees
                && let Some(name_node) = find_member_name_node(node, &name, arity)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSuspendOverrideMismatch,
                    name_node.text_range(),
                    [name],
                ));
            }
        }
    }
}

// ── K13002–K13019 supertype list and super calls ──────────────

/// K13002, K13013–K13018 — a structurally invalid Kotlin supertype list, each condition under its own code. The conditions sound
/// without member signatures or the type aspect are checked here:
///
/// - **nullable supertype** (`class B : A?`) — a pure CST property; the supertype
///   node is a `KT_NULLABLE_TYPE`, always an error, no resolution needed;
/// - **invalid kind** — the supertype resolves to an object, enum, or annotation
///   class, none of which can be extended or implemented;
/// - **final class** (`class B : A()` with `A` neither `open`/`abstract`/`sealed`)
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
        // A `value`/inline class may only implement interfaces (K14026); the
        // `value` soft keyword is tokenized as an `IDENT`, same as `enum` above.
        let in_value_class = node.parent().is_some_and(|p| {
            p.kind() == SyntaxKind::KT_CLASS_DECL
                && p.children()
                    .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
                    .any(|ml| {
                        ml.children_with_tokens().any(|e| {
                            e.as_token().is_some_and(|t| {
                                t.kind() == SyntaxKind::IDENT && t.text() == "value"
                            })
                        })
                    })
        });
        // An `expect class` has no implementation, so it cannot implement a
        // supertype by delegation (`IMPLEMENTATION_BY_DELEGATION_IN_EXPECT_CLASS`,
        // K16005). `expect` is a soft keyword tokenized as an `IDENT`.
        let in_expect_class = node.parent().is_some_and(|p| {
            p.kind() == SyntaxKind::KT_CLASS_DECL
                && p.children()
                    .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
                    .any(|ml| {
                        ml.children_with_tokens().any(|e| {
                            e.as_token().is_some_and(|t| {
                                t.kind() == SyntaxKind::IDENT && t.text() == "expect"
                            })
                        })
                    })
        });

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

            // K16002: an interface may not use `by` delegation at all. Pure CST —
            // no resolution needed, so this fires even when the delegate type is
            // unresolved.
            if in_interface && has_by {
                let name = last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDelegationInInterface,
                    ty.text_range(),
                    [name],
                ));
                continue;
            }

            // K16005: an `expect class` cannot implement a supertype by
            // delegation. Pure CST, same soundness as K16002.
            if in_expect_class && has_by {
                let name = last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDelegationInExpectClass,
                    ty.text_range(),
                    [name],
                ));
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

            // Resolve the supertype; the conditions below need its declaration.
            let type_ref = vlie_def::kotlin_type_ref(&ty);
            let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
                continue;
            };
            let name = || last_ident(&ty).unwrap_or_else(|| SmolStr::new(significant_text(&ty)));

            let decl = cx.type_decl(tid);
            let kind = decl.kind(cx.db());

            // K14028: a direct subclass/subinterface of a `sealed` type
            // declared in a different package. Orthogonal to the branches
            // below (a mismatched-package edge can also be independently
            // invalid for another reason), so this does not `continue`. Only
            // a source-declared sealed supertype is checked: a sealed type
            // from a classpath dependency can never be legally subclassed
            // outside its own module anyway, and this check has no way to
            // learn its package boundary, so it bails sound on an opaque
            // supertype.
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

            // K16001: `by` interface delegation must target an interface. A class
            // (or value class) delegate is `DELEGATION_NOT_TO_INTERFACE`. Checked
            // before the supertype-kind branches so a delegated class produces the
            // delegation message rather than the "final class" one — one root
            // cause, one diagnostic. Object/enum/annotation delegate targets fall
            // through to the `bad_kind` branch below (already a supertype error).
            if has_by && matches!(kind, DeclKind::Class | DeclKind::ValueClass) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KDelegationNotToInterface,
                    ty.text_range(),
                    [name()],
                ));
                continue;
            }

            // A supertype whose kind can never be extended or implemented: an
            // object (singleton), an enum class, or an annotation class.
            let bad_kind = match kind {
                DeclKind::Object | DeclKind::CompanionObject => {
                    Some(DiagnosticKind::KSingletonInSupertype)
                }
                DeclKind::Enum | DeclKind::AnnotationDecl => {
                    Some(DiagnosticKind::KSupertypeNotAClassOrInterface)
                }
                _ => None,
            };
            if let Some(code) = bad_kind {
                out.push(Diagnostic::with_args(code, ty.text_range(), [name()]));
                continue;
            }

            // A final class cannot be a superclass. A Kotlin source class is
            // final unless marked `open`, `abstract`, or `sealed`; a Java
            // class, and any classpath class, unless its modifiers say
            // `final` (bytecode maps `Modality::Final`, and leaves an open
            // one unmarked). Interfaces are always implementable, so only a
            // `Class` supertype is checked.
            if kind.is_class_like() {
                let mods = decl.modifiers(cx.db());
                let extendable =
                    if declared_in_java(cx, tid) || matches!(decl.origin(), DeclOrigin::Bytecode) {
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
                    continue;
                }
                // An enum class implicitly extends `kotlin.Enum`; an (extendable)
                // class supertype is `CLASS_IN_SUPERTYPE_FOR_ENUM`. A final class
                // under an enum is already reported by the final-class branch
                // above, so this fires only on the otherwise-silent extendable
                // case — exactly one diagnostic per bad edge.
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
                if in_value_class {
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
                    continue;
                }
            }

            // Supertype listed twice.
            if seen.contains(&tid) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KSupertypeAppearsTwice,
                    ty.text_range(),
                    [name()],
                ));
            } else {
                seen.push(tid);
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
/// [`value_class_param_type`] relies on for value classes. `None` when the
/// class has no primary constructor at all (already flagged structurally by
/// `K14004 DataClassWithoutPrimaryConstructor`).
fn data_class_primary_ctor_arity(item: &ClassItem) -> Option<usize> {
    match item.members.first()? {
        MemberItem::Constructor(ctor) => Some(ctor.params.len()),
        _ => None,
    }
}

/// The first inherited method named `name` found across `closure` (in
/// traversal order), as `(declaring-supertype display name, parameter count,
/// modifiers, declared-in-an-interface)`. Every `TypeId` in `closure` is
/// already confirmed source-resolvable by [`source_supertype_closure`], so
/// `class_item_of` cannot fail here.
fn find_inherited_method(
    cx: &SemanticContext<'_>,
    closure: &[TypeId],
    name: &str,
) -> Option<(SmolStr, usize, Modifiers, bool)> {
    for &sid in closure {
        let sitem = class_item_of(cx, sid)?;
        let open_by_default = members_open_by_default(cx, sid);
        for m in sitem.members.iter() {
            if let MemberItem::Method(f) = m
                && f.name.as_str() == name
            {
                let owner = sitem
                    .name
                    .as_ref()
                    .map(|nm| SmolStr::new(nm.as_str()))
                    .unwrap_or_else(|| SmolStr::new("<anonymous>"));
                return Some((owner, f.params.len(), f.modifiers, open_by_default));
            }
        }
    }
    None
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
/// Reuses this file's flattened-supertype-closure machinery
/// ([`source_supertype_closure`]) and override-classification helper
/// ([`super_member_overridable`]) rather than a new walk: for each name the
/// compiler would synthesize (`copy`, and `component1`..`componentN` for a
/// primary constructor of `N` parameters), skip it if the class declares that
/// name itself (own-body territory, `K14021`'s concern — the compiler never
/// synthesizes a member the class already declares), then look up the first
/// inherited method of that name across the class's whole resolvable
/// supertype closure (bailing silently if any supertype is opaque, exactly
/// like every other check in this file):
///
/// - Its parameter count disagrees with what the synthesized member would
///   have (`N` for `copy`, `0` for `componentI`), or it matches but the
///   inherited member is `final` (not `open`/`abstract`/`override`, and not
///   declared in an interface) — the synthesized member cannot legally
///   override it either way, so `K14033` fires (arity-only, no return-type
///   comparison, mirroring `K14021`'s coarse under-report-rather-than-false-positive
///   convention).
/// - For `copy` specifically, when the inherited member's arity matches *and*
///   it is overridable: the synthesized `copy` would then be a legal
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

        let Some(closure) = source_supertype_closure(cx, tid) else {
            return;
        };

        let mut targets: Vec<(String, usize)> = vec![(String::from("copy"), n)];
        targets.extend((1..=n as u32).map(|i| (format!("component{i}"), 0)));

        for (target_name, expected_arity) in targets {
            if own_names.contains(target_name.as_str()) {
                continue;
            }
            let Some((owner, arity, modifiers, open_by_default)) =
                find_inherited_method(cx, &closure, &target_name)
            else {
                continue;
            };
            if arity != expected_arity || !super_member_overridable(modifiers, open_by_default) {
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

// ── K13012 KSuperCallWithDefaultParameters ──────────────────

/// Outcome of resolving the effective member `super.member(...)` binds to,
/// across the closure of the direct supertype `super` refers to.
enum SuperCallLookup {
    /// A supertype in the walk is unresolved or not a readable source class — a
    /// hidden member could change the verdict, so stay silent.
    Opaque,
    /// No member of that name was found anywhere in the closure.
    NotFound,
    /// More than one distinct arity (genuine overloading) or a `vararg`
    /// parameter was seen — arity-based matching cannot soundly pick a target.
    Ambiguous,
    Found {
        /// `true` once any matching candidate in the closure is not `abstract`.
        /// `super` dispatch is statically bound to the named supertype's own
        /// effective member, so a concrete candidate anywhere in its closure
        /// makes the call legal.
        any_concrete: bool,
        /// Per-parameter-position default-value flags, merged across every
        /// matching candidate. An overriding function may never restate a
        /// default (`K13011`), so at most one candidate in the whole chain
        /// ever sets one — the union recovers it regardless of which candidate
        /// the walk happens to visit first.
        default_positions: Vec<bool>,
    },
}

/// Resolve `name`'s effective member across `start`'s own supertype closure
/// (functions only). See [`SuperCallLookup`] for the soundness contract.
fn lookup_super_call_target(
    cx: &SemanticContext<'_>,
    start: TypeId<'_>,
    name: &str,
) -> SuperCallLookup {
    let mut seen = vec![start];
    let mut worklist = vec![start];
    let mut budget = MAX_SUPERTYPE_NODES;
    let mut arity: Option<usize> = None;
    let mut any_concrete = false;
    let mut default_positions: Vec<bool> = Vec::new();
    let mut found = false;
    while let Some(cur) = worklist.pop() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let Some(item) = class_item_of(cx, cur) else {
            return SuperCallLookup::Opaque;
        };
        for m in item.members.iter() {
            let vlie_def::MemberItem::Method(f) = m else {
                continue;
            };
            if f.name.as_str() != name {
                continue;
            }
            if f.params
                .iter()
                .any(|p| p.modifiers.contains(Modifiers::VARARG))
            {
                return SuperCallLookup::Ambiguous;
            }
            match arity {
                Some(a) if a != f.params.len() => return SuperCallLookup::Ambiguous,
                Some(_) => {}
                None => {
                    arity = Some(f.params.len());
                    default_positions = vec![false; f.params.len()];
                }
            }
            found = true;
            for (i, p) in f.params.iter().enumerate() {
                if p.has_default() {
                    default_positions[i] = true;
                }
            }
            if !f.modifiers.contains(Modifiers::ABSTRACT) {
                any_concrete = true;
            }
        }
        for sref in item.superclass.iter().chain(item.interfaces.iter()) {
            let Some(sid) =
                vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), cur, sref)
            else {
                return SuperCallLookup::Opaque;
            };
            if !seen.contains(&sid) {
                seen.push(sid);
                worklist.push(sid);
            }
        }
    }
    if !found {
        return SuperCallLookup::NotFound;
    }
    SuperCallLookup::Found {
        any_concrete,
        default_positions,
    }
}

/// Whether a `KT_VALUE_ARG` is named (`f(x = 1)`) or spread (`f(*xs)`) — either
/// shape breaks the simple positional-index matching the default-parameter
/// condition relies on.
fn value_arg_is_named_or_spread(arg: &SyntaxNode) -> bool {
    arg.children().any(|c| c.kind() == SyntaxKind::KT_NAME)
        || arg
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::STAR)
}

/// K13012 and K13019 — an invalid `super` call or constructor-delegation
/// call, each condition under its own code:
///
/// - **K13012, `super.member(...)` with defaulted arguments**: the call omits
///   trailing arguments that only have a value through a default parameter —
///   `super` dispatch is statically bound and cannot use the `$default`
///   synthetic bridge a normal call would;
/// - **K13019, constructor delegation**: a class with a primary constructor whose
///   secondary constructor either has no delegation call at all, or delegates
///   via `super(...)` instead of `this(...)` — only `this(...)` delegation to
///   the primary constructor is legal once one exists. An enum class's
///   illegal `super(...)` delegation is left to
///   `DelegationSuperCallInEnumConstructor` (`K24003`)'s exclusive
///   CST-decidable slice, so this check skips that specific shape — a missing
///   delegation call still fires for enum classes.
///
/// The abstract-`super`-member condition this card's Detection paragraph also
/// names is **not** duplicated here: it is already sound and fully covered by
/// [`KAbstractMemberAccessedDirectly`](DiagnosticKind::KAbstractMemberAccessedDirectly)
/// (`K07005`), the Kotlin twin of `AbstractMemberAccessedDirectly` (`J07005`) —
/// both are emitted by `vlie-infer`'s shared call walk, which picks the kind
/// from the source file's language. Re-checking it here with this theme's
/// coarser item-tree walk would either duplicate the diagnostic or
/// under-report next to the type-inference version — this check defers to it
/// entirely.
///
/// Two remaining FIR conditions this card's compiler-ref list cites are
/// deferred: `PROTECTED_CONSTRUCTOR_NOT_IN_SUPER_CALL`, and the
/// no-primary-constructor `EXPLICIT_DELEGATION_CALL_REQUIRED` case (needs
/// supertype constructor resolution). Neither has the infrastructure this
/// theme currently builds.
pub struct KotlinSuperCallErrorCheck;

impl SemanticCheck for KotlinSuperCallErrorCheck {
    fn name(&self) -> &'static str {
        "KotlinSuperCallErrorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KSuperCallWithDefaultParameters,
            DiagnosticKind::KPrimaryConstructorDelegationCallExpected,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinSuperCallErrorVisitor)
    }
}

struct KotlinSuperCallErrorVisitor;

impl SemanticVisitor for KotlinSuperCallErrorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_SUPER_EXPR, SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        match node.kind() {
            SyntaxKind::KT_SUPER_EXPR => check_super_call(node, cx, out),
            SyntaxKind::KT_CLASS_DECL => check_constructor_delegation(node, out),
            _ => {}
        }
    }
}

fn check_super_call(node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    if !receivers::is_super_dot_receiver(node) {
        return;
    }
    let Some(dot) = node.parent() else { return };
    let Some(call) = dot.parent() else { return };
    // Only an explicit call (`super.f(...)`) is in scope — property/field
    // access via `super` has no analogous default-argument or dispatch-bridge
    // hazard.
    if call.kind() != SyntaxKind::KT_CALL_EXPR || call.children().next().as_ref() != Some(&dot) {
        return;
    }
    let Some(member_tok) = receivers::dot_selector_token(&dot) else {
        return;
    };
    let member = SmolStr::new(vlie_parser::identifier_name(member_tok.text()));

    let Some(arg_list) = call
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
    else {
        return;
    };
    let args: Vec<SyntaxNode> = arg_list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
        .collect();
    let arg_count = args.len();
    let has_named_or_spread = args.iter().any(value_arg_is_named_or_spread);

    let Some(class) = node.ancestors().find(|a| {
        matches!(
            a.kind(),
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
        )
    }) else {
        return;
    };

    // A `super<Type>.member()` qualifier picks its resolved supertype directly.
    let qualifier_tid = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
        .and_then(|ty| {
            let type_ref = vlie_def::kotlin_type_ref(&ty);
            cx.resolve_type_ref_at(node, &type_ref)
        });

    let target_tid = match qualifier_tid {
        Some(tid) => Some(tid),
        None => {
            // Exactly one direct supertype whose closure declares this name —
            // two or more is `KAmbiguousSuper`'s responsibility, so this check
            // stays silent on that shape rather than double-report.
            let mut matches = Vec::new();
            for super_type in receivers::direct_supertype_nodes(&class) {
                let type_ref = vlie_def::kotlin_type_ref(&super_type);
                let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
                    continue;
                };
                if member_present_in_closure(cx, tid, member.as_str()) {
                    matches.push(tid);
                }
            }
            if matches.len() == 1 {
                Some(matches[0])
            } else {
                None
            }
        }
    };
    let Some(target_tid) = target_tid else {
        return;
    };

    let (any_concrete, default_positions) =
        match lookup_super_call_target(cx, target_tid, member.as_str()) {
            SuperCallLookup::Found {
                any_concrete,
                default_positions,
            } => (any_concrete, default_positions),
            SuperCallLookup::Opaque | SuperCallLookup::NotFound | SuperCallLookup::Ambiguous => {
                return;
            }
        };

    // An abstract-only target is already flagged by
    // `KAbstractMemberAccessedDirectly` (K07005, a cross-language type-inference
    // by-product), and an abstract function can never declare a default value
    // (`K14017`) — so there is nothing left to check here either way.
    if !any_concrete {
        return;
    }

    if has_named_or_spread {
        return;
    }
    if arg_count < default_positions.len() && default_positions[arg_count..].iter().any(|&d| d) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::KSuperCallWithDefaultParameters,
            member_tok.text_range(),
            [SmolStr::new(member)],
        ));
    }
}

/// Whether `start`'s transitive supertype closure declares a member named
/// `name` — used only to count how many of a class's direct supertypes are
/// plausible `super.name(...)` targets (the `KAmbiguousSuper` predicate).
/// Unresolved supertypes end that branch rather than assume presence.
fn member_present_in_closure(cx: &SemanticContext<'_>, start: TypeId<'_>, name: &str) -> bool {
    let mut seen = vec![start];
    let mut worklist = vec![start];
    let mut budget = MAX_SUPERTYPE_NODES;
    while let Some(cur) = worklist.pop() {
        if budget == 0 {
            break;
        }
        budget -= 1;
        let Some(item) = class_item_of(cx, cur) else {
            continue;
        };
        if item.members.iter().any(|m| match m {
            vlie_def::MemberItem::Method(f) => f.name.as_str() == name,
            vlie_def::MemberItem::Property(p) => p.name.as_str() == name,
            _ => false,
        }) {
            return true;
        }
        for sref in item.superclass.iter().chain(item.interfaces.iter()) {
            if let Some(sid) =
                vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), cur, sref)
                && !seen.contains(&sid)
            {
                seen.push(sid);
                worklist.push(sid);
            }
        }
    }
    false
}

/// A class with a primary constructor whose secondary constructor either lacks
/// a delegation call, or delegates via `super(...)` instead of `this(...)` —
/// only `this(...)` delegation to the primary constructor is legal once one
/// exists. Pure CST: no resolution needed.
fn check_constructor_delegation(class: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if class.kind() != SyntaxKind::KT_CLASS_DECL {
        return;
    }
    if !class
        .children()
        .any(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
    {
        return;
    }
    // An enum class's illegal `super(...)` delegation is
    // `DelegationSuperCallInEnumConstructor` (K24003)'s exclusive CST-decidable
    // slice — skip that specific shape here so the two checks never
    // double-report the same node. A missing delegation call is not that
    // card's concern, so it still fires for enum classes below.
    let is_enum = class_is_enum(class);
    let Some(class_name) = class
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| last_ident(&n))
    else {
        return;
    };
    for body in class
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
    {
        for sec in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
        {
            let deleg = sec
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL);
            let (anchor, flag) = match &deleg {
                None => {
                    let anchor = sec
                        .children_with_tokens()
                        .filter_map(|c| c.into_token())
                        .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "constructor")
                        .map(|t| t.text_range())
                        .unwrap_or_else(|| sec.text_range());
                    (anchor, true)
                }
                Some(call) => {
                    let is_super = !is_enum
                        && call
                            .children_with_tokens()
                            .any(|c| c.kind() == SyntaxKind::KT_SUPER_KW);
                    (call.text_range(), is_super)
                }
            };
            if flag {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KPrimaryConstructorDelegationCallExpected,
                    anchor,
                    [class_name.clone()],
                ));
            }
        }
    }
}
