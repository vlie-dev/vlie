// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Same-erasure method clashes, `Object`/diamond member rules, and `equals`/`hashCode`.

use super::{method_name_range, override_annotation};
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use std::collections::hash_map::Entry;
use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_analysis_semantic_context::semantic::common::is_interface;
use vlie_analysis_semantic_context::semantic::common::java_declared_methods;
use vlie_analysis_semantic_context::semantic::common::java_declared_or_anonymous_class;
use vlie_analysis_semantic_context::semantic::common::last_ident;
use vlie_analysis_semantic_context::semantic::common::resolve_class_including_local;
use vlie_analysis_semantic_context::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, anonymous_class_at, anonymous_class_position,
    anonymous_classes,
};
use vlie_diagnostics::Diagnostic;
use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::Modifiers;
use vlie_item_tree::Name;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_keyword;
use vlie_salsa::TypeId;
use vlie_salsa::WellKnownType;
use vlie_syntax_kind::SyntaxKind;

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
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::NEW_EXPR,
            SyntaxKind::ENUM_CONSTANT,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = java_declared_or_anonymous_class(cx, node) else {
            return;
        };
        let Some(methods) = java_declared_methods(cx, tid, node) else {
            return;
        };
        // A later method with the same erasures but a source signature
        // matching no earlier declaration in that erasure group clashes.
        // Exact duplicates of any earlier declaration belong to redeclaration.
        let mut seen: FxHashMap<_, Vec<(&SyntaxNode, String)>> = FxHashMap::default();
        let mut signatures =
            vlie_analysis_declarations_java::redeclaration::DeclarationSignatures::new(
                cx,
                Some(node.clone()),
            );
        for (index, m, cst) in &methods {
            match signatures.implicit_enum_conflict(cst, m.name.as_str()) {
                Some(DiagnosticKind::MethodAlreadyDefined) => continue,
                Some(DiagnosticKind::NameClashSameErasure) => {
                    if let Some(range) = method_name_range(cst) {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::NameClashSameErasure,
                            range,
                            [SmolStr::new(m.name.as_str())],
                        ));
                    }
                    continue;
                }
                _ => {}
            }
            let Some(erasures) =
                vlie_inference_bodies::erased_parameter_names(cx.db(), cx.view(), tid, tid, *index)
            else {
                continue;
            };
            let erased = (&m.name, erasures);
            let Some(src) =
                vlie_analysis_declarations_java::redeclaration::written_signature(cst, cx)
            else {
                continue;
            };
            match seen.entry(erased) {
                Entry::Vacant(slot) => {
                    slot.insert(vec![(cst, src)]);
                    continue;
                }
                Entry::Occupied(mut slot) => {
                    if slot.get().iter().any(|(prior_node, written)| {
                        signatures.matches(prior_node, written, cst, &src)
                    }) {
                        continue;
                    }
                    slot.get_mut().push((cst, src));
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
        let Some(methods) = java_declared_methods(cx, tid, node) else {
            return;
        };
        for (_, f, cst) in &methods {
            if !f.modifiers.contains(Modifiers::DEFAULT) || !f.type_params.is_empty() {
                continue;
            }
            let is_object_method = match (f.name.as_str(), f.params.as_ref()) {
                ("toString" | "hashCode", []) => true,
                ("equals", [p]) => {
                    matches!(p.type_ref.unannotated(), TypeRef::Named { .. })
                        && resolve_class_including_local(cx, cst, &p.type_ref)
                            .is_some_and(|t| t.is(cx.db(), WellKnownType::JavaLangObject))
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
        if !node.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) {
            return;
        }
        let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let diamond = type_node
            .children()
            .filter(|c| matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::TYPE_ARG_LIST))
            .last()
            .is_some_and(|last| {
                last.kind() == SyntaxKind::TYPE_ARG_LIST && last.children().next().is_none()
            });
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
            vlie_inference_bodies::overridden_methods(db, cx.file().file_id(db), anon.class)
        else {
            return;
        };
        let Some(methods) = java_declared_methods(cx, anon.class, node) else {
            return;
        };
        for (index, item, method) in &methods {
            if item.visibility == vlie_item_tree::Visibility::Private
                || item.modifiers.contains(Modifiers::STATIC)
                // An explicit @Override is checked at the annotation by
                // NotAnOverrideCheck, as javac checks it before diamond.
                || override_annotation(cx, method).is_some()
                || !overridden.get(index).is_some_and(Vec::is_empty)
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
        vlie_runtime::counters::record_check(kind);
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
    cx.resolve_type_ref_at(&ty, &vlie_item_tree::java_type_ref(&ty))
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
                    .filter(|p| {
                        p.kind() == SyntaxKind::PARAM
                            && !p
                                .children_with_tokens()
                                .any(|e| e.kind() == SyntaxKind::THIS_KW)
                    })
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
                .filter(|_| {
                    !p.children_with_tokens().any(|e| {
                        matches!(
                            e.kind(),
                            SyntaxKind::ELLIPSIS
                                | SyntaxKind::L_BRACKET
                                | SyntaxKind::DIMENSIONS
                        )
                    })
                })
                .and_then(|ty| cx.resolve_type_ref_at(&ty, &vlie_item_tree::java_type_ref(&ty)))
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
    let mut seen = FxHashSet::default();
    while seen.insert(current) {
        let Some(superclass) = vlie_inference_bodies::direct_supertypes(db, cx.view(), current)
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
    let no_params = |f: &vlie_item_tree::FunctionItem| {
        f.name.as_str() == "hashCode"
            && f.params.is_empty()
            && !f.modifiers.contains(Modifiers::STATIC)
    };
    if let Some(methods) = vlie_hir_queries::local_or_anon_methods(db, class) {
        return methods.iter().any(|(_, f)| no_params(f));
    }
    cx.type_decl(class)
        .members_by_name(db, &Name::new("hashCode"))
        .iter()
        .any(|m| {
            matches!(&m.kind, vlie_declaration_types::MemberDeclKind::Method { params, .. } if params.is_empty())
                && !m.modifiers.contains(Modifiers::STATIC)
        })
}
