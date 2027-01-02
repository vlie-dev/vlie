// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `@Override` legality and pairwise method override/hiding rules.

use super::{method_name_range, override_annotation, with_overridden};
use rowan::TextRange;
use rustc_hash::FxHashMap;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_analysis_semantic_context::semantic::SemanticVisitor;
use vlie_analysis_semantic_context::semantic::common::class_item_of;
use vlie_analysis_semantic_context::semantic::common::java_declared_methods;
use vlie_analysis_semantic_context::semantic::common::java_declared_or_anonymous_class;
use vlie_analysis_semantic_context::semantic::common::last_ident;
use vlie_diagnostics::Diagnostic;
use vlie_diagnostics::DiagnosticKind;
use vlie_inference_bodies::ReturnSubstitution;
use vlie_item_tree::MemberItem;
use vlie_item_tree::Modifiers;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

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
/// members of the class (`vlie_inference_bodies::overridden_methods`, JLS 8.4.8.1).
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
            SyntaxKind::NEW_EXPR,
            SyntaxKind::ENUM_CONSTANT,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let components: FxHashSet<_> =
            vlie_parse_queries::ast::java::RecordDecl::cast(node.clone())
                .into_iter()
                .flat_map(|record| record.components())
                .filter_map(|component| component.children().find(|c| c.kind() == SyntaxKind::NAME))
                .filter_map(|name| last_ident(&name))
                .collect();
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
                // (JLS 9.6.4.4). Zero-parameter record component accessors are
                // diagnosed by `InvalidRecordAccessor` (`J14013`) instead.
                if method_is_static(&m) {
                    let is_record_accessor = components.contains(name.as_str())
                        && m.children()
                            .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
                            .is_some_and(|pl| {
                                !pl.children().any(|p| {
                                    p.kind() == SyntaxKind::PARAM
                                        && !p
                                            .children_with_tokens()
                                            .any(|t| t.kind() == SyntaxKind::THIS_KW)
                                })
                            });
                    if !is_record_accessor {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::StaticMethodAnnotatedOverride,
                            annotation.text_range(),
                            [name],
                        ));
                    }
                    return None;
                }
                Some((name, annotation, name_range))
            })
            .collect();
        if overriding.is_empty() {
            return;
        }
        let Some(tid) = java_declared_or_anonymous_class(cx, node) else {
            return;
        };
        let fim = cx.import_map();
        let db = cx.db();
        let Some(overridden) =
            vlie_inference_bodies::overridden_methods(db, cx.file().file_id(db), tid)
        else {
            return;
        };
        let accessor = |method: &vlie_item_tree::FunctionItem| {
            method.params.is_empty() && components.contains(method.name.as_str())
        };
        let Some(declared) = java_declared_methods(cx, tid, node) else {
            return;
        };
        let methods: FxHashMap<_, _> = declared
            .into_iter()
            .filter_map(|(index, method, syntax)| {
                let range = method_name_range(&syntax)?;
                Some((range, (index, accessor(&method))))
            })
            .collect();
        // The closure reads `Object`'s methods when the class path holds
        // it, an interface's only the public ones (JLS 9.2); without it an
        // `Object` method name is exempt.
        let object_read =
            vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").is_some();
        for (mname, annotation, name_range) in overriding {
            if !object_read && OBJECT_METHODS.contains(&mname.as_str()) {
                continue;
            }
            let Some(&(own, is_accessor)) = methods.get(&name_range) else {
                continue;
            };
            // A record's explicit accessor of a component may carry
            // `@Override` (JLS 9.6.4.4).
            // javac's `Check.isOverrider` checks both parameter subsignature
            // (JLS 8.4.2) and return-type substitutability (JLS 8.4.5): a
            // same-erasure method whose generic signature is not a
            // subsignature or whose return type can't stand for the
            // inherited one overrides nothing (JLS 8.4.8.1, 8.4.8.3).
            let own_params = vlie_inference_bodies::member_parameters(db, &fim, tid, tid, own);
            let overrides_nothing = !is_accessor
                && overridden.get(&own).is_some_and(|methods| {
                    methods.iter().all(|&method| {
                        let not_subsignature = own_params.as_ref().is_some_and(|a| {
                            vlie_inference_bodies::member_parameters(
                                db, &fim, tid, method.0, method.1,
                            )
                            .is_some_and(|b| a.subsignature(db, tid, &b) == Some(false))
                        });
                        not_subsignature
                            || vlie_inference_bodies::implementation_return_substitutable(
                                db,
                                &fim,
                                tid,
                                (tid, own),
                                method,
                            ) == Some(ReturnSubstitution::Incompatible)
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

/// Widening rank of a visibility — higher is more accessible.
fn visibility_rank(v: vlie_item_tree::Visibility) -> u8 {
    use vlie_item_tree::Visibility::*;
    match v {
        Public => 4,
        Protected => 3,
        PackagePrivate | Internal => 2,
        Private => 1,
    }
}

/// Display name of a visibility for diagnostics.
fn visibility_name(v: vlie_item_tree::Visibility) -> &'static str {
    use vlie_item_tree::Visibility::*;
    match v {
        Public => "public",
        Protected => "protected",
        PackagePrivate | Internal => "package-private",
        Private => "private",
    }
}

/// Methods declared by a type, including generated enum/record methods
/// whose diagnostics belong at the type's name. Illegal declaration kinds
/// take precedence over a check of their inherited signatures.
fn override_method_ranges<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
    declaration: &SyntaxNode,
) -> Option<FxHashMap<u32, TextRange>> {
    use vlie_analysis_declarations_java::class_kind::valid_override_declaration;
    use vlie_item_tree::ClassKind;
    let kind = match declaration.kind() {
        SyntaxKind::ENUM_DECL => ClassKind::Enum,
        SyntaxKind::RECORD_DECL => ClassKind::Record,
        _ => ClassKind::Class,
    };
    let mut ranges: FxHashMap<_, _> = java_declared_methods(cx, class, declaration)?
        .into_iter()
        .filter(|(_, method, _)| valid_override_declaration(kind, false, method))
        .filter_map(|(index, _, syntax)| Some((index, method_name_range(&syntax)?)))
        .collect();
    let local = vlie_hir_queries::local_class_item(cx.db(), class);
    if let Some(item) = local.as_ref().or_else(|| class_item_of(cx, class))
        && let Some(range) = method_name_range(declaration)
    {
        for (index, member) in item.members.iter().enumerate() {
            if let MemberItem::Method(method) = member
                && method.ast_id == item.ast_id
                && valid_override_declaration(item.kind, true, method)
            {
                ranges.insert(index as u32, range);
            }
        }
    }
    Some(ranges)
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
            SyntaxKind::NEW_EXPR,
            SyntaxKind::ENUM_CONSTANT,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let db = cx.db();
        let Some(tid) = java_declared_or_anonymous_class(cx, node) else {
            return;
        };
        let Some(ranges) = override_method_ranges(cx, tid, node) else {
            return;
        };
        let fim = cx.import_map();
        let set = vlie_inference_bodies::inherited_method_closure(db, cx.view(), tid);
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
            let Some(&range) = ranges.get(&own.index) else {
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
                    out.push(with_overridden(diagnostic, cx, sid, target.index));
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
                        [SmolStr::new(own.name.as_str())],
                    ));
                    continue;
                }
                if !erasures.is_empty() || own.is_generic || target.is_generic {
                    let Some(a) = own_parameters
                        .get_or_insert_with(|| {
                            vlie_inference_bodies::member_parameters(db, &fim, tid, tid, own.index)
                        })
                        .as_ref()
                    else {
                        continue;
                    };
                    let Some(b) =
                        vlie_inference_bodies::member_parameters(db, &fim, tid, sid, target.index)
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
                        vlie_runtime::counters::record_check(kind);
                        emit(Diagnostic::with_args(
                            kind,
                            range,
                            [SmolStr::new(own.name.as_str())],
                        ));
                    }
                }
                if target.modifiers.contains(Modifiers::FINAL) {
                    emit(Diagnostic::with_args(
                        DiagnosticKind::OverridesFinalStaticOrPrivate,
                        range,
                        [SmolStr::new(own.name.as_str())],
                    ));
                }
                match vlie_inference_bodies::implementation_return_substitutable(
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
                        vlie_runtime::counters::record_check(
                            DiagnosticKind::UncheckedOverrideReturn,
                        );
                        let mut diagnostic = Diagnostic::with_args(
                            DiagnosticKind::UncheckedOverrideReturn,
                            range,
                            [SmolStr::new(own.name.as_str())],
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
    closure: &vlie_inference_bodies::InheritedMethodClosure<'db>,
    fim: &vlie_name_resolution::FileImportMap<'db>,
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
        if vlie_inference_bodies::implementation_return_substitutable(
            db,
            fim,
            class,
            (implementation.owner, implementation.index),
            (abs.owner, abs.index),
        ) != Some(ReturnSubstitution::Unchecked)
        {
            continue;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::UncheckedOverrideReturn);
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::UncheckedOverrideReturn,
            at,
            [SmolStr::new(implementation.name.as_str())],
        )
        .with_suppression_at(at.start());
        out.push(with_overridden(diagnostic, cx, abs.owner, abs.index));
    }
}
