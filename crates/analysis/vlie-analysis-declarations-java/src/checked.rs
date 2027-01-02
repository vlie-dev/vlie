// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked-exception classification, J08001 for catch parameters, and
//! J13006 and J13015 for overriding methods' throws clauses. See
//! `project/specs/SPC-0650-checked-exceptions.md`.
//!
//! "Checked" is defined relative to the JDK hierarchy (JLS §11.1.1): a type is
//! checked iff it is a subtype of `java.lang.Throwable` but not of
//! `java.lang.RuntimeException` or `java.lang.Error`. When `Throwable`
//! is unresolvable the classifier returns `None` and every rule skips.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::SubtypeChecker;
use vlie_item_tree::{DeclarationNodeTable, FunctionItem, MemberItem, Name, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_header;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::semantic::common::{
    class_item_of, java_declared_methods, java_declared_or_anonymous_class,
    resolved_java_class_type,
};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// Resolve a fully-qualified name (`java.lang` / `Throwable`) to a `TypeId`.
pub fn resolve_fqn<'db>(
    cx: &SemanticContext<'db>,
    package: &[&str],
    name: &str,
) -> Option<TypeId<'db>> {
    let tr = TypeRef::named(
        package.iter().map(|s| Name::new(*s)).collect::<Vec<_>>(),
        Name::new(name),
    );
    vlie_name_resolution::resolve_type_ref_to_id(cx.db(), &cx.import_map(), &tr)
}

/// Whether `tid` is a **checked** exception type, or `None` when the JDK
/// hierarchy is unavailable (⇒ skip).
pub(super) fn is_checked_exception<'db>(
    cx: &SemanticContext<'db>,
    checker: &mut SubtypeChecker<'db>,
    tid: TypeId<'db>,
) -> Option<bool> {
    let throwable = resolve_fqn(cx, &["java", "lang"], "Throwable")?;
    if !subtype(cx.db(), checker, tid, throwable) {
        return Some(false); // not an exception type at all
    }
    let unchecked = resolve_fqn(cx, &["java", "lang"], "RuntimeException")
        .is_some_and(|rt| subtype(cx.db(), checker, tid, rt))
        || resolve_fqn(cx, &["java", "lang"], "Error")
            .is_some_and(|er| subtype(cx.db(), checker, tid, er));
    Some(!unchecked)
}

/// Whether `sub` is equal to or a nominal raw subtype of `sup`.
pub(crate) fn subtype<'db>(
    db: &'db dyn vlie_salsa::Db,
    checker: &mut SubtypeChecker<'db>,
    sub: TypeId<'db>,
    sup: TypeId<'db>,
) -> bool {
    if sub == sup {
        return true;
    }
    let mk = |t: TypeId<'db>| {
        Type::new(
            db,
            TypeKind::Applied {
                base: t,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    checker.is_subtype(mk(sub), mk(sup))
}

fn typeref_simple_name(tr: &TypeRef) -> SmolStr {
    match tr.unannotated() {
        TypeRef::Named { name, .. } => SmolStr::new(name.as_str()),
        _ => SmolStr::new_inline("?"),
    }
}

// ── J08001 catch parameter type ──────────────────────────────────────────

/// J08001 for a catch parameter whose type, or an alternative of its union,
/// is no `Throwable` (JLS 14.20): javac reports it as the incompatible
/// conversion of that type to `Throwable`. A type that doesn't resolve is
/// J06007's, and an unresolvable `Throwable` skips the check.
pub struct CatchParameterTypeCheck;

impl SemanticCheck for CatchParameterTypeCheck {
    fn name(&self) -> &'static str {
        "CatchParameterTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::TypeMismatch]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CatchParameterTypeVisitor)
    }
}

struct CatchParameterTypeVisitor;

impl SemanticVisitor for CatchParameterTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CATCH_CLAUSE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(throwable) = resolve_fqn(cx, &["java", "lang"], "Throwable") else {
            return;
        };
        let mut checker = SubtypeChecker::new(cx.db(), cx.view());
        for ty in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        {
            let type_ref = vlie_item_tree::java_type_ref(&ty);
            let Some((tid, _)) = resolved_java_class_type(cx, &ty, &type_ref) else {
                continue;
            };
            if subtype(cx.db(), &mut checker, tid, throwable) {
                continue;
            }
            let name = typeref_simple_name(&type_ref);
            out.push(Diagnostic::with_args(
                DiagnosticKind::TypeMismatch,
                ty.text_range(),
                [name, SmolStr::new_inline("Throwable")],
            ));
        }
    }
}

// ── J13006 OverrideThrowsBroaderChecked ──────────────────────────────────

/// Check exact and erased coverage of checked exceptions against each
/// overridden method (JLS §8.4.8.3).
pub struct OverrideThrowsCheck;

impl SemanticCheck for OverrideThrowsCheck {
    fn name(&self) -> &'static str {
        "OverrideThrowsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::OverrideThrowsBroaderChecked,
            DiagnosticKind::UncheckedOverrideThrows,
        ]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(OverrideThrowsVisitor { declarations: None })
    }
}

struct OverrideThrowsVisitor {
    declarations: Option<DeclarationNodeTable>,
}

impl SemanticVisitor for OverrideThrowsVisitor {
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
        let Some(this_tid) = java_declared_or_anonymous_class(cx, node) else {
            return;
        };
        let methods: Vec<(u32, FunctionItem, Option<SyntaxNode>)> =
            if vlie_hir_queries::is_local_or_anonymous(cx.db(), this_tid) {
                let Some(methods) = java_declared_methods(cx, this_tid, node) else {
                    return;
                };
                methods
                    .into_iter()
                    .filter(|(_, method, _)| !method.throws.is_empty())
                    .map(|(index, method, syntax)| (index, method, Some(syntax)))
                    .collect()
            } else {
                let Some(item) = class_item_of(cx, this_tid) else {
                    return;
                };
                item.members
                    .iter()
                    .enumerate()
                    .filter_map(|(index, member)| {
                        let MemberItem::Method(method) = member else {
                            return None;
                        };
                        (!method.throws.is_empty()).then(|| (index as u32, method.clone(), None))
                    })
                    .collect()
            };
        let db = cx.db();
        let fim = cx.import_map();
        let view = cx.view();
        // Which methods each of the class's methods overrides (JLS 8.4.8.1),
        // read once for the class and only when one declares a `throws`.
        let mut overridden = None;

        for (index, m, syntax) in methods {
            let overridden = overridden.get_or_insert_with(|| {
                vlie_inference_bodies::overridden_methods(
                    cx.db(),
                    cx.file().file_id(cx.db()),
                    this_tid,
                )
            });
            let Some(targets) = overridden
                .as_ref()
                .and_then(|o| o.get(&index))
                .filter(|t| !t.is_empty())
            else {
                continue; // overrides nothing, or can't be judged
            };
            let Some(own) =
                vlie_inference_bodies::member_parameters(db, &fim, this_tid, this_tid, index)
            else {
                continue;
            };
            let Some(thrown) =
                vlie_inference_bodies::member_throws(db, &fim, this_tid, &own, this_tid, index)
            else {
                continue;
            };
            let allowed: Vec<_> = targets
                .iter()
                .filter_map(|&(owner, target)| {
                    vlie_inference_bodies::member_throws(db, &fim, this_tid, &own, owner, target)
                })
                .collect();
            let mut rigid =
                rustc_hash::FxHashSet::from_iter([this_tid].into_iter().chain(own.method_owner));
            for ty in allowed.iter().flatten() {
                if let TypeKind::TypeParam { owner, .. } = ty.kind(db) {
                    rigid.insert(*owner);
                }
            }
            let mut checker = SubtypeChecker::with_rigid(db, view, rigid);
            let checked: Vec<_> = m
                .throws
                .iter()
                .zip(thrown)
                .filter(|&(_, ty)| {
                    let Some(bound) = vlie_inference_bodies::parameter_erasure(db, view, ty) else {
                        return false;
                    };
                    matches!(bound.kind(db), TypeKind::Applied { base, .. }
                    if is_checked_exception(cx, &mut checker, *base) == Some(true))
                })
                .collect();
            // Each overridden method has its own contract. javac reports
            // the last uncovered type once per contract, with an error if
            // any checked exception also fails the erased contract.
            for clause in &allowed {
                let mut uncovered = None;
                let mut erased = true;
                for &(thr, ty) in &checked {
                    if clause.iter().any(|&e| checker.is_subtype(ty, e)) {
                        continue;
                    }
                    uncovered = Some(thr);
                    erased = erased
                        && clause.iter().any(|&e| {
                            vlie_inference_bodies::parameter_erasure(db, view, e)
                                .is_none_or(|bound| checker.is_subtype(ty, bound))
                        });
                }
                let Some(thr) = uncovered else {
                    continue;
                };
                if erased && !cx.check_enabled(DiagnosticKind::UncheckedOverrideThrows) {
                    continue;
                }
                // An earlier overload or a nested class can share both the
                // name and the throws clause. Resolve the member by its ID.
                let Some(method) = syntax.as_ref().or_else(|| {
                    self.declarations
                        .get_or_insert_with(|| {
                            DeclarationNodeTable::new(&cx.cst_root(), cx.language())
                        })
                        .get(m.ast_id)
                }) else {
                    continue;
                };
                let name = typeref_simple_name(thr);
                if erased {
                    // JLS 8.4.8.3: an unchecked override may throw what the
                    // overridden method's erased clause allows; javac warns
                    // (`override.unchecked.thrown`) at the method's name.
                    if let Some(at) = method.children().find(|c| c.kind() == SyntaxKind::NAME) {
                        vlie_runtime::counters::record_check(
                            DiagnosticKind::UncheckedOverrideThrows,
                        );
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::UncheckedOverrideThrows,
                            at.text_range(),
                            [SmolStr::new(m.name.as_str()), name],
                        ));
                    }
                    continue;
                }
                out.push(Diagnostic::with_args(
                    DiagnosticKind::OverrideThrowsBroaderChecked,
                    declaration_header(method),
                    [name],
                ));
            }
        }
    }
}
