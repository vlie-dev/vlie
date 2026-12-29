// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked-exception classification and the checked-exception semantic checks
//! (J13006 `OverrideThrowsBroaderChecked`, J23002
//! `UnreportedExceptionDefaultConstructor`). See
//! `project/specs/SPC-0650-checked-exceptions.md`.
//!
//! "Checked" is defined relative to the JDK hierarchy (JLS §11.1.1): a type is
//! checked iff it is a subtype of `java.lang.Throwable` but not of
//! `java.lang.RuntimeException` or `java.lang.Error`. The gold harness supplies
//! that hierarchy as opt-in source stubs (multi-file fixtures). When `Throwable`
//! is unresolvable the classifier returns `None` and every rule skips — a
//! missing fact never produces a false positive.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{Name, TypeRef};
use vlie_infer::SubtypeChecker;
use vlie_parser::SyntaxNode;
use vlie_parser::positioning::declaration_header;
use vlie_salsa::TypeId;
use vlie_types::{Nullability, Type, TypeKind};

use crate::semantic::common::{class_item_of, named_ref};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// Resolve a fully-qualified name (`java.lang` / `Throwable`) to a `TypeId`.
pub(crate) fn resolve_fqn<'db>(
    cx: &SemanticContext<'db>,
    package: &[&str],
    name: &str,
) -> Option<TypeId<'db>> {
    let tr = TypeRef::named(
        package.iter().map(|s| Name::new(*s)).collect::<Vec<_>>(),
        Name::new(name),
    );
    vlie_resolve::resolve_type_ref_to_id(cx.db(), &cx.import_map(), &tr)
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

fn typeref_simple_name(tr: &TypeRef) -> Option<SmolStr> {
    match tr.unannotated() {
        TypeRef::Named { name, .. } => Some(SmolStr::new(name.as_str())),
        _ => None,
    }
}

/// The `NAME` node of a `CLASS_DECL`.
fn class_name_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| c.kind() == SyntaxKind::NAME)
}

fn class_decl_name(node: &SyntaxNode) -> Option<SmolStr> {
    class_name_node(node).and_then(|n| last_ident(&n))
}

/// The class's own `TypeId`: a local class's or its member class's from
/// the body that declares it, a top-level or member class's from its
/// package and the names of the classes that nest it, and any other
/// class's resolved from its declared name.
///
/// A class's own simple name doesn't name it inside its body when the class
/// inherits a member type of that name (JLS 6.4.1, 8.5): byte-buddy's
/// `WithDelegation.Substitutable` implements `ResettableClassFileTransformer
/// .Substitutable`, so resolving `Substitutable` there found the interface,
/// and J13008 checked the interface as if it were the class.
pub(super) fn class_self_tid<'db>(
    cx: &SemanticContext<'db>,
    node: &SyntaxNode,
) -> Option<TypeId<'db>> {
    if is_local_class(node) {
        return local_class_tid(cx, node);
    }
    let name = class_decl_name(node)?;
    if is_member_or_top_level(node) {
        let db = cx.db();
        let package = vlie_def::queries::item_tree(db, cx.file())
            .package
            .as_ref()
            .map(|p| {
                p.segments()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .unwrap_or_default();
        let fqn = vlie_salsa::FqName::new(
            SmolStr::new(package),
            crate::semantic::enclosing_class_path(db, cx.file().file_id(db), node).into(),
        );
        return Some(TypeId::new(
            db,
            vlie_salsa::DeclOrigin::Source(cx.file().file_id(db)),
            fqn,
        ));
    }
    local_class_tid(cx, node).or_else(|| cx.resolve_type_ref_at(node, &named_ref(&name)))
}

/// Whether a type declaration is a top-level class or a member of one
/// through named classes alone, so its package and the names of its
/// enclosing classes are its binary name.
fn is_member_or_top_level(node: &SyntaxNode) -> bool {
    node.ancestors().skip(1).all(|a| {
        matches!(
            a.kind(),
            SyntaxKind::CLASS_BODY
                | SyntaxKind::ENUM_BODY
                | SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
                | SyntaxKind::SOURCE_FILE
        )
    })
}

/// Whether a type declaration is local: a block, not a class body, holds
/// it.
fn is_local_class(node: &SyntaxNode) -> bool {
    node.ancestors()
        .skip(1)
        .find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::BLOCK
                    | SyntaxKind::CLASS_BODY
                    | SyntaxKind::ENUM_BODY
                    | SyntaxKind::SOURCE_FILE
            )
        })
        .is_some_and(|a| a.kind() == SyntaxKind::BLOCK)
}

/// The `TypeId` of the local class or body-local member type `node`
/// declares, found in the function or field initializer that recorded it.
fn local_class_tid<'db>(cx: &SemanticContext<'db>, node: &SyntaxNode) -> Option<TypeId<'db>> {
    let db = cx.db();
    let mut bodies = cx.functions();
    for f in vlie_hir::file_field_initializers(db, cx.file()) {
        if !bodies.contains(&f) {
            bodies.push(f);
        }
    }
    bodies.iter().find_map(|&func| {
        let body = vlie_hir::function_body(db, func);
        let index = body.body.local_classes.iter().position(|info| {
            info.declaration_site
                .file_range(vlie_hir::body_base_offset(db, func))
                == node.text_range()
                && info.declaration_site.kind() == node.kind()
        })?;
        vlie_hir::local_class_type_id(db, &body.body, func, index as u32)
    })
}

fn last_ident(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
        .map(|t| SmolStr::new(t.text()))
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
            let type_ref = vlie_def::java_type_ref(&ty);
            let Some(tid) = cx.resolve_type_ref_at(&ty, &type_ref) else {
                continue;
            };
            if subtype(cx.db(), &mut checker, tid, throwable) {
                continue;
            }
            let name = typeref_simple_name(&type_ref).unwrap_or_else(|| SmolStr::new_inline("?"));
            out.push(Diagnostic::with_args(
                DiagnosticKind::TypeMismatch,
                ty.text_range(),
                [name, SmolStr::new_inline("Throwable")],
            ));
        }
    }
}

// ── J13006 OverrideThrowsBroaderChecked ──────────────────────────────────

/// J13006 — an overriding method declares a checked exception that no checked
/// `throws` of the overridden method covers (JLS §8.4.6).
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
        Box::new(OverrideThrowsVisitor)
    }
}

struct OverrideThrowsVisitor;

impl SemanticVisitor for OverrideThrowsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(this_tid) = class_self_tid(cx, node) else {
            return;
        };
        let Some(this_item) = class_item_of(cx, this_tid) else {
            return;
        };
        let db = cx.db();
        let fim = cx.import_map();
        let view = cx.view();
        // Which methods each of the class's methods overrides (JLS 8.4.8.1),
        // read once for the class and only when one declares a `throws`.
        let mut overridden = None;

        for (index, member) in this_item.members.iter().enumerate() {
            let vlie_def::MemberItem::Method(m) = member else {
                continue;
            };
            if m.throws.is_empty() {
                continue;
            }
            let overridden = overridden.get_or_insert_with(|| {
                vlie_infer::overridden_methods(cx.db(), cx.file().file_id(cx.db()), this_tid)
            });
            let Some(targets) = overridden
                .as_ref()
                .and_then(|o| o.get(&(index as u32)))
                .filter(|t| !t.is_empty())
            else {
                continue; // overrides nothing, or can't be judged
            };
            let Some(own) =
                vlie_infer::member_parameters(db, &fim, this_tid, this_tid, index as u32)
            else {
                continue;
            };
            let Some(thrown) =
                vlie_infer::member_throws(db, &fim, this_tid, &own, this_tid, index as u32)
            else {
                continue;
            };
            let allowed: Vec<_> = targets
                .iter()
                .filter_map(|&(owner, target)| {
                    vlie_infer::member_throws(db, &fim, this_tid, &own, owner, target)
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
            for (thr, ty) in m.throws.iter().zip(thrown) {
                let Some(bound) = vlie_infer::parameter_erasure(db, view, ty) else {
                    continue;
                };
                let TypeKind::Applied { base, .. } = bound.kind(db) else {
                    continue;
                };
                if is_checked_exception(cx, &mut checker, *base) != Some(true) {
                    continue;
                }
                let mut exactly = true;
                let mut erased = true;
                for clause in &allowed {
                    if clause.iter().any(|&e| checker.is_subtype(ty, e)) {
                        continue;
                    }
                    exactly = false;
                    if !clause.iter().any(|&e| {
                        vlie_infer::parameter_erasure(db, view, e)
                            .is_none_or(|erased| checker.is_subtype(ty, erased))
                    }) {
                        erased = false;
                    }
                }
                if exactly {
                    continue;
                }
                let name = typeref_simple_name(thr).unwrap_or_else(|| SmolStr::new_inline("?"));
                if erased {
                    // JLS 8.4.8.3: an unchecked override may throw what the
                    // overridden method's erased clause allows; javac warns
                    // (`override.unchecked.thrown`) at the method's name.
                    if cx.check_enabled(DiagnosticKind::UncheckedOverrideThrows)
                        && let Some(at) = method_name_range(node, m)
                    {
                        vlie_common::counters::record_check(
                            DiagnosticKind::UncheckedOverrideThrows,
                        );
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::UncheckedOverrideThrows,
                            at,
                            [SmolStr::new(m.name.as_str()), name],
                        ));
                    }
                    continue;
                }
                // javac reports the override at its name, so the range is the
                // method's header (ADR-0531).
                let range = throwing_method(node, m, thr)
                    .map(|method| declaration_header(&method))
                    .unwrap_or_else(|| declaration_header(node));
                out.push(Diagnostic::with_args(
                    DiagnosticKind::OverrideThrowsBroaderChecked,
                    range,
                    [name],
                ));
            }
        }
    }
}

/// The range of the name of method `m` inside the class `class_node`.
fn method_name_range(
    class_node: &SyntaxNode,
    m: &vlie_def::FunctionItem,
) -> Option<rowan::TextRange> {
    class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)?
        .children()
        .filter(|c| c.kind() == SyntaxKind::METHOD_DECL)
        .find(|method| method_name(method).as_deref() == Some(m.name.as_str()))?
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map(|n| n.text_range())
}

/// The declaration of method `m` in `class_node` whose `throws` clause names
/// `thr`.
fn throwing_method(
    class_node: &SyntaxNode,
    m: &vlie_def::FunctionItem,
    thr: &TypeRef,
) -> Option<SyntaxNode> {
    let want = typeref_simple_name(thr)?;
    class_node
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::METHOD_DECL)
        .filter(|method| method_name(method).as_deref() == Some(m.name.as_str()))
        .find(|method| {
            method
                .children()
                .find(|c| c.kind() == SyntaxKind::THROWS_LIST)
                .is_some_and(|list| {
                    list.children()
                        .any(|ty| last_ident(&ty).as_deref() == Some(want.as_str()))
                })
        })
}

fn method_name(method: &SyntaxNode) -> Option<SmolStr> {
    method
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| last_ident(&n))
}

#[cfg(test)]
mod tests {
    use vlie_common::Language;
    use vlie_salsa::TestDb;

    use super::*;
    use crate::semantic::semantic_diagnostics;

    /// A minimal JDK-hierarchy stub plus `Descriptor.FormException`, an
    /// interface that declares `throws FormException` via a single-type
    /// import, and an implementing class in `Descriptor`'s own package that
    /// writes the fully-qualified `Descriptor.FormException` instead (JLS
    /// §8.4.6: overriding with the exact same checked exception the
    /// supertype declares is always legal — same type, different spelling).
    const FIXTURE: &str = "\
// ===== file: java/lang/Throwable.java =====
package java.lang;
public class Throwable {}
// ===== file: java/lang/Exception.java =====
package java.lang;
public class Exception extends Throwable {}
// ===== file: java/lang/RuntimeException.java =====
package java.lang;
public class RuntimeException extends Exception {}
// ===== file: java/lang/Error.java =====
package java.lang;
public class Error extends Throwable {}
// ===== file: hudson/model/Descriptor.java =====
package hudson.model;
public class Descriptor {
    public static class FormException extends java.lang.Exception {}
}
// ===== file: hudson/model/iface/ReconfigurableDescribable.java =====
package hudson.model.iface;
import hudson.model.Descriptor.FormException;
public interface ReconfigurableDescribable {
    void reconfigure() throws FormException;
}
// ===== file: hudson/model/ViewProperty.java =====
package hudson.model;
import hudson.model.iface.ReconfigurableDescribable;
public class ViewProperty implements ReconfigurableDescribable {
    public void reconfigure() throws Descriptor.FormException {}
}
";

    #[test]
    fn overriding_with_same_checked_exception_via_fully_qualified_name_is_silent() {
        // The overridden method's `throws FormException` is written in
        // ReconfigurableDescribable's own file, where a single-type import
        // binds the bare name. ViewProperty's file has no such import (it
        // does not need one — `Descriptor` is in its own package), and
        // writes the fully-qualified `Descriptor.FormException` instead.
        // Both spell the exact same type; resolving the supertype's bare
        // `FormException` against the *subclass's* import map (instead of
        // the declaring file's own) used to fail to resolve it at all,
        // emptying `allowed` and reporting ViewProperty's own (correctly
        // resolved) throws-clause entry as an unauthorized broadened
        // checked exception — a false J13006.
        let mut db = TestDb::new();
        let files = db.load_fixture(FIXTURE, Language::Java);
        db.seal_workspace();
        let view_property = files
            .last()
            .copied()
            .expect("fixture defines ViewProperty.java last");
        let diagnostics = semantic_diagnostics(db.db(), view_property);
        assert!(
            !diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::OverrideThrowsBroaderChecked),
            "overriding with the supertype's own checked exception under a \
             fully-qualified name must not emit J13006, got: {diagnostics:?}"
        );
    }
}
