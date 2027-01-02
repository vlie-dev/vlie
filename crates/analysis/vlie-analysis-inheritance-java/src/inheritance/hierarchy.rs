// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Supertype hierarchy, cycle, repetition, role, and finality checks.

use super::cycles::{cyclic_owners_in_subgraph, member_enclosing_class};
use super::{
    class_type_base_name, class_type_qualified_ref, first_bound_is_type_variable_with_tail, is_enum,
};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::SemanticVisitor;
use vlie_analysis_semantic_context::semantic::common::MAX_SUPERTYPE_NODES;
use vlie_analysis_semantic_context::semantic::common::class_item_of;
use vlie_analysis_semantic_context::semantic::common::declaration_place;
use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_analysis_semantic_context::semantic::common::is_interface;
use vlie_analysis_semantic_context::semantic::common::last_ident;
use vlie_analysis_semantic_context::semantic::common::resolve_class_including_local;
use vlie_declaration_types::DeclKind;
use vlie_diagnostics::Diagnostic;
use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::ClassItem;
use vlie_item_tree::Modifiers;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_header;
use vlie_parse_queries::positioning::declaration_keyword;
use vlie_salsa::TypeId;
use vlie_salsa::WellKnownType;
use vlie_syntax_kind::SyntaxKind;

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
        let Some(ty) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
            .and_then(|clause| {
                clause
                    .children()
                    .find(|ty| ty.kind() == SyntaxKind::CLASS_TYPE)
            })
        else {
            return;
        };
        let Some(sid) = class_type_qualified_ref(&ty)
            .and_then(|reference| resolve_class_including_local(cx, &ty, &reference))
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
        Box::new(CyclicInheritanceVisitor::default())
    }
}

#[derive(Default)]
struct CyclicInheritanceVisitor {
    candidates: Vec<(SyntaxNode, SmolStr)>,
}

impl SemanticVisitor for CyclicInheritanceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            return;
        };
        let Some(name) = last_ident(&name_node) else {
            return;
        };
        self.candidates.push((node.clone(), name));
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let view = cx.view();
        let mut known_cyclic: FxHashMap<TypeId<'_>, bool> = FxHashMap::default();
        for (node, name) in self.candidates.drain(..) {
            let Some(start) = declared_class(cx, &node) else {
                continue;
            };
            let is_cyclic = if let Some(&cached) = known_cyclic.get(&start) {
                cached
            } else if !reaches_self_in_hierarchy(db, view, start) {
                known_cyclic.insert(start, false);
                false
            } else {
                let (ordered, same_scc) = collect_dependency_subgraph(cx, start);
                let owners = cyclic_owners_in_subgraph(db, view, &ordered);
                // Cache verdicts only for nodes in `start`'s own strongly
                // connected component: every node in `same_scc` has the exact
                // same forward dependency closure as `start`, whereas nodes in
                // downstream SCCs have smaller closures whose completion order
                // may differ.
                if ordered.len() <= MAX_SUPERTYPE_NODES {
                    for tid in same_scc {
                        known_cyclic.insert(tid, owners.contains(&tid));
                    }
                }
                owners.contains(&start)
            };
            if is_cyclic {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::CyclicInheritance,
                    declaration_header(&node),
                    [name],
                ));
            }
        }
    }
}

/// Fast node-capped precheck for whether `start` reaches itself through direct
/// supertypes and the enclosing-class dependencies of reached supertypes.
fn reaches_self_in_hierarchy<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    start: TypeId<'db>,
) -> bool {
    let mut queue = vec![start];
    let mut visited = FxHashSet::default();
    visited.insert(start);
    let mut next = 0;
    while next < queue.len() && queue.len() <= MAX_SUPERTYPE_NODES {
        let tid = queue[next];
        next += 1;
        let enclosing = (tid != start)
            .then(|| member_enclosing_class(db, view, tid))
            .flatten();
        for sid in vlie_name_resolution::direct_supertypes_in(db, view, tid)
            .iter()
            .chain(enclosing)
        {
            if sid == start {
                return true;
            }
            if visited.insert(sid) {
                queue.push(sid);
            }
        }
    }
    false
}

/// Collects the complete forward-reachable direct-supertype and
/// member-enclosing dependency subgraph from `start`, ordered deterministically
/// by compiler declaration position (`REQ-4750`), together with the set of
/// nodes in `start`'s strongly connected component (whose forward closures are
/// identical to `start`'s).
fn collect_dependency_subgraph<'db>(
    cx: &SemanticContext<'db>,
    start: TypeId<'db>,
) -> (Vec<TypeId<'db>>, FxHashSet<TypeId<'db>>) {
    let db = cx.db();
    let view = cx.view();
    let mut nodes = vec![start];
    let mut visited = FxHashSet::default();
    let mut reverse_edges: FxHashMap<TypeId<'db>, Vec<TypeId<'db>>> = FxHashMap::default();
    visited.insert(start);
    let mut next = 0;
    while next < nodes.len() && nodes.len() <= MAX_SUPERTYPE_NODES {
        let tid = nodes[next];
        next += 1;
        for sid in vlie_name_resolution::direct_supertypes_in(db, view, tid)
            .iter()
            .chain(member_enclosing_class(db, view, tid))
        {
            reverse_edges.entry(sid).or_default().push(tid);
            if visited.insert(sid) {
                nodes.push(sid);
            }
        }
    }
    let mut same_scc = FxHashSet::default();
    same_scc.insert(start);
    let mut rev_queue = vec![start];
    let mut rev_next = 0;
    while rev_next < rev_queue.len() {
        let cur = rev_queue[rev_next];
        rev_next += 1;
        if let Some(preds) = reverse_edges.get(&cur) {
            for &pred in preds {
                if same_scc.insert(pred) {
                    rev_queue.push(pred);
                }
            }
        }
    }
    nodes.sort_by_key(|&tid| match cycle_declaration_place(cx, tid) {
        Some((path, rank, offset)) => (0u8, path, rank, offset),
        None => (1u8, format!("{:?}", tid.fqn(db)), 0, 0),
    });
    (nodes, same_scc)
}

/// Source file path and declaration order for deterministic earliest-member
/// cycle reporting across both indexed and body-local declarations.
fn cycle_declaration_place(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> Option<(String, u8, u32)> {
    let db = cx.db();
    match tid.origin(db) {
        vlie_salsa::DeclOrigin::Source(_) => {
            let (path, ordinal) = declaration_place(cx, tid)?;
            Some((path, 0, ordinal))
        }
        vlie_salsa::DeclOrigin::Local { file, .. } => {
            let path = db.lookup_file(file)?.path(db).to_string();
            let (func, index) = vlie_hir_queries::declaring_body(db, tid)?;
            let base = vlie_hir_queries::body_base_offset(db, func);
            let body = vlie_hir_queries::function_body(db, func);
            let info = body.body.local_classes.get(index as usize)?;
            Some((
                path,
                1,
                u32::from(info.declaration_site.file_range(base).start()),
            ))
        }
        _ => None,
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
        &[
            SyntaxKind::IMPLEMENTS_LIST,
            SyntaxKind::EXTENDS_LIST,
            SyntaxKind::TYPE_BOUND,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::TYPE_BOUND && first_bound_is_type_variable_with_tail(node, cx)
        {
            return;
        }
        // Key each entry by the interface its name resolves to, whatever its
        // type arguments: an interface named twice is the same interface
        // (JLS 4.4, 8.1.5, 9.1.3), so `Runnable, java.lang.Runnable` and
        // `Box<A>, Box<B>` both repeat, the second also a J13002 clash. A
        // non-interface or unresolved name is handled by its own check. A
        // parameterized entry is reported at its type arguments, as javac
        // reports it.
        let mut seen = FxHashSet::default();
        for ty in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        {
            let Some(name) = class_type_base_name(&ty) else {
                continue;
            };
            let Some(tid) = class_type_qualified_ref(&ty)
                .and_then(|r| resolve_class_including_local(cx, &ty, &r))
            else {
                continue;
            };
            if !is_interface(cx, tid) {
                continue;
            }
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
            SyntaxKind::EXTENDS_LIST,
            SyntaxKind::SUPER_CLASS,
            SyntaxKind::TYPE_BOUND,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::TYPE_BOUND {
            additional_bounds_are_interfaces(node, cx, out);
            return;
        }
        // A class's implements list and an interface's extends list both
        // require interface declarations. A class's single superclass must
        // instead be a class (JLS 8.1.4, 8.1.5, 9.1.3).
        let expects_interface = node.kind() != SyntaxKind::SUPER_CLASS;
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
            let Some(tid) = resolve_class_including_local(cx, node, &qualified) else {
                continue;
            };
            let iface = is_interface(cx, tid);
            let kind = if expects_interface && !iface {
                DiagnosticKind::InterfaceExpected
            } else if !expects_interface && iface {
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
    if first_bound_is_type_variable_with_tail(bound, cx) {
        return;
    }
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
        let Some(tid) = resolve_class_including_local(cx, bound, &qualified) else {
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
    item.kind == vlie_item_tree::ClassKind::Enum && !item.is_implicitly_sealed_enum()
}

/// Whether the resolved superclass is final in the reader's view. The
/// declaration provider projects Kotlin source and reads class-file flags;
/// a local class's declaration belongs to its enclosing HIR body instead.
fn is_final_superclass(cx: &SemanticContext<'_>, tid: TypeId<'_>) -> bool {
    if let Some(item) = vlie_hir_queries::local_class_item(cx.db(), tid) {
        return item.modifiers.contains(Modifiers::FINAL)
            || item.kind == vlie_item_tree::ClassKind::Record
            || is_implicitly_final_enum(&item);
    }
    let declaration = cx.type_decl(tid);
    declaration.modifiers(cx.db()).contains(Modifiers::FINAL)
        || declaration.kind(cx.db()) == DeclKind::Record
        || class_item_of(cx, tid).is_some_and(is_implicitly_final_enum)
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
            let Some(tid) = resolve_class_including_local(cx, node, &qualified) else {
                continue;
            };
            let kind = if cx.type_decl(tid).is_anonymous_class(cx.db()) {
                DiagnosticKind::CannotInheritFromAnonymous
            } else if node.kind() == SyntaxKind::SUPER_CLASS && is_final_superclass(cx, tid) {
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
        let Some(tid) = resolve_class_including_local(cx, node, &qualified) else {
            return;
        };
        if !is_enum(cx, tid) {
            return;
        }
        // An enum with a constant body is sealed (JLS 8.9). A subclass it
        // doesn't permit, or one that isn't `final`, `sealed` or
        // `non-sealed`, breaks a sealed rule, which javac reports at the
        // subclass's keyword before this one, so that error stands there
        // (J14015, J14018, J14024) and this one is not reported.
        if vlie_hir_queries::local_class_item(cx.db(), tid)
            .is_some_and(|item| item.is_implicitly_sealed_enum())
            && vlie_analysis_declarations_java::permits_clause_parsed(cx)
        {
            return;
        }
        let from = cx.file().file_id(cx.db());
        if let Some(permitted) = vlie_name_resolution::permitted_subtypes(cx.db(), tid, from)
            && let Some(decl) = node.parent()
            && let Some(sub) = declared_class(cx, &decl)
        {
            let local = vlie_hir_queries::local_class_item(cx.db(), sub);
            if let Some(sub_item) = local.as_ref().or_else(|| class_item_of(cx, sub)) {
                let closed = sub_item.modifiers.contains(Modifiers::FINAL)
                    || sub_item.modifiers.contains(Modifiers::SEALED)
                    || sub_item.modifiers.contains(Modifiers::NON_SEALED);
                if !permitted.contains(&sub) || !closed {
                    return;
                }
            }
        }
        // The subclass's own name, read from the enclosing type declaration.
        let Some(sub_name) = node
            .parent()
            .and_then(|p| p.children().find(|c| c.kind() == SyntaxKind::NAME))
            .and_then(|n| last_ident(&n))
        else {
            return;
        };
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
