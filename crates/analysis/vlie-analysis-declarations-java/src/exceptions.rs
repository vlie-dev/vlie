// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exception-handling semantic checks (theme `EJ23`).
//!
//! J23004 checks catch ordering. J23010 checks interruptible close
//! methods on declarations, anonymous classes and intersections. Inference
//! owns resource variables and the other checked-exception flow rules.

use smol_str::{SmolStr, format_smolstr};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_inference_bodies::SubtypeChecker;
use vlie_item_tree::Visibility;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::semantic::common::{
    java_declared_methods, java_declared_or_anonymous_class, last_ident, resolved_java_class_type,
};

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J23004 — a later `catch` clause whose type is a subtype of (already covered
/// by) an earlier clause's type, so it can never run.
pub struct ExceptionOrderCheck;

impl SemanticCheck for ExceptionOrderCheck {
    fn name(&self) -> &'static str {
        "ExceptionOrderCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::ExceptionAlreadyCaught]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ExceptionOrderVisitor)
    }
}

struct ExceptionOrderVisitor;

/// J23010, javac's `try` lint, off by default: a type declaration or an
/// anonymous class that is a subtype of `AutoCloseable`, other than
/// `AutoCloseable` itself, whose `close()`, its own or the one it inherits,
/// declares `InterruptedException` or a supertype of it, so a
/// try-with-resources would suppress an interrupt, as javac's
/// `Attr.checkAutoCloseable` checks each class it attributes. A `throws`
/// type variable handles nothing until the class view supplies a concrete
/// type argument. A resource variable of such a type is
/// the inference walk's (`walk::checked`).
pub struct InterruptibleCloseCheck;

impl SemanticCheck for InterruptibleCloseCheck {
    fn name(&self) -> &'static str {
        "InterruptibleCloseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::TryResourceCloseMayBeInterrupted]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InterruptibleCloseVisitor)
    }
}

struct InterruptibleCloseVisitor;

impl SemanticVisitor for InterruptibleCloseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::NEW_EXPR,
            SyntaxKind::TYPE_PARAM,
            SyntaxKind::CAST_EXPR,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::TryResourceCloseMayBeInterrupted;
        if !cx.check_enabled(kind) {
            return;
        }
        if matches!(node.kind(), SyntaxKind::TYPE_PARAM | SyntaxKind::CAST_EXPR) {
            vlie_runtime::counters::record_check(kind);
            check_intersection(node, cx, out);
            return;
        }
        let Some(body) = node
            .children()
            .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
        else {
            return;
        };
        vlie_runtime::counters::record_check(kind);
        let db = cx.db();
        let (Some(closeable), Some(interrupted)) = (
            super::checked::resolve_fqn(cx, &["java", "lang"], "AutoCloseable"),
            super::checked::resolve_fqn(cx, &["java", "lang"], "InterruptedException"),
        ) else {
            return;
        };
        let Some(class) = java_declared_or_anonymous_class(cx, node) else {
            return;
        };
        let mut checker = SubtypeChecker::new(db, cx.view());
        if class == closeable || !super::checked::subtype(db, &mut checker, class, closeable) {
            return;
        }
        let (at, name) = if node.kind() == SyntaxKind::NEW_EXPR {
            let Some(ty) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
                return;
            };
            let Some((base, _)) =
                resolved_java_class_type(cx, &ty, &vlie_item_tree::java_type_ref(&ty))
            else {
                return;
            };
            let Some(brace) = body
                .children_with_tokens()
                .find(|e| e.kind() == SyntaxKind::L_BRACE)
            else {
                return;
            };
            let name = format_smolstr!(
                "anonymous {}",
                base.fqn(db)
                    .class_path
                    .last()
                    .map(|n| n.as_str())
                    .unwrap_or("class")
            );
            (brace.text_range(), name)
        } else {
            let Some(keyword) = vlie_parse_queries::positioning::declaration_keyword(node) else {
                return;
            };
            let name = node
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| last_ident(&n))
                .unwrap_or_default();
            (keyword.text_range(), name)
        };
        let methods = effective_close_methods(cx, class);
        if methods.is_empty()
            || !methods.iter().all(|method| {
                (!modern_close_lint(cx) || method.owner != closeable)
                    && handles_interrupt(cx, &mut checker, interrupted, &method.thrown, None)
            })
        {
            return;
        }
        let mut diagnostic = Diagnostic::with_args(kind, at, [name]);
        // Javac 27 reports a directly declared close at its method name.
        if modern_close_lint(cx)
            && let Some(method) = methods.iter().find(|method| method.owner == class)
            && let Some(declarations) = java_declared_methods(cx, class, node)
            && let Some((_, _, syntax)) = declarations
                .iter()
                .find(|(index, _, _)| *index == method.index)
            && let Some(name) = syntax.children().find(|c| c.kind() == SyntaxKind::NAME)
            && let Some(token) = name
                .children_with_tokens()
                .find(|e| e.kind() == SyntaxKind::IDENT)
        {
            diagnostic = diagnostic.with_reported_at(token.text_range().start());
        }
        out.push(diagnostic);
    }
}

/// J23010 for the synthetic class formed by an intersection of two or
/// more types. The effective close contracts of its bounds must all permit
/// an interrupt. A non-AutoCloseable bound declaring close is excluded.
fn check_intersection(node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    let db = cx.db();
    let (bounds, at): (Vec<SyntaxNode>, Option<rowan::TextRange>) = match node.kind() {
        SyntaxKind::TYPE_PARAM => (
            node.children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_BOUND)
                .flat_map(|b| b.children().filter(|c| c.kind() == SyntaxKind::CLASS_TYPE))
                .collect(),
            node.children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .map(|n| n.text_range()),
        ),
        _ => (
            node.children_with_tokens()
                .take_while(|e| e.kind() != SyntaxKind::R_PAREN)
                .filter_map(|e| e.into_node())
                .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .collect(),
            node.children_with_tokens()
                .find(|e| e.kind() == SyntaxKind::L_PAREN)
                .map(|e| e.text_range()),
        ),
    };
    if bounds.len() < 2 {
        return;
    }
    let (Some(at), Some(closeable), Some(interrupted)) = (
        at,
        super::checked::resolve_fqn(cx, &["java", "lang"], "AutoCloseable"),
        super::checked::resolve_fqn(cx, &["java", "lang"], "InterruptedException"),
    ) else {
        return;
    };
    let Some(types) = bounds
        .iter()
        .map(|b| resolved_java_class_type(cx, b, &vlie_item_tree::java_type_ref(b)))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let mut checker = SubtypeChecker::new(db, cx.view());
    if !types
        .iter()
        .any(|(t, _)| super::checked::subtype(db, &mut checker, *t, closeable))
    {
        return;
    }
    let with_close: Vec<_> = types
        .iter()
        .filter_map(|&(class, ty)| {
            let methods = effective_close_methods(cx, class);
            (!methods.is_empty()).then_some((class, ty, methods))
        })
        .collect();
    if with_close
        .iter()
        .any(|(t, _, _)| !super::checked::subtype(db, &mut checker, *t, closeable))
    {
        return;
    }
    // A bound that refines another bound supplies its override contract.
    let effective: Vec<_> = with_close
        .iter()
        .filter(|(class, _, _)| {
            !with_close.iter().any(|(other, _, _)| {
                other != class && super::checked::subtype(db, &mut checker, *other, *class)
            })
        })
        .collect();
    if !effective.is_empty()
        && effective.iter().all(|(_, ty, methods)| {
            methods.iter().all(|method| {
                (!modern_close_lint(cx) || method.owner != closeable)
                    && handles_interrupt(cx, &mut checker, interrupted, &method.thrown, Some(*ty))
            })
        })
    {
        let name = types
            .iter()
            .map(|(t, _)| {
                let fqn = t.fqn(db);
                let classes = fqn.class_path.join(".");
                if fqn.package.is_empty() {
                    classes
                } else {
                    format!("{}.{classes}", fqn.package)
                }
            })
            .collect::<Vec<_>>()
            .join("&");
        out.push(Diagnostic::with_args(
            DiagnosticKind::TryResourceCloseMayBeInterrupted,
            at,
            [SmolStr::new(name)],
        ));
    }
}

/// The compiler's declaration-site lint no longer warns for a close
/// inherited directly from AutoCloseable, starting with javac 27.
fn modern_close_lint(cx: &SemanticContext<'_>) -> bool {
    vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
        .java_compiler
        .0
        >= 27
}

struct CloseMethod<'db> {
    owner: TypeId<'db>,
    index: u32,
    thrown: Vec<Type<'db>>,
}

/// Read the effective parameterless instance methods as members of the
/// actual class, including generic substitutions and body-class identities.
/// Class methods take precedence over interface methods; all remaining
/// unrelated interface contracts constrain the permitted thrown types.
fn effective_close_methods<'db>(
    cx: &SemanticContext<'db>,
    class: TypeId<'db>,
) -> Vec<CloseMethod<'db>> {
    let db = cx.db();
    let closure = vlie_inference_bodies::inherited_method_closure(db, cx.view(), class);
    let candidates: Vec<_> = closure
        .methods
        .iter()
        .filter(|method| {
            method.name.as_str() == "close"
                && !method.is_static
                && method.visibility == Visibility::Public
                && method
                    .erasures
                    .as_ref()
                    .is_some_and(|params| params.is_empty())
        })
        .collect();
    let class_method = candidates
        .iter()
        .any(|method| !closure.is_interface(method.owner));
    let imports = cx.import_map();
    candidates
        .iter()
        .filter(|method| {
            (!class_method || !closure.is_interface(method.owner))
                && !candidates.iter().any(|other| {
                    other.owner != method.owner && closure.reaches(other.owner, method.owner)
                })
        })
        .map(|method| {
            let parameters = vlie_inference_bodies::member_parameters(
                db,
                &imports,
                class,
                method.owner,
                method.index,
            )?;
            let thrown = vlie_inference_bodies::member_throws(
                db,
                &imports,
                class,
                &parameters,
                method.owner,
                method.index,
            )?;
            Some(CloseMethod {
                owner: method.owner,
                index: method.index,
                thrown,
            })
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

/// Only a concrete thrown class handles the interrupted exception. In an
/// intersection the bound supplies any additional type arguments.
fn handles_interrupt<'db>(
    cx: &SemanticContext<'db>,
    checker: &mut SubtypeChecker<'db>,
    interrupted: TypeId<'db>,
    thrown: &[Type<'db>],
    bound: Option<Type<'db>>,
) -> bool {
    let db = cx.db();
    thrown.iter().any(|&ty| {
        let ty = match (ty.kind(db), bound) {
            (TypeKind::TypeParam { owner, index }, Some(bound)) => {
                match bound.kind(db) {
                    TypeKind::Applied { base, args, .. } if base == owner => {
                        match args.get(*index as usize) {
                            Some(TypeArg::Invariant(ty)) => *ty,
                            None if args.is_empty() => {
                                let Some(erased) = vlie_inference_bodies::parameter_erasure(db, cx.view(), ty) else { return false; };
                                erased
                            }
                            _ => return false,
                        }
                    }
                    _ => return false,
                }
            }
            _ => ty,
        };
        matches!(ty.kind(db), TypeKind::Applied { base, .. } if super::checked::subtype(db, checker, interrupted, *base))
    })
}

impl SemanticVisitor for ExceptionOrderVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::TRY_STMT]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut checker = SubtypeChecker::new(cx.db(), cx.view());

        // Types caught by earlier clauses, in order.
        let mut earlier: Vec<TypeId<'_>> = Vec::new();

        for clause in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CATCH_CLAUSE)
        {
            // A clause may catch several alternatives (multi-catch); each is a
            // `CLASS_TYPE`. Resolve them, checking each against earlier clauses.
            let mut this_clause: Vec<TypeId<'_>> = Vec::new();
            let alternatives: Vec<SyntaxNode> = clause
                .children()
                .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .collect();
            // javac reports a single-type clause at its `catch` and a
            // multi-catch alternative at the alternative itself.
            let single = alternatives.len() == 1;
            for ty_node in alternatives {
                let type_ref = vlie_item_tree::java_type_ref(&ty_node);
                let Some((tid, _)) = resolved_java_class_type(cx, &ty_node, &type_ref) else {
                    continue;
                };
                let dominated = earlier
                    .iter()
                    .any(|&prev| super::checked::subtype(cx.db(), &mut checker, tid, prev));
                if dominated {
                    let name = last_ident(&ty_node).unwrap_or_default();
                    let range = if single {
                        vlie_parse_queries::positioning::catch_clause_header(&clause)
                    } else {
                        ty_node.text_range()
                    };
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::ExceptionAlreadyCaught,
                        range,
                        [name],
                    ));
                }
                this_clause.push(tid);
            }
            earlier.extend(this_clause);
        }
    }
}
