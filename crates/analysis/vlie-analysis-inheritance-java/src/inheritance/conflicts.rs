// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inherited generic parameterization and default-method conflicts (`J13002`, `J13010`).

use super::first_bound_is_type_variable_with_tail;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use smol_str::format_smolstr;
use std::collections::hash_map::Entry;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::SemanticVisitor;
use vlie_analysis_semantic_context::semantic::common::class_item_of;
use vlie_analysis_semantic_context::semantic::common::declared_class;
use vlie_analysis_semantic_context::semantic::common::enclosing_java_class;
use vlie_analysis_semantic_context::semantic::common::java_declared_callables;
use vlie_analysis_semantic_context::semantic::common::java_declared_or_anonymous_class;
use vlie_analysis_semantic_context::semantic::common::last_ident;
use vlie_analysis_semantic_context::semantic::common::named_ref;
use vlie_analysis_semantic_context::semantic::common::resolve_class_including_local;
use vlie_diagnostics::Diagnostic;
use vlie_diagnostics::DiagnosticKind;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_header;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_syntax_kind::SyntaxKind;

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
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::TYPE_PARAM,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::TYPE_PARAM {
            let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
                return;
            };
            if let Some([name, previous, current]) = conflicting_bound_parameterizations(cx, node) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::InheritsGenericWithDifferentArgs,
                    name_node.text_range(),
                    [name, previous, current],
                ));
            }
            return;
        }
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        if let Some([name, previous, current]) = conflicting_parameterizations(cx, tid, Some(node))
        {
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
            qualifier_args,
            ..
        } => {
            let mut text = String::new();
            for (index, q) in qualifier.iter().enumerate() {
                text.push_str(q.as_str());
                if let Some(qargs) = qualifier_args.get(index)
                    && !qargs.is_empty()
                {
                    text.push_str(&format_type_args(qargs));
                }
                text.push('.');
            }
            text.push_str(name.as_str());
            if !type_args.is_empty() {
                let formatted = format_type_args(type_args);
                text.push_str(&formatted);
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
                vlie_item_tree::WildcardBound::Extends => "extends",
                vlie_item_tree::WildcardBound::Super => "super",
            };
            format!("? {word} {}", type_ref_text(bound))
        }
        _ => "?".to_string(),
    }
}

/// Format a non-empty or empty `<A,B>` type-argument list for J13002 messages.
fn format_type_args(type_args: &[TypeRef]) -> String {
    let args: Vec<String> = type_args.iter().map(type_ref_text).collect();
    format!("<{}>", args.join(","))
}

/// Whether `applied` is an instantiation of a generic class or of a member
/// class with an enclosing-instance type.
fn is_parameterizable_supertype<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    base: TypeId<'db>,
    has_outer: bool,
) -> bool {
    has_outer || !vlie_hir_queries::class_type_params(db, view, base).is_empty()
}

/// Separate own type-parameter scope and strictly enclosing lexical class
/// scope for attributing a Java class header or type-parameter bound (JLS 6.3).
///
/// Own type parameters are visible in the header and bounds without exposing
/// the declaring class's own member types as lexical lookup targets.
struct ClauseScope<'db> {
    own: Option<(Vec<(SmolStr, u16)>, TypeId<'db>)>,
    enclosing: Option<TypeId<'db>>,
}

impl<'db> ClauseScope<'db> {
    /// Header and type-parameter scope of class/interface/enum/record `tid`.
    fn for_type_decl(
        cx: &SemanticContext<'db>,
        tid: TypeId<'db>,
        declaration: Option<&SyntaxNode>,
    ) -> Self {
        let db = cx.db();
        let params: Vec<(SmolStr, u16)> = vlie_hir_queries::class_type_params(db, cx.view(), tid)
            .iter()
            .enumerate()
            .filter_map(|(index, param)| {
                let index = u16::try_from(index).ok().filter(|&i| i < 0x8000)?;
                Some((SmolStr::new(param.name.as_str()), index))
            })
            .collect();
        let enclosing = declaration
            .and_then(|node| enclosing_java_class(cx, node))
            .or_else(|| {
                declaration
                    .is_none()
                    .then(|| vlie_declaration_index::enclosing_class_type_id_in(db, cx.view(), tid))
                    .flatten()
            });
        Self {
            own: Some((params, tid)),
            enclosing,
        }
    }

    /// Scope of a `TYPE_PARAM` bound on a class, interface, enum, record,
    /// method, or constructor declaration.
    fn for_type_param(cx: &SemanticContext<'db>, param_node: &SyntaxNode) -> Self {
        let db = cx.db();
        let Some(param_list) = param_node.parent() else {
            return Self {
                own: None,
                enclosing: enclosing_java_class(cx, param_node),
            };
        };
        let Some(decl) = param_list.parent() else {
            return Self {
                own: None,
                enclosing: enclosing_java_class(cx, param_node),
            };
        };
        if matches!(
            decl.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
        ) && let Some(tid) = java_declared_or_anonymous_class(cx, &decl)
        {
            return Self::for_type_decl(cx, tid, Some(&decl));
        }
        let enclosing = enclosing_java_class(cx, &decl);
        let params: Vec<(SmolStr, u16)> = param_list
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
            .enumerate()
            .filter_map(|(index, tp)| {
                let index = u16::try_from(index).ok().filter(|&i| i < 0x8000)?;
                let name = tp
                    .children()
                    .find(|c| c.kind() == SyntaxKind::NAME)
                    .and_then(|n| last_ident(&n))?;
                Some((name, index))
            })
            .collect();
        if params.is_empty() {
            return Self {
                own: None,
                enclosing,
            };
        }
        let owner = enclosing
            .and_then(|enclosing_tid| {
                let body = decl.parent()?;
                let enclosing_decl = body.parent()?;
                let callables = java_declared_callables(cx, enclosing_tid, &enclosing_decl)?;
                let (member_index, _, _) = callables
                    .into_iter()
                    .find(|(_, _, syntax)| syntax == &decl)?;
                vlie_hir_queries::method_type_param_owner_in_view(
                    db,
                    cx.view(),
                    enclosing_tid,
                    member_index,
                )
            })
            .unwrap_or_else(|| {
                TypeId::new(
                    db,
                    DeclOrigin::MethodTypeParams {
                        file: cx.file().file_id(db),
                        top_level: u32::MAX,
                        nesting: Box::new([]),
                        member_index: u32::from(decl.text_range().start()),
                    },
                    FqName::new(
                        SmolStr::default(),
                        Box::from([format_smolstr!(
                            "callable@{}",
                            u32::from(decl.text_range().start())
                        )]),
                    ),
                )
            });
        Self {
            own: Some((params, owner)),
            enclosing,
        }
    }
}

/// Attribute a written supertype or bound in `scope`, preserving own type
/// parameters without leaking the declaring class's own member types into its
/// header, and preserving enclosing-instance type arguments and raw vs
/// parameterized distinctions.
fn resolve_clause_type<'db>(
    cx: &SemanticContext<'db>,
    site: Option<&SyntaxNode>,
    reference: &TypeRef,
    scope: &ClauseScope<'db>,
) -> Option<(TypeId<'db>, vlie_type_model::Type<'db>)> {
    let db = cx.db();
    let local_type = |name: &str| {
        let node = site?;
        let decl = cx.lexical_type_declaration(node, &named_ref(name))?;
        declared_class(cx, &decl)
    };
    let own_names: Vec<(&str, u16)> = scope
        .own
        .as_ref()
        .map(|(params, _)| params.iter().map(|(n, i)| (n.as_str(), *i)).collect())
        .unwrap_or_default();
    let own = scope
        .own
        .as_ref()
        .map(|(_, owner)| (own_names.as_slice(), *owner));
    let ty = vlie_inference_bodies::resolve_java_type_in_header_scope(
        db,
        &cx.import_map(),
        reference,
        own,
        scope.enclosing,
        &local_type,
    );
    let vlie_type_model::TypeKind::Applied { base, .. } = ty.kind(db) else {
        return None;
    };
    Some((*base, ty.with_nullability_stripped(db)))
}

/// Direct and transitive generic parameterization conflict across the bounds
/// of a `TYPE_PARAM` declaration (`<T extends L & R>`).
fn conflicting_bound_parameterizations(
    cx: &SemanticContext<'_>,
    param_node: &SyntaxNode,
) -> Option<[SmolStr; 3]> {
    let db = cx.db();
    let mut class_types = Vec::new();
    for bound in param_node
        .children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_BOUND)
    {
        if first_bound_is_type_variable_with_tail(&bound, cx) {
            return None;
        }
        class_types.extend(
            bound
                .children()
                .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE),
        );
    }
    if class_types.len() < 2 {
        return None;
    }
    let scope = ClauseScope::for_type_param(cx, param_node);
    if let Some(conflict) = direct_cst_clause_conflict(cx, &class_types, &scope) {
        return Some(conflict);
    }
    let mut roots = Vec::with_capacity(class_types.len());
    let mut by_base = FxHashMap::default();
    let printer = vlie_inference_bodies::TypePrinter::new(db)
        .with_kotlin_style(false)
        .with_max_depth(16);
    for ty in &class_types {
        let reference = vlie_item_tree::java_type_ref(ty);
        let Some((base, normalized)) = resolve_clause_type(cx, Some(ty), &reference, &scope) else {
            continue;
        };
        if let vlie_type_model::TypeKind::Applied { outer, .. } = normalized.kind(db)
            && is_parameterizable_supertype(db, cx.view(), base, outer.is_some())
            && !normalized.has_error(db)
        {
            let previous = *by_base.entry(base).or_insert(normalized);
            if previous != normalized {
                return Some(format_conflict_types(
                    db, base, previous, normalized, &printer,
                ));
            }
        }
        roots.push(normalized);
    }
    closure_parameterization_conflict(db, cx.view(), &roots, by_base, &printer)
}

/// Compare direct written `CLASS_TYPE` entries by their complete attributed
/// types (including enclosing-instance type arguments and raw vs parameterized
/// forms) for duplicate generic bases.
fn direct_cst_clause_conflict<'db>(
    cx: &SemanticContext<'db>,
    entries: &[SyntaxNode],
    scope: &ClauseScope<'db>,
) -> Option<[SmolStr; 3]> {
    let db = cx.db();
    let mut keyed: FxHashMap<TypeId<'db>, (vlie_type_model::Type<'db>, Vec<TypeRef>)> =
        FxHashMap::default();
    for ty in entries {
        let sref = vlie_item_tree::java_type_ref(ty);
        let TypeRef::Named { type_args, .. } = sref.unannotated() else {
            continue;
        };
        let Some((base, applied)) = resolve_clause_type(cx, Some(ty), &sref, scope) else {
            continue;
        };
        let vlie_type_model::TypeKind::Applied { outer, .. } = applied.kind(db) else {
            continue;
        };
        if !is_parameterizable_supertype(db, cx.view(), base, outer.is_some())
            || applied.has_error(db)
        {
            continue;
        }
        match keyed.entry(base) {
            Entry::Vacant(slot) => {
                slot.insert((applied, type_args.to_vec()));
            }
            Entry::Occupied(slot) => {
                let (prior, previous_args) = slot.get();
                if *prior != applied {
                    return Some([
                        base.fqn(db).class_path.last().cloned().unwrap_or_default(),
                        SmolStr::new(format_type_args(previous_args)),
                        SmolStr::new(format_type_args(type_args)),
                    ]);
                }
            }
        }
    }
    None
}

/// The base and the two printed parameterizations when `tid`'s supertype
/// closure, direct supertypes and superclass chain included, holds two
/// different parameterizations of one generic type (JLS 8.1.5). Types are
/// compared by complete attributed types, including enclosing-instance type
/// arguments and raw versus parameterized supertypes, so `Comparable<String>`
/// and `Comparable<java.lang.String>` are one parameterization while
/// `Box<Outer<String>.Inner>` and `Box<Outer<Integer>.Inner>` conflict.
pub(super) fn conflicting_parameterizations<'db>(
    cx: &SemanticContext<'db>,
    tid: TypeId<'db>,
    declaration: Option<&SyntaxNode>,
) -> Option<[SmolStr; 3]> {
    let db = cx.db();
    let scope = ClauseScope::for_type_decl(cx, tid, declaration);
    // One clause naming a generic interface twice: the supertype closure
    // deduplicates direct edges by base, so compare every direct clause entry
    // by its complete attributed type first.
    if let Some(node) = declaration {
        let entries: Vec<SyntaxNode> = node
            .children()
            .filter(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::SUPER_CLASS
                        | SyntaxKind::IMPLEMENTS_LIST
                        | SyntaxKind::EXTENDS_LIST
                )
            })
            .flat_map(|clause| clause.children())
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            .collect();
        if let Some(conflict) = direct_cst_clause_conflict(cx, &entries, &scope) {
            return Some(conflict);
        }
    } else if let Some(item) = class_item_of(cx, tid) {
        let mut keyed: FxHashMap<TypeId<'db>, (vlie_type_model::Type<'db>, &[TypeRef])> =
            FxHashMap::default();
        for sref in item.superclass.iter().chain(item.interfaces.iter()) {
            let TypeRef::Named { type_args, .. } = sref.unannotated() else {
                continue;
            };
            let Some((base, applied)) = resolve_clause_type(cx, None, sref, &scope) else {
                continue;
            };
            let vlie_type_model::TypeKind::Applied { outer, .. } = applied.kind(db) else {
                continue;
            };
            if !is_parameterizable_supertype(db, cx.view(), base, outer.is_some())
                || applied.has_error(db)
            {
                continue;
            }
            match keyed.entry(base) {
                Entry::Vacant(slot) => {
                    slot.insert((applied, type_args));
                }
                Entry::Occupied(slot) => {
                    let (prior, previous_args) = slot.get();
                    if *prior != applied {
                        return Some([
                            base.fqn(db).class_path.last().cloned().unwrap_or_default(),
                            SmolStr::new(format_type_args(previous_args)),
                            SmolStr::new(format_type_args(type_args)),
                        ]);
                    }
                }
            }
        }
    }
    let own_params = vlie_hir_queries::class_type_params(db, cx.view(), tid).len();
    let self_ty = vlie_type_model::Type::new(
        db,
        vlie_type_model::TypeKind::Applied {
            base: tid,
            args: (0..own_params)
                .map(|i| {
                    vlie_type_model::TypeArg::Invariant(vlie_type_model::Type::new(
                        db,
                        vlie_type_model::TypeKind::TypeParam {
                            owner: tid,
                            index: i as u16,
                        },
                        vlie_type_model::Nullability::NotNull,
                    ))
                })
                .collect(),
            outer: None,
        },
        vlie_type_model::Nullability::NotNull,
    );
    let printer = vlie_inference_bodies::TypePrinter::new(db)
        .with_kotlin_style(false)
        .with_max_depth(16);
    closure_parameterization_conflict(db, cx.view(), &[self_ty], FxHashMap::default(), &printer)
}

fn format_conflict_types<'db>(
    db: &'db dyn vlie_salsa::Db,
    base: TypeId<'db>,
    previous: vlie_type_model::Type<'db>,
    current: vlie_type_model::Type<'db>,
    printer: &vlie_inference_bodies::TypePrinter<'db>,
) -> [SmolStr; 3] {
    let before = printer.display_type(previous);
    let after = printer.display_type(current);
    let (before, after) = if before != after {
        (before, after)
    } else {
        let full = vlie_inference_bodies::TypePrinter::new(db)
            .with_kotlin_style(false)
            .with_short_names(false)
            .with_max_depth(16);
        (full.display_type(previous), full.display_type(current))
    };
    [
        base.fqn(db).class_path.last().cloned().unwrap_or_default(),
        SmolStr::new(before),
        SmolStr::new(after),
    ]
}

fn closure_parameterization_conflict<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    roots: &[vlie_type_model::Type<'db>],
    mut by_base: FxHashMap<TypeId<'db>, vlie_type_model::Type<'db>>,
    printer: &vlie_inference_bodies::TypePrinter<'db>,
) -> Option<[SmolStr; 3]> {
    let mut queue: Vec<_> = roots.iter().rev().copied().collect();
    let mut visited = FxHashSet::default();
    while let Some(current) = queue.pop() {
        if !visited.insert(current) {
            continue;
        }
        for sup in vlie_inference_bodies::parameterized_supertypes(db, view, current)
            .iter()
            .copied()
        {
            let normalized = sup.with_nullability_stripped(db);
            let vlie_type_model::TypeKind::Applied { base, outer, .. } = normalized.kind(db) else {
                continue;
            };
            if is_parameterizable_supertype(db, view, *base, outer.is_some())
                && !normalized.has_error(db)
            {
                let previous = *by_base.entry(*base).or_insert(normalized);
                if previous != normalized {
                    return Some(format_conflict_types(
                        db, *base, previous, normalized, printer,
                    ));
                }
            }
            queue.push(normalized);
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
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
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
                && let Some(conflict) =
                    vlie_inference_bodies::intersection_conflict(db, from, &bounds)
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
        if class_item_of(cx, tid).is_none() && vlie_hir_queries::local_class_item(db, tid).is_none()
        {
            return;
        }
        let header = declaration_header(node);
        for collision in vlie_inference_bodies::parameterized_collisions(db, from, tid) {
            let kind = match collision.kind {
                vlie_inference_bodies::ParameterizedCollisionKind::ConcreteMethods => {
                    DiagnosticKind::ConcreteMethodsCollide
                }
                vlie_inference_bodies::ParameterizedCollisionKind::ReturnTypes => {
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
        for conflict in vlie_inference_bodies::inherited_interface_conflicts(db, from, tid) {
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
) -> Option<Vec<vlie_type_model::Type<'db>>> {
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
fn class_type<'db>(
    node: &SyntaxNode,
    cx: &SemanticContext<'db>,
) -> Option<vlie_type_model::Type<'db>> {
    let base = resolve_class_including_local(cx, node, &vlie_item_tree::java_type_ref(node))?;
    let args = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        .flat_map(|list| list.children())
        .map(|arg| {
            arg.children()
                .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .and_then(|written| class_type(&written, cx))
                .map_or(
                    vlie_type_model::TypeArg::Star,
                    vlie_type_model::TypeArg::Invariant,
                )
        })
        .collect();
    Some(vlie_type_model::Type::new(
        cx.db(),
        vlie_type_model::TypeKind::Applied {
            base,
            args,
            outer: None,
        },
        vlie_type_model::Nullability::NotNull,
    ))
}
