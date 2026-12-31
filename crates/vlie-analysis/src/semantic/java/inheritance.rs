// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Overriding & inheritance semantic checks (theme `EJ13`).
//!
//! Structural supertype-list rules that run over the resolved model: they
//! resolve each `extends`/`implements` reference to its declaration and inspect
//! the supertype closure. Ranges come from the CST (`cx.cst_root()`), which the
//! diet item tree does not carry.

use std::collections::hash_map::Entry;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{ClassItem, DeclKind, MemberItem, Modifiers, Name, TypeRef};
use vlie_infer::ReturnSubstitution;
use vlie_parser::ast::java::modifier_annotations;
use vlie_parser::positioning::{declaration_header, declaration_keyword};
use vlie_parser::{AstNode, SyntaxNode};
use vlie_salsa::{TypeId, WellKnownAnnotation, WellKnownType};

use crate::semantic::common::{
    MAX_SUPERTYPE_NODES, class_item_of, declaration_place, declared_class, erasure_key,
    is_interface, last_ident,
};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The base type name of a `CLASS_TYPE` node — the last `NAME_REF` that is a
/// direct child (so type arguments inside a `TYPE_ARG_LIST` are ignored, unlike
/// [`last_ident`], which would return a generic argument's name).
fn class_type_base_name(class_type: &SyntaxNode) -> Option<SmolStr> {
    class_type_name_ref_idents(class_type).last().cloned()
}

/// Every direct-child `NAME_REF` segment's `IDENT` text, in source order
/// (`a.b.C` → `["a", "b", "C"]`). Shared by [`class_type_base_name`] (the
/// last segment) and [`class_type_qualified_ref`] (the full dotted path).
fn class_type_name_ref_idents(class_type: &SyntaxNode) -> Vec<SmolStr> {
    class_type
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .filter_map(|nr| {
            nr.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))
        })
        .collect()
}

/// A `CLASS_TYPE` node's full dotted reference (`ListView.Iterator` →
/// qualifier `["ListView"]`, name `"Iterator"`), not just its last segment —
/// needed to resolve a qualified `extends`/`implements` entry to the right
/// declaration (a nested type reached through its own enclosing class, not
/// an unrelated same-simple-name top-level type). `named_ref`'s bare form
/// silently dropped every qualifier segment, so `extends Outer.Inner`
/// resolved "Inner" through ordinary unqualified scope resolution instead
/// of walking through `Outer` — landing on any other same-named type
/// (`ListView.Iterator`, implementing `java.util.Iterator`, resolved as
/// `io.vavr.collection.Iterator`, an unrelated interface) and misreporting
/// a perfectly legal `extends` as `J14009`.
fn class_type_qualified_ref(class_type: &SyntaxNode) -> Option<TypeRef> {
    let idents = class_type_name_ref_idents(class_type);
    let (name, qualifier) = idents.split_last()?;
    Some(TypeRef::named(
        qualifier
            .iter()
            .map(|s| Name::new(s.as_str()))
            .collect::<Vec<_>>(),
        Name::new(name.as_str()),
    ))
}

/// Whether `tid` resolves to an `enum` type.
fn is_enum(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    matches!(cx.type_decl(tid).kind(cx.db()), DeclKind::Enum)
}

// ── J14021 InvalidSupertype ──────────────────────────────────────────────

/// J14021 — a class whose `extends` names `java.lang.Record` or
/// `java.lang.Enum` (JLS 8.1.4): only a record or an enum has either as its
/// superclass, and only implicitly.
pub struct InvalidSupertypeCheck;

impl SemanticCheck for InvalidSupertypeCheck {
    fn name(&self) -> &'static str {
        "InvalidSupertypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JInvalidSupertype]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InvalidSupertypeVisitor)
    }
}

struct InvalidSupertypeVisitor;

impl SemanticVisitor for InvalidSupertypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        let Some(sref) = cls.superclass.as_ref() else {
            return;
        };
        let Some(sid) = vlie_resolve::resolve_supertype_ref_in(cx.db(), cx.view(), tid, sref)
        else {
            return;
        };
        let (kind, class) = match WellKnownType::of(&sid.fqn(cx.db())) {
            Some(WellKnownType::JavaLangRecord) => ("record", "Record"),
            Some(WellKnownType::JavaLangEnum) => ("enum", "Enum"),
            _ => return,
        };
        // javac reports at the class's keyword, after its modifiers.
        let at = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::CLASS_KW)
            .map_or_else(|| node.text_range(), |t| t.text_range());
        out.push(Diagnostic::with_args(
            DiagnosticKind::JInvalidSupertype,
            at,
            [SmolStr::new(kind), SmolStr::new(class)],
        ));
    }
}

// ── J13001 CyclicInheritance ─────────────────────────────────────────────

/// J13001 — a class or interface whose `extends`/`implements` closure includes
/// itself.
pub struct CyclicInheritanceCheck;

impl SemanticCheck for CyclicInheritanceCheck {
    fn name(&self) -> &'static str {
        "CyclicInheritanceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::CyclicInheritance]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CyclicInheritanceVisitor)
    }
}

struct CyclicInheritanceVisitor;

impl SemanticVisitor for CyclicInheritanceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            return;
        };
        let Some(name) = last_ident(&name_node) else {
            return;
        };
        let Some(start) = declared_class(cx, node) else {
            return;
        };

        // Supertype walk from `start`, each id with the index of the id it
        // was reached from, so the cycle is the path back from the id whose
        // supertype is `start`.
        let mut reached: Vec<(TypeId<'_>, usize)> = vec![(start, 0)];
        let mut visited = rustc_hash::FxHashSet::default();
        visited.insert(start);
        let mut next = 0;
        let mut closing = None;
        while next < reached.len() && reached.len() <= MAX_SUPERTYPE_NODES {
            let (tid, _) = reached[next];
            let at = next;
            next += 1;
            let Some(item) = class_item_of(cx, tid) else {
                continue;
            };
            for sref in item.superclass.iter().chain(item.interfaces.iter()) {
                let Some(sid) =
                    vlie_resolve::resolve_supertype_ref_in(cx.db(), cx.view(), tid, sref)
                else {
                    continue;
                };
                if sid == start {
                    closing = Some(at);
                    break;
                }
                if visited.insert(sid) {
                    reached.push((sid, at));
                }
            }
            if closing.is_some() {
                break;
            }
        }
        let Some(mut at) = closing else {
            return;
        };
        let mut cycle = vec![reached[at].0];
        while at != 0 {
            at = reached[at].1;
            cycle.push(reached[at].0);
        }

        // javac reports a cycle once, at the member it reads first, so a
        // cycle reports at its first member by file and position (REQ-4750).
        // A member with no source declaration has no place to compare.
        let own = declaration_place(cx, start);
        if cycle
            .iter()
            .filter_map(|&member| declaration_place(cx, member))
            .any(|place| Some(place) < own)
        {
            return;
        }
        out.push(Diagnostic::with_args(
            DiagnosticKind::CyclicInheritance,
            declaration_header(node),
            [name],
        ));
    }
}

// ── J13003 RepeatedInterface ─────────────────────────────────────────────

/// J13003 — the same interface listed more than once in an `implements`
/// (class) or `extends` (interface) list.
pub struct RepeatedInterfaceCheck;

impl SemanticCheck for RepeatedInterfaceCheck {
    fn name(&self) -> &'static str {
        "RepeatedInterfaceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::RepeatedInterface]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RepeatedInterfaceVisitor)
    }
}

struct RepeatedInterfaceVisitor;

impl SemanticVisitor for RepeatedInterfaceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::IMPLEMENTS_LIST, SyntaxKind::EXTENDS_LIST]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Key each entry by the interface its name resolves to, whatever its
        // type arguments: an interface named twice is the same interface
        // (JLS 8.1.5), so `Runnable, java.lang.Runnable` and `Box<A>, Box<B>`
        // both repeat, the second also a J13002 clash. A name that doesn't
        // resolve is J06007's and is never compared. A parameterized entry is
        // reported at its type arguments, as javac reports it.
        let mut seen = FxHashSet::default();
        for ty in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        {
            let Some(name) = class_type_base_name(&ty) else {
                continue;
            };
            let Some(tid) =
                class_type_qualified_ref(&ty).and_then(|r| cx.resolve_type_ref_at(&ty, &r))
            else {
                continue;
            };
            if !seen.insert(tid) {
                let at = ty
                    .children()
                    .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
                    .map_or_else(|| ty.text_range(), |a| a.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::RepeatedInterface,
                    at,
                    [name],
                ));
            }
        }
    }
}

// ── J13012 NotAnOverride ─────────────────────────────────────────────────

/// Method names declared on `java.lang.Object` — an `@Override` on one of these
/// is legitimate even with no visible supertype, since every class extends
/// `Object` (absent from the gold harness).
const OBJECT_METHODS: &[&str] = &[
    "toString",
    "hashCode",
    "equals",
    "clone",
    "finalize",
    "getClass",
    "notify",
    "notifyAll",
    "wait",
];

/// J13012 — a method annotated `@Override` that overrides nothing: no method
/// of the class's supertype closure, each supertype resolved where its own
/// declaration names it, has its name and its parameters' erasures as
/// members of the class (`vlie_infer::overridden_methods`, JLS 8.4.8.1).
/// Conservative: a closure or a signature that can't be read leaves the
/// method unjudged, and an `Object` method name is always exempt.
pub struct NotAnOverrideCheck;

impl SemanticCheck for NotAnOverrideCheck {
    fn name(&self) -> &'static str {
        "NotAnOverrideCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::StaticMethodAnnotatedOverride,
            DiagnosticKind::NotAnOverride,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NotAnOverrideVisitor)
    }
}

struct NotAnOverrideVisitor;

impl SemanticVisitor for NotAnOverrideVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // The type's own methods carrying `@Override`, each with the
        // annotation the diagnostic is reported at.
        let overriding: Vec<(SmolStr, SyntaxNode, TextRange)> = node
            .children()
            .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
            .into_iter()
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
            .filter_map(|m| {
                let annotation = override_annotation(cx, &m)?;
                let name_node = m.children().find(|c| c.kind() == SyntaxKind::NAME)?;
                let name = last_ident(&name_node)?;
                // The name's identifier, which is where the declaration's
                // name range (`decl_name_ranges`) starts and ends.
                let name_range = name_node
                    .children_with_tokens()
                    .find(|t| t.kind() == SyntaxKind::IDENT)?
                    .text_range();
                // J13014: a static method hides and never overrides, so
                // `@Override` on one is an error whatever the supertypes hold
                // (JLS 9.6.4.4).
                if method_is_static(&m) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::StaticMethodAnnotatedOverride,
                        annotation.text_range(),
                        [name],
                    ));
                    return None;
                }
                Some((name, annotation, name_range))
            })
            .collect();
        if overriding.is_empty() {
            return;
        }
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let fim = cx.import_map();
        let db = cx.db();
        let Some(item) = class_item_of(cx, tid) else {
            return;
        };
        let Some(overridden) = vlie_infer::overridden_methods(db, cx.file().file_id(db), tid)
        else {
            return;
        };
        let names = vlie_hir::decl_name_ranges(db, cx.file());
        let mut methods = FxHashMap::default();
        for (index, member) in item.members.iter().enumerate() {
            if let MemberItem::Method(f) = member
                && let Some(&range) = names.get(f.ast_id.0 as usize)
            {
                methods.entry(range).or_insert(index);
            }
        }
        let components: FxHashSet<_> = item.record_components.iter().map(|c| &c.name).collect();
        // The closure reads `Object`'s methods when the class path holds
        // it, an interface's only the public ones (JLS 9.2); without it an
        // `Object` method name is exempt.
        let object_read = vlie_def::resolve_type_id(db, "java.lang", "Object").is_some();
        for (mname, annotation, name_range) in overriding {
            if !object_read && OBJECT_METHODS.contains(&mname.as_str()) {
                continue;
            }
            let index = methods.get(&name_range).copied();
            // A record's explicit accessor of a component may carry
            // `@Override` (JLS 9.6.4.4).
            let accessor = index.is_some_and(|i| {
                matches!(&item.members[i], MemberItem::Method(f)
                    if f.params.is_empty()
                        && components.contains(&f.name))
            });
            // javac's `Check.isOverrider` compares the results too: a
            // method of the same signature whose return type can't stand
            // for the inherited one overrides nothing (JLS 8.4.8.3).
            let overrides_nothing = !accessor
                && index.is_some_and(|i| {
                    let own = i as u32;
                    overridden.get(&own).is_some_and(|methods| {
                        methods.iter().all(|&method| {
                            vlie_infer::implementation_return_substitutable(
                                db,
                                &fim,
                                tid,
                                (tid, own),
                                method,
                            ) == Some(ReturnSubstitution::Incompatible)
                        })
                    })
                });
            if !overrides_nothing {
                continue;
            }
            out.push(Diagnostic::with_args(
                DiagnosticKind::NotAnOverride,
                annotation.text_range(),
                [mname],
            ));
        }
    }
}

/// Whether a `METHOD_DECL` node carries the `static` modifier.
fn method_is_static(method: &SyntaxNode) -> bool {
    method
        .children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|ml| {
            ml.children_with_tokens()
                .any(|t| t.kind() == SyntaxKind::STATIC_KW)
        })
}

/// Whether a `METHOD_DECL` node carries an `@Override` annotation.
/// The `@Override` annotation on a `METHOD_DECL`, where javac reports the
/// override errors it checks (JLS 9.6.4.4).
fn override_annotation(cx: &SemanticContext<'_>, method: &SyntaxNode) -> Option<SyntaxNode> {
    modifier_annotations(method)
        .find(|ann| {
            last_ident(ann.syntax()).is_some_and(|n| n == "Override")
                && names_java_lang_override(cx, ann.syntax())
        })
        .map(|ann| ann.syntax().clone())
}

/// Whether `annotation`, named `Override`, is `java.lang.Override`: a member
/// or imported annotation interface named `Override` shadows it (JLS 6.4.1),
/// and javac checks only `java.lang.Override`'s use (`Check.checkOverrideAnnotations`).
/// A name that resolves to nothing is read as `java.lang.Override`.
fn names_java_lang_override(cx: &SemanticContext<'_>, annotation: &SyntaxNode) -> bool {
    let Some(type_ref) = super::annotations::annotation_type_ref(annotation) else {
        return true;
    };
    match cx.resolve_type_ref_at(annotation, &type_ref) {
        Some(tid) => tid
            .fqn(cx.db())
            .is_annotation(WellKnownAnnotation::Override),
        None => true,
    }
}

// ── J13005 / J13007 override-pairing rules ───────────────────────────────

/// Widening rank of a visibility — higher is more accessible.
fn visibility_rank(v: vlie_def::Visibility) -> u8 {
    use vlie_def::Visibility::*;
    match v {
        Public => 4,
        Protected => 3,
        PackagePrivate | Internal => 2,
        Private => 1,
    }
}

/// Display name of a visibility for diagnostics.
fn visibility_name(v: vlie_def::Visibility) -> &'static str {
    use vlie_def::Visibility::*;
    match v {
        Public => "public",
        Protected => "protected",
        PackagePrivate => "package-private",
        Internal => "internal",
        Private => "private",
    }
}

/// Adds the overridden method's name as a related location when its declaring
/// type `owner` is in source; a class-file method has no location to show
/// (REQ-3420).
fn with_overridden(
    diagnostic: Diagnostic,
    cx: &SemanticContext<'_>,
    owner: vlie_salsa::TypeId<'_>,
    overridden: &vlie_def::FunctionItem,
) -> Diagnostic {
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(cx.db()) else {
        return diagnostic;
    };
    let Some(source) = cx.db().lookup_file(file) else {
        return diagnostic;
    };
    match vlie_hir::decl_name_ranges(cx.db(), source).get(overridden.ast_id.0 as usize) {
        Some(&range) => diagnostic.with_related(file, range, "overridden method"),
        None => diagnostic,
    }
}

/// Check each matching source or library declaration once per rule.
pub struct OverrideRulesCheck;

impl SemanticCheck for OverrideRulesCheck {
    fn name(&self) -> &'static str {
        "OverrideRulesCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::InstanceMethodOverridesStatic,
            DiagnosticKind::StaticMethodHidesInstance,
            DiagnosticKind::OverrideIncompatibleReturn,
            DiagnosticKind::OverridesFinalStaticOrPrivate,
            DiagnosticKind::OverrideWeakerAccess,
            DiagnosticKind::OverrideDropsVarargs,
            DiagnosticKind::OverrideAddsVarargs,
            DiagnosticKind::UncheckedOverrideReturn,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(OverrideRulesVisitor)
    }
}

struct OverrideRulesVisitor;

impl SemanticVisitor for OverrideRulesVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        let fim = cx.import_map();
        let set = vlie_infer::inherited_method_closure(db, cx.view(), tid);
        let names = vlie_hir::decl_name_ranges(db, cx.file());
        // Preserve the closure's target order within each erased signature.
        let mut inherited = FxHashMap::default();
        for target in set.methods.iter().filter(|d| d.owner != tid) {
            if let Some(erasures) = &target.erasures {
                inherited
                    .entry((&target.name, erasures))
                    .or_insert_with(Vec::new)
                    .push(target);
            }
        }
        for own in set.methods.iter().filter(|d| d.owner == tid) {
            let Some(MemberItem::Method(m)) = cls.members.get(own.index as usize) else {
                continue;
            };
            if !super::class_kind::valid_override_declaration(cls, m) {
                continue;
            }
            let Some(&range) = names.get(m.ast_id.0 as usize) else {
                continue;
            };
            let Some(erasures) = &own.erasures else {
                continue;
            };
            let Some(targets) = inherited.get(&(&own.name, erasures)) else {
                continue;
            };
            let mut reported = Vec::new();
            let mut own_parameters = None;
            for &target in targets {
                let sid = target.owner;
                let mut emit = |diagnostic: Diagnostic| {
                    if reported.contains(&diagnostic.kind) {
                        return;
                    }
                    reported.push(diagnostic.kind);
                    out.push(match source_method(cx, sid, target.index) {
                        Some(f) => with_overridden(diagnostic, cx, sid, f),
                        None => diagnostic,
                    });
                };
                if own.is_static != target.is_static {
                    let kind = if own.is_static {
                        DiagnosticKind::StaticMethodHidesInstance
                    } else {
                        DiagnosticKind::InstanceMethodOverridesStatic
                    };
                    emit(Diagnostic::with_args(
                        kind,
                        range,
                        [SmolStr::new(m.name.as_str())],
                    ));
                    continue;
                }
                if !erasures.is_empty() || own.is_generic || target.is_generic {
                    let Some(a) = own_parameters
                        .get_or_insert_with(|| {
                            vlie_infer::member_parameters(db, &fim, tid, tid, own.index)
                        })
                        .as_ref()
                    else {
                        continue;
                    };
                    let Some(b) = vlie_infer::member_parameters(db, &fim, tid, sid, target.index)
                    else {
                        continue;
                    };
                    if a.subsignature(db, tid, &b) != Some(true) {
                        continue;
                    }
                }
                if own.varargs != target.varargs {
                    let kind = if target.varargs {
                        DiagnosticKind::OverrideDropsVarargs
                    } else {
                        DiagnosticKind::OverrideAddsVarargs
                    };
                    if cx.check_enabled(kind) {
                        vlie_common::counters::record_check(kind);
                        emit(Diagnostic::with_args(
                            kind,
                            range,
                            [SmolStr::new(m.name.as_str())],
                        ));
                    }
                }
                if target.modifiers.contains(Modifiers::FINAL) {
                    emit(Diagnostic::with_args(
                        DiagnosticKind::OverridesFinalStaticOrPrivate,
                        range,
                        [SmolStr::new(m.name.as_str())],
                    ));
                }
                match vlie_infer::implementation_return_substitutable(
                    db,
                    &fim,
                    tid,
                    (tid, own.index),
                    (sid, target.index),
                ) {
                    Some(ReturnSubstitution::Incompatible) => emit(Diagnostic::new(
                        DiagnosticKind::OverrideIncompatibleReturn,
                        range,
                    )),
                    Some(ReturnSubstitution::Unchecked)
                        if cx.check_enabled(DiagnosticKind::UncheckedOverrideReturn) =>
                    {
                        vlie_common::counters::record_check(
                            DiagnosticKind::UncheckedOverrideReturn,
                        );
                        let mut diagnostic = Diagnostic::with_args(
                            DiagnosticKind::UncheckedOverrideReturn,
                            range,
                            [SmolStr::new(m.name.as_str())],
                        );
                        if target.is_abstract || set.is_interface(sid) {
                            diagnostic = diagnostic.with_suppression_at(node.text_range().start());
                        }
                        emit(diagnostic);
                    }
                    _ => {}
                }
                if visibility_rank(own.visibility) < visibility_rank(target.visibility) {
                    emit(Diagnostic::with_args(
                        DiagnosticKind::OverrideWeakerAccess,
                        range,
                        [
                            SmolStr::new(visibility_name(own.visibility)),
                            SmolStr::new(visibility_name(target.visibility)),
                        ],
                    ));
                }
            }
        }
        // J13018 for an inherited method: javac checks each method a class
        // inherits from a superclass against the interface or abstract
        // method it overrides, and reports an unchecked return at the
        // class's keyword, so every subclass of such an override repeats the
        // warning.
        if cx.check_enabled(DiagnosticKind::UncheckedOverrideReturn)
            && let Some(keyword) = node
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::CLASS_KW)
        {
            inherited_unchecked_returns(cx, tid, &set, &fim, keyword.text_range(), out);
        }
    }
}

/// Reports, at `at`, each abstract method of `class`'s closure whose
/// implementation `class` inherits from a superclass, source or class file,
/// returns a type substitutable for the abstract method's only through an
/// unchecked conversion, both read as members of `class`. This is javac's
/// `Check.checkImplementations`: it runs `checkOverride` on each abstract
/// method of every abstract type in the closure against its implementation
/// in `class`, found first along the superclass chain
/// (`Types.implementation`), so every subclass of such an implementation
/// repeats the warning, and a raw superclass erases the implementation's
/// return type (`Types.memberType`). An implementation `class` declares
/// itself is checked at its declaration.
fn inherited_unchecked_returns<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    closure: &vlie_infer::InheritedMethodClosure<'db>,
    fim: &vlie_resolve::FileImportMap<'db>,
    at: rowan::TextRange,
    out: &mut Vec<Diagnostic>,
) {
    if !closure.complete {
        return;
    }
    let db = cx.db();
    let mut abstracts = closure
        .methods
        .iter()
        .filter(|d| d.owner != class && d.is_abstract && !d.is_static)
        .peekable();
    if abstracts.peek().is_none() {
        return;
    }
    // Root first, then superclass chain. The first class declaration
    // of each signature is the candidate for every abstract owner.
    let mut implementations = FxHashMap::default();
    for method in &closure.methods {
        if !method.is_static
            && !closure.is_interface(method.owner)
            && let Some(erasures) = &method.erasures
        {
            implementations
                .entry((&method.name, erasures))
                .or_insert(method);
        }
    }
    for abs in abstracts {
        let Some(erasures) = &abs.erasures else {
            continue;
        };
        let Some(&implementation) = implementations.get(&(&abs.name, erasures)) else {
            continue;
        };
        if implementation.owner == class
            || (implementation.owner, implementation.index) == (abs.owner, abs.index)
        {
            continue;
        }
        if vlie_infer::implementation_return_substitutable(
            db,
            fim,
            class,
            (implementation.owner, implementation.index),
            (abs.owner, abs.index),
        ) != Some(ReturnSubstitution::Unchecked)
        {
            continue;
        }
        vlie_common::counters::record_check(DiagnosticKind::UncheckedOverrideReturn);
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::UncheckedOverrideReturn,
            at,
            [SmolStr::new(implementation.name.as_str())],
        )
        .with_suppression_at(at.start());
        out.push(match source_method(cx, abs.owner, abs.index) {
            Some(f) => with_overridden(diagnostic, cx, abs.owner, f),
            None => diagnostic,
        });
    }
}

/// The source declaration of the method at `index` of `owner`.
fn source_method<'db>(
    cx: &SemanticContext<'db>,
    owner: TypeId<'_>,
    index: u32,
) -> Option<&'db vlie_def::FunctionItem> {
    match class_item_of(cx, owner)?.members.get(index as usize)? {
        MemberItem::Method(f) => Some(f),
        _ => None,
    }
}

fn java_lang_object() -> TypeRef {
    TypeRef::named([Name::new("java"), Name::new("lang")], Name::new("Object"))
}

/// J13008 — a class that isn't abstract and leaves an abstract method
/// unimplemented (JLS 8.1.1.1), as javac's `Check.checkAllDefined` reports
/// the first one `Types.firstUnimplementedAbstract` finds: a named or local
/// class at its header, an anonymous class at its body's `{`, and an enum
/// constant's class body at the constant's name. An enum is checked only
/// when no constant has a class body, because javac marks one that has
/// such a constant abstract when it leaves a method unimplemented
/// (`ClassSymbol.markAbstractIfNeeded`). Silent when a supertype doesn't
/// resolve.
pub struct AbstractMethodNotImplementedCheck;

impl SemanticCheck for AbstractMethodNotImplementedCheck {
    fn name(&self) -> &'static str {
        "AbstractMethodNotImplementedCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AbstractMethodNotImplemented]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AbstractMethodNotImplementedVisitor)
    }
}

struct AbstractMethodNotImplementedVisitor;

impl SemanticVisitor for AbstractMethodNotImplementedVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(cname) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| last_ident(&n))
        else {
            return;
        };
        // A class whose name an import or another declaration also gives
        // resolves to that one; only the declaration's own type is checked.
        let Some(tid) = declared_class(cx, node).filter(|t| match t.origin(cx.db()) {
            vlie_salsa::DeclOrigin::Source(file) => cx.declares(file),
            vlie_salsa::DeclOrigin::Local { .. } => true,
            _ => false,
        }) else {
            return;
        };
        let declared_abstract = node
            .children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .is_some_and(|mods| {
                mods.children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::ABSTRACT_KW)
            });
        if declared_abstract || node.kind() == SyntaxKind::ENUM_DECL && has_constant_body(node) {
            return;
        }
        report_unimplemented(cx, tid, cname, declaration_header(node), out);
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for anonymous in anonymous_classes(cx) {
            let name = SmolStr::new(format!("<anonymous {}>", anonymous.base_name));
            report_unimplemented(cx, anonymous.class, name, anonymous.at, out);
        }
    }
}

/// An anonymous class a Java file declares, a constant's class body
/// included.
pub(crate) struct AnonymousClass<'db> {
    /// The class.
    pub(crate) class: TypeId<'db>,
    /// The body whose expression creates it.
    pub(crate) declaring: vlie_hir::FunctionLoc<'db>,
    /// The creating expression in that body, when lowering recorded one.
    pub(crate) creation: Option<vlie_hir::ExprId<'db>>,
    /// Name for J13008, without copying the whole base type.
    base_name: SmolStr,
    /// The new expression or enum constant, local to this query.
    pub(super) declaration: SyntaxNode,
    /// Where javac reports about the class: its body's opening brace or
    /// the enum constant's name.
    pub(crate) at: TextRange,
}

#[derive(Default)]
pub(in crate::semantic) struct AnonymousClasses<'db> {
    ordered: Vec<AnonymousClass<'db>>,
    by_position: FxHashMap<TextRange, usize>,
}

/// Build both indexes in declaration order. An enum constant's expression
/// site is its argument list or name, while its declaration covers the
/// whole constant. The anonymous type identifies the creation for both
/// enum constants and ordinary new expressions.
fn anonymous_index<'a, 'db>(cx: &'a SemanticContext<'db>) -> &'a AnonymousClasses<'db> {
    cx.anonymous.get_or_init(|| {
        let db = cx.db();
        let root = cx.cst_root();
        let mut found = AnonymousClasses::default();
        for &declaring in cx.java_bodies() {
            let body = vlie_hir::function_body(db, declaring);
            if body.body.anonymous_classes.is_empty() {
                continue;
            }
            let mut creations = FxHashMap::default();
            for (expr, value) in body.body.exprs.iter() {
                if let vlie_hir::Expr::NewAnonymous {
                    anonymous_type_id, ..
                } = value
                {
                    creations.entry(*anonymous_type_id).or_insert(expr);
                }
            }
            let base = vlie_hir::body_base_offset(db, declaring);
            for (index, info) in body.body.anonymous_classes.iter().enumerate() {
                let Some(declaration) = info
                    .declaration_site
                    .as_ref()
                    .and_then(|site| site.node_in_file(&root, base))
                else {
                    continue;
                };
                let Some(at) = anonymous_class_position(&declaration) else {
                    continue;
                };
                let Entry::Vacant(slot) = found.by_position.entry(at) else {
                    continue;
                };
                slot.insert(found.ordered.len());
                let class = vlie_hir::anonymous_class_type_id(db, declaring, index as u32);
                let base_name = match info.base_type.unannotated() {
                    TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
                    _ => SmolStr::default(),
                };
                found.ordered.push(AnonymousClass {
                    class,
                    declaring,
                    creation: creations.get(&class).copied(),
                    base_name,
                    declaration,
                    at,
                });
            }
        }
        found
    })
}

/// Every anonymous declaration once, in the order of its declaring body.
pub(crate) fn anonymous_classes<'a, 'db>(
    cx: &'a SemanticContext<'db>,
) -> &'a [AnonymousClass<'db>] {
    &anonymous_index(cx).ordered
}

pub(super) fn anonymous_class_at<'a, 'db>(
    cx: &'a SemanticContext<'db>,
    at: TextRange,
) -> Option<&'a AnonymousClass<'db>> {
    let index = anonymous_index(cx);
    index.ordered.get(*index.by_position.get(&at)?)
}

#[test]
fn anonymous_creations_are_indexed_once_per_context() {
    let mut source = String::from(
        "enum E { ONE {}, TWO {} } class C { Object field = new Object() {}; void run() {",
    );
    for _ in 0..64 {
        source.push_str("new Object() {};");
    }
    source.push_str("} }");
    let (mut db, file) = vlie_salsa::TestDb::single_java(&source);
    db.seal_workspace();
    let cx = SemanticContext::new(db.db(), file);
    let classes = anonymous_classes(&cx);
    assert_eq!(classes.len(), 67);
    let again = anonymous_classes(&cx);
    assert_eq!(
        classes.as_ptr(),
        again.as_ptr(),
        "reuse the declaration order"
    );
    for anonymous in classes {
        let found = anonymous_class_at(&cx, anonymous.at).expect("position lookup");
        assert!(std::ptr::eq(found, anonymous));
        let body = vlie_hir::function_body(cx.db(), found.declaring);
        let expr = found.creation.expect("anonymous creation");
        assert!(matches!(
            &body.body.exprs[expr],
            vlie_hir::Expr::NewAnonymous { anonymous_type_id, .. }
                if *anonymous_type_id == found.class
        ));
    }
}

/// Reports J13008 at `at` for `class`, named `name` in the message, when it
/// leaves an abstract method unimplemented. A class inheriting two
/// parameterizations of one interface is J13002, and javac checks its
/// members no further.
fn report_unimplemented<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    name: SmolStr,
    at: TextRange,
    out: &mut Vec<Diagnostic>,
) {
    if conflicting_parameterizations(cx, class).is_some() {
        return;
    }
    let Some(undef) =
        vlie_infer::first_unimplemented_abstract(cx.db(), cx.file().file_id(cx.db()), class)
    else {
        return;
    };
    let owner = undef
        .owner
        .fqn(cx.db())
        .class_path
        .last()
        .cloned()
        .unwrap_or_default();
    out.push(Diagnostic::with_args(
        DiagnosticKind::AbstractMethodNotImplemented,
        at,
        [name, SmolStr::new(undef.name.as_str()), owner],
    ));
}

/// Whether an enum declaration has a constant with a class body, which
/// makes the enum not implicitly final (JLS 8.9).
fn has_constant_body(node: &SyntaxNode) -> bool {
    node.descendants()
        .filter(|d| d.kind() == SyntaxKind::ENUM_CONSTANT)
        .filter(|c| c.ancestors().nth(2).as_ref() == Some(node))
        .any(|c| c.children().any(|b| b.kind() == SyntaxKind::CLASS_BODY))
}

/// Where javac reports about the anonymous class `creation` declares: an
/// enum constant's name, or the `{` of a creation's class body.
pub(super) fn anonymous_class_position(creation: &SyntaxNode) -> Option<TextRange> {
    if creation.kind() == SyntaxKind::ENUM_CONSTANT {
        return creation
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .map(|n| n.text_range())
            .or_else(|| {
                creation
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map(|t| t.text_range())
            });
    }
    creation
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)?
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::L_BRACE)
        .map(|t| t.text_range())
}

// ── J13002 InheritsGenericWithDifferentArgs ──────────────────────────────

/// J13002 — a type whose direct supertypes include two parameterizations of the
/// same generic base with different type arguments (`implements Comparable<String>,
/// Comparable<Integer>`). The Java collector discards type arguments, so this
/// reads the `TYPE_ARG_LIST` text directly from the CST.
pub struct InheritsGenericWithDifferentArgsCheck;

impl SemanticCheck for InheritsGenericWithDifferentArgsCheck {
    fn name(&self) -> &'static str {
        "InheritsGenericWithDifferentArgsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::InheritsGenericWithDifferentArgs]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InheritsGenericWithDifferentArgsVisitor)
    }
}

struct InheritsGenericWithDifferentArgsVisitor;

impl SemanticVisitor for InheritsGenericWithDifferentArgsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        if let Some([name, previous, current]) = conflicting_parameterizations(cx, tid) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::InheritsGenericWithDifferentArgs,
                declaration_header(node),
                [name, previous, current],
            ));
        }
    }
}

/// `type_ref` as Java source writes it, for a message.
fn type_ref_text(type_ref: &TypeRef) -> String {
    match type_ref.unannotated() {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } => {
            let mut text: String = qualifier
                .iter()
                .map(|q| format!("{}.", q.as_str()))
                .collect();
            text.push_str(name.as_str());
            if !type_args.is_empty() {
                let args: Vec<String> = type_args.iter().map(type_ref_text).collect();
                text.push_str(&format!("<{}>", args.join(",")));
            }
            text
        }
        TypeRef::Primitive(p) => format!("{p:?}").to_lowercase(),
        TypeRef::Array { element, .. } => format!("{}[]", type_ref_text(element)),
        TypeRef::Wildcard { bound: None } => "?".to_string(),
        TypeRef::Wildcard {
            bound: Some((direction, bound)),
        } => {
            let word = match direction {
                vlie_def::WildcardBound::Extends => "extends",
                vlie_def::WildcardBound::Super => "super",
            };
            format!("? {word} {}", type_ref_text(bound))
        }
        _ => "?".to_string(),
    }
}

/// A key naming the type `type_ref` denotes as written in `class`, its type
/// arguments included, so two spellings of one type key alike. A name in
/// `vars` is one of `class`'s type variables. `None` when a name doesn't
/// resolve.
fn resolved_type_key(
    cx: &SemanticContext<'_>,
    class: TypeId<'_>,
    type_ref: &TypeRef,
    vars: &FxHashSet<&str>,
) -> Option<String> {
    match type_ref.unannotated() {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } => {
            if qualifier.is_empty() && type_args.is_empty() && vars.contains(&name.as_str()) {
                return Some(format!("tv:{name}"));
            }
            let base =
                vlie_resolve::resolve_type_ref_in_class_in(cx.db(), cx.view(), class, type_ref)?;
            let args = type_args
                .iter()
                .map(|a| resolved_type_key(cx, class, a, vars))
                .collect::<Option<Vec<_>>>()?;
            Some(format!("{:?}<{}>", base.fqn(cx.db()), args.join(",")))
        }
        TypeRef::Primitive(p) => Some(format!("p:{p:?}")),
        TypeRef::Array { element, .. } => {
            Some(format!("[{}", resolved_type_key(cx, class, element, vars)?))
        }
        TypeRef::Wildcard { bound: None } => Some("?".to_string()),
        TypeRef::Wildcard {
            bound: Some((direction, bound)),
        } => Some(format!(
            "?{direction:?}:{}",
            resolved_type_key(cx, class, bound, vars)?
        )),
        _ => None,
    }
}

/// The base and the two printed parameterizations when `tid`'s supertype
/// closure, direct supertypes and superclass chain included, holds two
/// different parameterizations of one generic type (JLS 8.1.5). Types are
/// compared resolved, never as written, so `Comparable<String>` and
/// `Comparable<java.lang.String>` are one parameterization.
fn conflicting_parameterizations<'db>(
    cx: &SemanticContext<'db>,
    tid: TypeId<'db>,
) -> Option<[SmolStr; 3]> {
    let db = cx.db();
    // One clause naming a generic interface twice: the declaration model keeps
    // one parameterization per supertype, so the clause's own entries are
    // compared here, each keyed by the types it resolves to.
    if let Some(item) = class_item_of(cx, tid) {
        let vars: FxHashSet<_> = item.type_params.iter().map(|p| p.name.as_str()).collect();
        let mut keyed: FxHashMap<_, (String, &TypeRef)> = FxHashMap::default();
        for sref in item.superclass.iter().chain(item.interfaces.iter()) {
            let Some(base) = vlie_resolve::resolve_supertype_ref_in(db, cx.view(), tid, sref)
            else {
                continue;
            };
            let Some(key) = resolved_type_key(cx, tid, sref, &vars) else {
                continue;
            };
            let previous = match keyed.entry(base) {
                Entry::Vacant(slot) => {
                    slot.insert((key, sref));
                    continue;
                }
                Entry::Occupied(slot) => slot.into_mut(),
            };
            let (prior, previous) = previous;
            if prior != &key {
                let print = |r: &TypeRef| match r.unannotated() {
                    TypeRef::Named { type_args, .. } => {
                        let args: Vec<String> = type_args.iter().map(type_ref_text).collect();
                        format!("<{}>", args.join(","))
                    }
                    other => type_ref_text(other),
                };
                return Some([
                    base.fqn(db).class_path.last().cloned().unwrap_or_default(),
                    SmolStr::new(print(previous)),
                    SmolStr::new(print(sref)),
                ]);
            }
        }
    }
    let own_params = vlie_hir::class_type_params(db, cx.view(), tid).len();
    let self_ty = vlie_types::Type::new(
        db,
        vlie_types::TypeKind::Applied {
            base: tid,
            args: (0..own_params)
                .map(|i| {
                    vlie_types::TypeArg::Invariant(vlie_types::Type::new(
                        db,
                        vlie_types::TypeKind::TypeParam {
                            owner: tid,
                            index: i as u16,
                        },
                        vlie_types::Nullability::NotNull,
                    ))
                })
                .collect(),
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    );
    // Printed in Java style, which drops the nullability two paths to one
    // Java type can disagree on.
    let printer = vlie_infer::TypePrinter::new(db).with_kotlin_style(false);
    let mut queue = vec![self_ty];
    let mut visited = FxHashSet::default();
    let mut by_base = FxHashMap::default();
    while let Some(current) = queue.pop() {
        if !visited.insert(current) {
            continue;
        }
        for sup in vlie_infer::parameterized_supertypes(db, cx.view(), current)
            .iter()
            .copied()
        {
            let vlie_types::TypeKind::Applied { base, args, .. } = sup.kind(db) else {
                continue;
            };
            let erroneous = args.iter().any(|a| match a {
                vlie_types::TypeArg::Invariant(t)
                | vlie_types::TypeArg::Covariant(t)
                | vlie_types::TypeArg::Contravariant(t) => {
                    matches!(t.kind(db), vlie_types::TypeKind::Error)
                }
                vlie_types::TypeArg::Star => false,
            });
            if !args.is_empty() && !erroneous {
                let previous = *by_base.entry(*base).or_insert(sup);
                if previous != sup {
                    let before = printer.display_type(previous);
                    let after = printer.display_type(sup);
                    if before != after {
                        return Some([
                            base.fqn(db).class_path.last().cloned().unwrap_or_default(),
                            SmolStr::new(before),
                            SmolStr::new(after),
                        ]);
                    }
                }
            }
            queue.push(sup);
        }
    }
    None
}

// ── J13010 InheritsUnrelatedDefaults, J13026, J13027 ───────────────────────────────────

/// J13010 — a class or interface inherits methods of one signature from
/// unrelated interfaces without overriding them, where javac reports the
/// types as incompatible (JLS 8.4.8.4, 9.4.1.3): defaults from two of them,
/// or, in an interface or abstract class, a default and an abstract method,
/// or abstract methods whose return types neither stands for the other. A
/// class's own superclass method of the signature is inherited instead, and
/// J13021 and J13022 report one supertype's methods that coincide once
/// parameterized. Conservative: skipped unless the whole supertype closure
/// resolves.
pub struct ConcreteInheritanceConflictCheck;

impl SemanticCheck for ConcreteInheritanceConflictCheck {
    fn name(&self) -> &'static str {
        "ConcreteInheritanceConflictCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::InheritsUnrelatedDefaults,
            DiagnosticKind::InheritsDefaultAndAbstract,
            DiagnosticKind::InheritsIncompatibleReturns,
            DiagnosticKind::ConcreteMethodsCollide,
            DiagnosticKind::InheritedReturnTypesCollide,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ConcreteInheritanceConflictVisitor)
    }
}

struct ConcreteInheritanceConflictVisitor;

impl SemanticVisitor for ConcreteInheritanceConflictVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::TYPE_PARAM,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            return;
        };
        let db = cx.db();
        let from = cx.file().file_id(db);
        if node.kind() == SyntaxKind::TYPE_PARAM {
            // javac reads the bounds as one class that has them all as
            // supertypes, at the type parameter.
            if let Some(bounds) = resolved_bounds(node, cx)
                && let Some(conflict) = vlie_infer::intersection_conflict(db, from, &bounds)
            {
                out.push(Diagnostic::with_args(
                    conflict.reason.kind(),
                    name_node.text_range(),
                    [SmolStr::new(conflict.name.as_str())],
                ));
            }
            return;
        }
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        if class_item_of(cx, tid).is_none() {
            return;
        }
        let header = declaration_header(node);
        for collision in vlie_infer::parameterized_collisions(db, from, tid) {
            let kind = match collision.kind {
                vlie_infer::ParameterizedCollisionKind::ConcreteMethods => {
                    DiagnosticKind::ConcreteMethodsCollide
                }
                vlie_infer::ParameterizedCollisionKind::ReturnTypes => {
                    DiagnosticKind::InheritedReturnTypesCollide
                }
            };
            let sname = collision
                .supertype
                .fqn(db)
                .class_path
                .last()
                .cloned()
                .unwrap_or_default();
            out.push(Diagnostic::with_args(
                kind,
                header,
                [SmolStr::new(collision.name.as_str()), sname],
            ));
        }
        for conflict in vlie_infer::inherited_interface_conflicts(db, from, tid) {
            out.push(Diagnostic::with_args(
                conflict.reason.kind(),
                header,
                [SmolStr::new(conflict.name.as_str())],
            ));
        }
    }
}

/// The bounds of the type parameter `param`, when it has several and each
/// resolves.
fn resolved_bounds<'db>(
    param: &SyntaxNode,
    cx: &SemanticContext<'db>,
) -> Option<Vec<vlie_types::Type<'db>>> {
    let bounds: Vec<SyntaxNode> = param
        .children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_BOUND)
        .flat_map(|bound| bound.children().collect::<Vec<_>>())
        .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        .collect();
    if bounds.len() < 2 {
        return None;
    }
    bounds.iter().map(|bound| class_type(bound, cx)).collect()
}

/// The class type `node` writes, with its type arguments: a wildcard for one
/// that is one, or isn't a class type or doesn't resolve to a class, such as
/// a type variable. `None` when its own class doesn't resolve.
fn class_type<'db>(node: &SyntaxNode, cx: &SemanticContext<'db>) -> Option<vlie_types::Type<'db>> {
    let base = cx.resolve_type_ref_at(node, &vlie_def::java_type_ref(node))?;
    let args = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        .flat_map(|list| list.children())
        .map(|arg| {
            arg.children()
                .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .and_then(|written| class_type(&written, cx))
                .map_or(vlie_types::TypeArg::Star, vlie_types::TypeArg::Invariant)
        })
        .collect();
    Some(vlie_types::Type::new(
        cx.db(),
        vlie_types::TypeKind::Applied {
            base,
            args,
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    ))
}

// ── J13009 NameClashSameErasure ──────────────────────────────────────────

/// J13009 — two methods in one class that erase to the same signature (same
/// name + same erased parameter types) but were written with different source
/// signatures (e.g. `Box<String>` vs `Box<Integer>`). Exact duplicates are a
/// redeclaration, handled elsewhere, and are not flagged here.
pub struct NameClashSameErasureCheck;

impl SemanticCheck for NameClashSameErasureCheck {
    fn name(&self) -> &'static str {
        "NameClashSameErasureCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::NameClashSameErasure]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NameClashSameErasureVisitor)
    }
}

struct NameClashSameErasureVisitor;

impl SemanticVisitor for NameClashSameErasureVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        let cst_methods: Vec<SyntaxNode> = node
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .into_iter()
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
            .collect();
        let item_methods: Vec<(u32, &vlie_def::FunctionItem)> = cls
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| match m {
                vlie_def::MemberItem::Method(f) => Some((i as u32, f)),
                _ => None,
            })
            .collect();
        if cst_methods.len() != item_methods.len() {
            return;
        }
        // Each method's name and parameter erasures with its written
        // signature. A later method with the same erasures but a *different*
        // written signature clashes.
        // Keep the first source signature until the group contains two
        // distinct ones. Then every later method differs from some prior one.
        let mut seen = FxHashMap::default();
        for (cst, (index, m)) in cst_methods.iter().zip(item_methods.iter()) {
            let Some(erasures) =
                vlie_infer::erased_parameter_names(cx.db(), cx.view(), tid, tid, *index)
            else {
                continue;
            };
            let erased = (&m.name, erasures);
            // Compared as JLS 8.4.2 compares signatures, so a parameter name
            // never makes two same-signature methods a clash: those are J05007.
            let src = super::redeclaration::written_signature(cst).unwrap_or_default();
            match seen.entry(erased) {
                Entry::Vacant(slot) => {
                    slot.insert(Some(src));
                    continue;
                }
                Entry::Occupied(mut slot) => {
                    if slot.get().as_ref() == Some(&src) {
                        continue;
                    }
                    slot.insert(None);
                }
            }
            if let Some(name_node) = cst.children().find(|c| c.kind() == SyntaxKind::NAME) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::NameClashSameErasure,
                    name_node.text_range(),
                    [SmolStr::new(m.name.as_str())],
                ));
            }
        }
    }
}

// ── J13019 DefaultOverridesObjectMember ──────────────────────────────────

/// J13019 — an interface's default method with the signature of one of
/// `Object`'s public methods, `equals(Object)`, `hashCode()` or
/// `toString()` (JLS 9.4.1.2): a class's own `Object` method always wins,
/// so the default could never run.
pub struct DefaultOverridesObjectMemberCheck;

impl SemanticCheck for DefaultOverridesObjectMemberCheck {
    fn name(&self) -> &'static str {
        "DefaultOverridesObjectMemberCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::DefaultOverridesObjectMember]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(DefaultOverridesObjectMemberVisitor)
    }
}

struct DefaultOverridesObjectMemberVisitor;

impl SemanticVisitor for DefaultOverridesObjectMemberVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        let cst_methods: Vec<SyntaxNode> = node
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .into_iter()
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
            .collect();
        let own_methods: Vec<&vlie_def::FunctionItem> = cls
            .members
            .iter()
            .filter_map(|m| match m {
                vlie_def::MemberItem::Method(f) => Some(f),
                _ => None,
            })
            .collect();
        if cst_methods.len() != own_methods.len() {
            return;
        }
        for (cst, f) in cst_methods.iter().zip(own_methods.iter()) {
            if !f.modifiers.contains(Modifiers::DEFAULT) || !f.type_params.is_empty() {
                continue;
            }
            let is_object_method = match (f.name.as_str(), f.params.as_ref()) {
                ("toString" | "hashCode", []) => true,
                ("equals", [p]) => {
                    erasure_key(cx, &p.type_ref, tid) == erasure_key(cx, &java_lang_object(), tid)
                }
                _ => false,
            };
            if is_object_method
                && let Some(name_node) = cst.children().find(|c| c.kind() == SyntaxKind::NAME)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::DefaultOverridesObjectMember,
                    name_node.text_range(),
                    [SmolStr::new(f.name.as_str())],
                ));
            }
        }
    }
}

// ── J13020 AnonymousDiamondMethodNotOverride ─────────────────────────────

/// J13020 — an anonymous class created with a diamond, `new C<>() { … }`,
/// declares a method that isn't private and overrides no method of its
/// supertype (JLS 15.9.5): the class's inferred type arguments may be
/// non-denotable, so javac lets such a class only implement what its
/// supertype declares. Match the complete erased signature after inference.
pub struct AnonymousDiamondMethodCheck;

impl SemanticCheck for AnonymousDiamondMethodCheck {
    fn name(&self) -> &'static str {
        "AnonymousDiamondMethodCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AnonymousDiamondMethodNotOverride]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AnonymousDiamondMethodVisitor)
    }
}

struct AnonymousDiamondMethodVisitor;

impl SemanticVisitor for AnonymousDiamondMethodVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY) else {
            return;
        };
        let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let diamond = type_node
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
            .last()
            .is_some_and(|args| args.children().next().is_none());
        if !diamond {
            return;
        }
        let Some(at) = anonymous_class_position(node) else {
            return;
        };
        let Some(anon) = anonymous_class_at(cx, at) else {
            return;
        };
        let db = cx.db();
        let Some(overridden) =
            vlie_infer::overridden_methods(db, cx.file().file_id(db), anon.class)
        else {
            return;
        };
        let Some(methods) = vlie_hir::local_or_anon_methods(db, anon.class) else {
            return;
        };
        let declared: Vec<_> = body
            .children()
            .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
            .collect();
        if declared.len() != methods.len() {
            return;
        }
        for (method, (index, item)) in declared.iter().zip(methods) {
            if item.visibility == vlie_def::Visibility::Private
                || item.modifiers.contains(Modifiers::STATIC)
                || !overridden.get(&index).is_some_and(Vec::is_empty)
            {
                continue;
            }
            if let Some(name) = method.children().find(|c| c.kind() == SyntaxKind::NAME) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::AnonymousDiamondMethodNotOverride,
                    name.text_range(),
                    [SmolStr::new(item.name.as_str())],
                ));
            }
        }
    }
}

// ── J14009 InterfaceExpected, J14030 NoInterfaceExpected ────────────────────────────────

/// J14009 — a class's `implements` entry that resolves to a non-interface, or a
/// class's `extends` entry (`SUPER_CLASS`) that resolves to an interface.
pub struct InterfaceRoleCheck;

impl SemanticCheck for InterfaceRoleCheck {
    fn name(&self) -> &'static str {
        "InterfaceRoleCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::InterfaceExpected,
            DiagnosticKind::NoInterfaceExpected,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InterfaceRoleVisitor)
    }
}

struct InterfaceRoleVisitor;

impl SemanticVisitor for InterfaceRoleVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::IMPLEMENTS_LIST,
            SyntaxKind::SUPER_CLASS,
            SyntaxKind::TYPE_BOUND,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::TYPE_BOUND {
            additional_bounds_are_interfaces(node, cx, out);
            return;
        }
        // An `IMPLEMENTS_LIST` only appears on a class; a `SUPER_CLASS` only on a
        // class's `extends`. (An interface's superinterfaces live in an
        // `EXTENDS_LIST`, which we do not visit here.)
        let implements = node.kind() == SyntaxKind::IMPLEMENTS_LIST;
        for ty in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        {
            let Some(name) = class_type_base_name(&ty) else {
                continue;
            };
            let Some(qualified) = class_type_qualified_ref(&ty) else {
                continue;
            };
            let Some(tid) = cx.resolve_type_ref_at(node, &qualified) else {
                continue;
            };
            let iface = is_interface(cx, tid);
            let kind = if implements && !iface {
                DiagnosticKind::InterfaceExpected
            } else if !implements && iface {
                DiagnosticKind::NoInterfaceExpected
            } else {
                continue;
            };
            out.push(Diagnostic::with_args(kind, ty.text_range(), [name]));
        }
    }
}

/// J14009 for a type variable's bound `T extends A & B & ...`: each bound
/// after the first is an interface (JLS 4.4). A bound naming a type
/// variable in scope is J09005's, and one that doesn't resolve reports
/// nothing.
fn additional_bounds_are_interfaces(
    bound: &SyntaxNode,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    for ty in bound
        .children()
        .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        .skip(1)
    {
        let Some(qualified) = class_type_qualified_ref(&ty) else {
            continue;
        };
        if let TypeRef::Named {
            qualifier, name, ..
        } = &qualified
            && qualifier.is_empty()
            && cx.names_type_variable(bound, name.as_str())
        {
            continue;
        }
        let Some(tid) = cx.resolve_type_ref_at(bound, &qualified) else {
            continue;
        };
        if is_interface(cx, tid) {
            continue;
        }
        let name = class_type_base_name(&ty).unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::InterfaceExpected,
            ty.text_range(),
            [name],
        ));
    }
}

// ── J13011 CannotInheritFromFinal, J13028 CannotInheritFromAnonymous ─────────────────────────────

/// Whether `item` is an enum that is implicitly `final`: one none of whose
/// constants has a class body, even an empty one (JLS 8.9). javac reports
/// `cant.inherit.from.final` for a class extending such an enum, beside
/// `enum.types.not.extensible`.
fn is_implicitly_final_enum(item: &ClassItem) -> bool {
    item.kind == vlie_def::ClassKind::Enum && !item.is_implicitly_sealed_enum()
}

/// J13011 — a class whose superclass (`extends`) resolves to a `final` class,
/// or to an implicitly `final` enum; or a supertype clause, `extends` or
/// `implements`, that names an anonymous class a class file declares, as
/// javac's `Attr.checkBase` reports for each base before any other check.
pub struct CannotInheritFromFinalCheck;

impl SemanticCheck for CannotInheritFromFinalCheck {
    fn name(&self) -> &'static str {
        "CannotInheritFromFinalCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::CannotInheritFromFinal,
            DiagnosticKind::CannotInheritFromAnonymous,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CannotInheritFromFinalVisitor)
    }
}

struct CannotInheritFromFinalVisitor;

impl SemanticVisitor for CannotInheritFromFinalVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::SUPER_CLASS,
            SyntaxKind::IMPLEMENTS_LIST,
            SyntaxKind::EXTENDS_LIST,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for ty in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        {
            let Some(name) = class_type_base_name(&ty) else {
                continue;
            };
            // The reference as written, qualifier included: reading only its
            // last segment turns `extends
            // com.google.protobuf.GeneratedMessage.Builder` into a bare
            // `Builder`, which the enclosing-class scope then resolves to the
            // `final class Builder` being declared — protobuf's generated
            // builders reported inheriting from themselves.
            let Some(qualified) = class_type_qualified_ref(&ty) else {
                continue;
            };
            let Some(tid) = cx.resolve_type_ref_at(node, &qualified) else {
                continue;
            };
            let kind = if cx.type_decl(tid).is_anonymous_class(cx.db()) {
                DiagnosticKind::CannotInheritFromAnonymous
            } else if node.kind() == SyntaxKind::SUPER_CLASS
                && class_item_of(cx, tid).is_some_and(|item| {
                    item.modifiers.contains(Modifiers::FINAL) || is_implicitly_final_enum(item)
                })
            {
                DiagnosticKind::CannotInheritFromFinal
            } else {
                continue;
            };
            out.push(Diagnostic::with_args(kind, ty.text_range(), [name]));
        }
    }
}

// ── J14010 EnumSemantics (explicit enum subclassing) ─────────────────────

/// J14010 — a class whose `extends` (`SUPER_CLASS`) resolves to an `enum` type.
/// Enum types are implicitly `final`, so no type may extend one
/// (`compiler.err.enum.types.not.extensible` / `enum.no.subclassing`). Other
/// enum-specific rules (`finalize`, static self-reference, constant-label
/// misuse) are not yet covered.
pub struct EnumSubclassCheck;

impl SemanticCheck for EnumSubclassCheck {
    fn name(&self) -> &'static str {
        "EnumSubclassCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::EnumSemantics]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(EnumSubclassVisitor)
    }
}

struct EnumSubclassVisitor;

impl SemanticVisitor for EnumSubclassVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SUPER_CLASS]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(ty) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let Some(name) = class_type_base_name(&ty) else {
            return;
        };
        // As written, qualifier included — see `CannotInheritFromFinalVisitor`.
        let Some(qualified) = class_type_qualified_ref(&ty) else {
            return;
        };
        let Some(tid) = cx.resolve_type_ref_at(node, &qualified) else {
            return;
        };
        if !is_enum(cx, tid) {
            return;
        }
        // An enum with a constant body is sealed (JLS 8.9). A subclass it
        // doesn't permit, or one that isn't `final`, `sealed` or
        // `non-sealed`, breaks a sealed rule, which javac reports at the
        // subclass's keyword before this one, so that error stands there
        // (J14015, J14018) and this one is not reported.
        let from = cx.file().file_id(cx.db());
        if let Some(permitted) = vlie_resolve::permitted_subtypes(cx.db(), tid, from)
            && let Some(decl) = node.parent()
            && let Some(sub) = declared_class(cx, &decl)
            && let Some(sub_item) = class_item_of(cx, sub)
        {
            let closed = sub_item.modifiers.contains(Modifiers::FINAL)
                || sub_item.modifiers.contains(Modifiers::SEALED)
                || sub_item.modifiers.contains(Modifiers::NON_SEALED);
            if !permitted.contains(&sub) || !closed {
                return;
            }
        }
        // The subclass's own name, read from the enclosing type declaration.
        let sub_name = node
            .parent()
            .and_then(|p| p.children().find(|c| c.kind() == SyntaxKind::NAME))
            .and_then(|n| last_ident(&n))
            .unwrap_or_else(|| SmolStr::new("<anonymous>"));
        // javac reports `enum.types.not.extensible` at the subclass's keyword,
        // apart from the `cant.inherit.from.final` it reports at the `extends`
        // type, so its one-Error-per-position rule keeps both.
        let mut diagnostic = Diagnostic::with_args(
            DiagnosticKind::EnumSemantics,
            ty.text_range(),
            [sub_name, name],
        );
        if let Some(keyword) = node.parent().as_ref().and_then(declaration_keyword) {
            diagnostic = diagnostic.with_reported_at(keyword.text_range().start());
        }
        out.push(diagnostic);
    }
}

/// J13016, javac's `overrides` lint, off by default: a class that isn't
/// abstract, an enum or a record, named, local or anonymous, that declares
/// `equals(Object)` while the `hashCode()` it has is still `Object`'s, as
/// javac's `Check.checkClassOverrideEqualsAndHashIfNeeded` finds the two
/// implementations along the superclass chain. A `native` `equals` counts,
/// and a superclass's `hashCode()`, abstract or not, from source or a class
/// file, counts as the class's. An anonymous class whose interface is
/// `java.util.Comparator` is exempt, and an enum constant's body is an
/// enum's. A class whose chain doesn't reach `Object` is left alone, because
/// a superclass that doesn't resolve may declare `hashCode()`.
pub struct EqualsWithoutHashCodeCheck;

impl SemanticCheck for EqualsWithoutHashCodeCheck {
    fn name(&self) -> &'static str {
        "EqualsWithoutHashCodeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::EqualsWithoutHashCode]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(EqualsWithoutHashCodeVisitor)
    }
}

struct EqualsWithoutHashCodeVisitor;

impl SemanticVisitor for EqualsWithoutHashCodeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::EqualsWithoutHashCode;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_common::counters::record_check(kind);
        if node
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .flat_map(|m| m.children_with_tokens())
            .any(|e| e.kind() == SyntaxKind::ABSTRACT_KW)
        {
            return;
        }
        let (Some(class), Some(body), Some(keyword)) = (
            declared_class(cx, node),
            node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY),
            declaration_keyword(node),
        ) else {
            return;
        };
        if equals_without_hash_code(cx, class, &body) {
            out.push(Diagnostic::new(kind, keyword.text_range()));
        }
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::EqualsWithoutHashCode;
        if !cx.check_enabled(kind) {
            return;
        }
        for anonymous in anonymous_classes(cx) {
            // Enum constant bodies belong to an enum.
            if anonymous.declaration.kind() == SyntaxKind::ENUM_CONSTANT {
                continue;
            }
            let Some(body) = anonymous
                .declaration
                .children()
                .find(|n| n.kind() == SyntaxKind::CLASS_BODY)
            else {
                continue;
            };
            let comparator = anonymous_base(cx, &body)
                .is_some_and(|base| base.is(cx.db(), WellKnownType::JavaUtilComparator));
            if !comparator && equals_without_hash_code(cx, anonymous.class, &body) {
                out.push(Diagnostic::new(kind, anonymous.at));
            }
        }
    }
}

/// The class or interface an anonymous class's creation names.
fn anonymous_base<'db>(cx: &SemanticContext<'db>, body: &SyntaxNode) -> Option<TypeId<'db>> {
    let ty = body
        .parent()?
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)?;
    cx.resolve_type_ref_at(&ty, &vlie_def::java_type_ref(&ty))
}

/// Whether `class`, whose body is `body`, declares `equals(Object)` and has
/// `Object`'s `hashCode()`: it declares none and no superclass of it below
/// `Object` does.
fn equals_without_hash_code<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    body: &SyntaxNode,
) -> bool {
    let db = cx.db();
    let methods: Vec<SyntaxNode> = body
        .children()
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
        .filter(|m| {
            !m.children()
                .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .flat_map(|l| l.children_with_tokens())
                .any(|e| e.kind() == SyntaxKind::STATIC_KW)
        })
        .collect();
    let params = |m: &SyntaxNode| -> Vec<SyntaxNode> {
        m.children()
            .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
            .map(|l| {
                l.children()
                    .filter(|p| p.kind() == SyntaxKind::PARAM)
                    .collect()
            })
            .unwrap_or_default()
    };
    let named = |m: &SyntaxNode, name: &str| {
        m.children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| last_ident(&n))
            .is_some_and(|n| n == name)
    };
    let is_object = |t: TypeId<'db>| t.is(db, WellKnownType::JavaLangObject);
    let equals = methods.iter().any(|m| {
        named(m, "equals")
            && matches!(params(m).as_slice(), [p] if p
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .filter(|_| !p.children_with_tokens().any(|e| e.kind() == SyntaxKind::ELLIPSIS))
                .and_then(|ty| cx.resolve_type_ref_at(&ty, &vlie_def::java_type_ref(&ty)))
                .is_some_and(is_object))
    });
    if !equals
        || methods
            .iter()
            .any(|m| named(m, "hashCode") && params(m).is_empty())
    {
        return false;
    }
    // The superclass chain up to `Object`, each superclass's `hashCode()`
    // standing for the class's.
    let mut current = class;
    for _ in 0..MAX_SUPERTYPE_NODES {
        let Some(superclass) = vlie_infer::direct_supertypes(db, cx.view(), current)
            .into_iter()
            .find(|&t| !is_interface(cx, t))
        else {
            return false;
        };
        if is_object(superclass) {
            return true;
        }
        if declares_hash_code(cx, superclass) {
            return false;
        }
        current = superclass;
    }
    false
}

/// Whether `class` declares an instance `hashCode()`.
fn declares_hash_code(cx: &SemanticContext<'_>, class: TypeId<'_>) -> bool {
    let db = cx.db();
    let no_params = |f: &vlie_def::FunctionItem| {
        f.name.as_str() == "hashCode"
            && f.params.is_empty()
            && !f.modifiers.contains(Modifiers::STATIC)
    };
    if let Some(methods) = vlie_hir::local_or_anon_methods(db, class) {
        return methods.iter().any(|(_, f)| no_params(f));
    }
    cx.type_decl(class)
        .members_by_name(db, &Name::new("hashCode"))
        .iter()
        .any(|m| {
            matches!(&m.kind, vlie_def::MemberDeclKind::Method { params, .. } if params.is_empty())
                && !m.modifiers.contains(Modifiers::STATIC)
        })
}
