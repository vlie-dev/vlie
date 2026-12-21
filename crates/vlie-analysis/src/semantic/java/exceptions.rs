// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exception-handling semantic checks (theme `EJ23`).
//!
//! Only the `catch`-ordering check ([`ExceptionOrderCheck`], J23004) lives here.
//! The checked-exception-flow diagnostics of this theme
//! (`UnreportedCheckedException`, `…DefaultConstructor`, `…ImplicitClose`,
//! `ExceptionNeverThrownInTry`) require the JDK exception hierarchy to determine
//! *checkedness* (`Throwable` / `Exception` / `RuntimeException` / `Error`), which
//! the JDK-less gold harness deliberately excludes; they are tracked as reserved.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::Name;
use vlie_infer::SubtypeChecker;
use vlie_parser::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_types::{Nullability, Type, TypeKind};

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
/// type that is a type variable handles nothing here, as javac reads the
/// class's own view of the method. A resource variable of such a type is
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
            vlie_common::counters::record_check(kind);
            check_intersection(node, cx, out);
            return;
        }
        let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY) else {
            return;
        };
        vlie_common::counters::record_check(kind);
        let db = cx.db();
        let (Some(closeable), Some(interrupted)) = (
            super::checked::resolve_fqn(cx, &["java", "lang"], "AutoCloseable"),
            super::checked::resolve_fqn(cx, &["java", "lang"], "InterruptedException"),
        ) else {
            return;
        };
        // The class the declaration or the anonymous class body declares,
        // or, for an anonymous class, the type it extends, which its
        // inherited `close()` comes from; javac reports a declaration at its
        // keyword and an anonymous class at its body's `{`.
        let (start, at, name) = if node.kind() == SyntaxKind::NEW_EXPR {
            let Some(ty) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
                return;
            };
            let Some(base) = cx.resolve_type_ref_at(&ty, &vlie_def::java_type_ref(&ty)) else {
                return;
            };
            let Some(brace) = body
                .children_with_tokens()
                .find(|e| e.kind() == SyntaxKind::L_BRACE)
            else {
                return;
            };
            let name = SmolStr::new(format!(
                "anonymous {}",
                base.fqn(db)
                    .class_path
                    .last()
                    .map(|n| n.as_str())
                    .unwrap_or("class")
            ));
            (base, brace.text_range(), name)
        } else {
            let Some(this) = super::checked::class_self_tid(cx, node) else {
                return;
            };
            let Some(keyword) = vlie_parser::positioning::declaration_keyword(node) else {
                return;
            };
            let name = node
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| class_type_name(&n))
                .unwrap_or_default();
            (this, keyword.text_range(), name)
        };
        let mut checker = SubtypeChecker::new(db, cx.view());
        if !super::checked::subtype(db, &mut checker, start, closeable) {
            return;
        }
        // The `close()` the class has: its own, as the body declares it, or
        // the first one its supertypes declare, superclasses before
        // interfaces. `AutoCloseable` itself is never reported.
        let own = body.children().find(is_no_argument_close).map(|close| {
            close
                .children()
                .find(|c| c.kind() == SyntaxKind::THROWS_LIST)
                .into_iter()
                .flat_map(|list| {
                    list.children()
                        .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                })
                .filter_map(|ty| cx.resolve_type_ref_at(&ty, &vlie_def::java_type_ref(&ty)))
                .collect::<Vec<_>>()
        });
        let thrown = match own {
            Some(thrown) => thrown,
            None => {
                let from = if node.kind() == SyntaxKind::NEW_EXPR {
                    vec![start]
                } else {
                    let decl = cx.type_decl(start);
                    decl.superclass(db)
                        .into_iter()
                        .chain(decl.interfaces(db).iter().copied())
                        .collect()
                };
                match inherited_close_throws(cx, from) {
                    Some(thrown) => thrown,
                    None => return,
                }
            }
        };
        if node.kind() != SyntaxKind::NEW_EXPR && start == closeable {
            return;
        }
        if thrown
            .iter()
            .any(|t| super::checked::subtype(db, &mut checker, interrupted, *t))
        {
            out.push(Diagnostic::with_args(kind, at, [name]));
        }
    }
}

/// J23010 for an intersection of two or more types, a type parameter's
/// bounds or an intersection cast's type: javac's `Attr.checkIntersection`
/// declares a synthetic abstract class that extends or implements each
/// bound and attributes it like any class, so `checkAutoCloseable` checks
/// it, reported at the type parameter's name or at the cast's `(`. The
/// `close()` the intersection has is the most specific of its bounds':
/// the one of the bound that is a subtype of each other bound with a
/// `close()`, and none when no bound is, or a bound that isn't an
/// `AutoCloseable` has one.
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
        .map(|b| cx.resolve_type_ref_at(b, &vlie_def::java_type_ref(b)))
        .collect::<Option<Vec<TypeId<'_>>>>()
    else {
        return;
    };
    let mut checker = SubtypeChecker::new(db, cx.view());
    if !types
        .iter()
        .any(|t| super::checked::subtype(db, &mut checker, *t, closeable))
    {
        return;
    }
    let with_close: Vec<(TypeId<'_>, Vec<TypeId<'_>>)> = types
        .iter()
        .filter_map(|&t| inherited_close_throws(cx, vec![t]).map(|thrown| (t, thrown)))
        .collect();
    if with_close
        .iter()
        .any(|(t, _)| !super::checked::subtype(db, &mut checker, *t, closeable))
    {
        return;
    }
    let Some((_, thrown)) = with_close.iter().find(|(t, _)| {
        with_close
            .iter()
            .all(|(other, _)| super::checked::subtype(db, &mut checker, *t, *other))
    }) else {
        return;
    };
    if thrown
        .iter()
        .any(|t| super::checked::subtype(db, &mut checker, interrupted, *t))
    {
        let name = types
            .iter()
            .map(|t| {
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

/// Whether `member` declares a `close()` with no parameter.
fn is_no_argument_close(member: &SyntaxNode) -> bool {
    member.kind() == SyntaxKind::METHOD_DECL
        && member
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| class_type_name(&n))
            .is_some_and(|n| n == "close")
        && member
            .children()
            .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
            .is_none_or(|l| !l.children().any(|p| p.kind() == SyntaxKind::PARAM))
}

/// The types the first `close()` with no parameter that `types` or their
/// supertypes declare throws, read breadth first, a class's superclass
/// before its interfaces, each resolved in its declaring type; a type
/// variable resolves to nothing. `None` when no such method is found.
fn inherited_close_throws<'db>(
    cx: &SemanticContext<'db>,
    types: Vec<TypeId<'db>>,
) -> Option<Vec<TypeId<'db>>> {
    let db = cx.db();
    let mut queue = std::collections::VecDeque::from(types);
    let mut seen: Vec<TypeId<'db>> = Vec::new();
    while let Some(owner) = queue.pop_front() {
        if seen.contains(&owner) || seen.len() > 64 {
            continue;
        }
        seen.push(owner);
        let decl = cx.type_decl(owner);
        let members = decl.members_by_name(db, &Name::new("close"));
        let close = members.iter().find(|m| {
            matches!(&m.kind, vlie_def::MemberDeclKind::Method { params, .. } if params.is_empty())
        });
        if let Some(close) = close {
            // A source method's `throws` resolves in its declaring class; a
            // class file names each type by its qualified binary name.
            return Some(match crate::semantic::common::class_item_of(cx, owner) {
                Some(class) => match class.members.get(close.member_index as usize) {
                    Some(vlie_def::MemberItem::Method(m)) => m
                        .throws
                        .iter()
                        .filter_map(|tr| {
                            vlie_resolve::resolve_type_ref_in_class_in(db, cx.view(), owner, tr)
                        })
                        .collect(),
                    _ => return None,
                },
                None => {
                    let fim = cx.import_map();
                    decl.member_throws(db, close.member_index)?
                        .iter()
                        .filter_map(|tr| vlie_resolve::resolve_type_ref_to_id(db, &fim, tr))
                        .collect()
                }
            });
        }
        queue.extend(decl.superclass(db));
        queue.extend(decl.interfaces(db).iter().copied());
    }
    None
}

/// The simple name (last `IDENT`) of a `CLASS_TYPE` node.
fn class_type_name(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
        .map(|t| SmolStr::new(t.text()))
}

/// Whether `sub` is a subtype of `sup`, comparing bare nominal types by id.
fn is_subtype_id<'db>(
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
                let type_ref = vlie_def::java_type_ref(&ty_node);
                let Some(tid) = cx.resolve_type_ref_at(&ty_node, &type_ref) else {
                    continue;
                };
                let name = class_type_name(&ty_node).unwrap_or_default();
                let dominated = earlier
                    .iter()
                    .any(|&prev| is_subtype_id(cx.db(), &mut checker, tid, prev));
                if dominated {
                    let range = if single {
                        vlie_parser::positioning::catch_clause_header(&clause)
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
