// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Initialization & construction semantic checks (theme `EJ24`).
//!
//! Structural rules over the class body and constructor bodies — the
//! constructor prologue (statements before the explicit
//! `super()`/`this()` invocation), and the enum-constructor `super()` prohibition.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::ast::java::{
    Block, CallExpr, ExprStmt, HasArgList, HasQualifier, HasReceiver, SuperExpr,
};
use vlie_parse_queries::{AstNode, SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::common::{declared_class, is_interface, resolve_class_including_local};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

// ── shared helpers ───────────────────────────────────────────────────────

/// The member-body of a class or enum declaration (`CLASS_BODY` / `ENUM_BODY`).
pub fn class_body(decl: &SyntaxNode) -> Option<SyntaxNode> {
    decl.children()
        .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
}

/// The simple identifier of a `NAME` node.
fn name_ident(name: &SyntaxNode) -> Option<SmolStr> {
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The `BLOCK` body of a constructor.
pub fn ctor_body(ctor: &SyntaxNode) -> Option<SyntaxNode> {
    ctor.children().find(|c| c.kind() == SyntaxKind::BLOCK)
}

/// The keyword an explicit constructor invocation calls through.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Invocation {
    This,
    Super,
}

/// The keyword of the explicit constructor invocation (JLS 8.8.7.1) that the
/// `CALL_EXPR` `call` is, with which constructor it delegates to.
fn constructor_invocation(call: &SyntaxNode) -> Option<(Invocation, SyntaxToken)> {
    let keyword = CallExpr::cast(call.clone())?.constructor_invocation_keyword()?;
    let invocation = if keyword.kind() == SyntaxKind::THIS_KW {
        Invocation::This
    } else {
        Invocation::Super
    };
    Some((invocation, keyword))
}

/// The explicit constructor invocation a statement consists of, if it is one.
fn explicit_invocation(stmt: &SyntaxNode) -> Option<Invocation> {
    let call = ExprStmt::cast(stmt.clone())?.constructor_invocation()?;
    constructor_invocation(call.syntax()).map(|(invocation, _)| invocation)
}

/// The call of the explicit constructor invocation of the constructor body
/// `block`, wherever a prologue puts it.
fn explicit_constructor_call(block: &SyntaxNode) -> Option<CallExpr> {
    Block::cast(block.clone())?
        .explicit_constructor_invocation()?
        .constructor_invocation()
}

/// The statement children of a `BLOCK`.
fn block_statements(block: &SyntaxNode) -> Vec<SyntaxNode> {
    block
        .children()
        .filter(|c| is_statement(c.kind()))
        .collect()
}

fn is_statement(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BLOCK
            | SyntaxKind::EXPR_STMT
            | SyntaxKind::LOCAL_VAR_DECL
            | SyntaxKind::IF_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::FOR_STMT
            | SyntaxKind::DO_WHILE_STMT
            | SyntaxKind::SWITCH_STMT
            | SyntaxKind::RETURN_STMT
            | SyntaxKind::THROW_STMT
            | SyntaxKind::BREAK_STMT
            | SyntaxKind::CONTINUE_STMT
            | SyntaxKind::SYNCHRONIZED_STMT
            | SyntaxKind::LABELED_STMT
            | SyntaxKind::TRY_STMT
            | SyntaxKind::YIELD_STMT
            | SyntaxKind::ASSERT_STMT
            | SyntaxKind::EMPTY_STMT
    )
}

/// J24007, J24008 and J24009: an explicit constructor invocation stands only
/// as a statement of a constructor's own body, once (JLS 8.8.7, 8.8.7.1).
/// Outside a constructor it is J24007, nested in another statement of one
/// J24008, and after another invocation J24009.
pub struct ConstructorInvocationPlacementCheck;

impl SemanticCheck for ConstructorInvocationPlacementCheck {
    fn name(&self) -> &'static str {
        "ConstructorInvocationPlacementCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ConstructorCallOutsideConstructor,
            DiagnosticKind::ConstructorCallNotAllowedHere,
            DiagnosticKind::RedundantConstructorInvocation,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ConstructorInvocationPlacementVisitor)
    }
}

struct ConstructorInvocationPlacementVisitor;

impl SemanticVisitor for ConstructorInvocationPlacementVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CALL_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some((invocation, _)) = constructor_invocation(node) else {
            return;
        };
        let keyword = match invocation {
            Invocation::Super => "super",
            Invocation::This => "this",
        };
        // The whole invocation, which holds the `(` javac reports it at.
        let range = node.text_range();
        let Some(owner) = node.ancestors().skip(1).find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::CONSTRUCTOR_DECL
                    | SyntaxKind::METHOD_DECL
                    | SyntaxKind::LAMBDA_EXPR
                    | SyntaxKind::INITIALIZER_BLOCK
                    | SyntaxKind::FIELD_DECL
                    | SyntaxKind::CLASS_BODY
            )
        }) else {
            return;
        };
        let args = [SmolStr::new_inline(keyword)];
        if owner.kind() != SyntaxKind::CONSTRUCTOR_DECL {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ConstructorCallOutsideConstructor,
                range,
                args,
            ));
            return;
        }
        let Some(body) = ctor_body(&owner) else {
            return;
        };
        let stmt = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::EXPR_STMT && p.parent().as_ref() == Some(&body));
        let Some(stmt) = stmt else {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ConstructorCallNotAllowedHere,
                range,
                args,
            ));
            return;
        };
        let earlier = block_statements(&body)
            .into_iter()
            .take_while(|s| *s != stmt)
            .any(|s| explicit_invocation(&s).is_some());
        if earlier {
            out.push(Diagnostic::new(
                DiagnosticKind::RedundantConstructorInvocation,
                range,
            ));
        }
    }
}

/// The prologue statements of a constructor body, those preceding its explicit
/// `super()`/`this()` invocation, with that invocation. `None` when there is
/// no explicit invocation (the implicit `super()` runs first, so there is no
/// prologue).
fn constructor_prologue(block: &SyntaxNode) -> Option<(Vec<SyntaxNode>, CallExpr)> {
    let call = explicit_constructor_call(block)?;
    let prologue = block_statements(block)
        .into_iter()
        .take_while(|s| Some(s) != call.syntax().parent().as_ref())
        .collect();
    Some((prologue, call))
}

/// The statements of the constructor body `block` that precede its explicit
/// `super()`/`this()` invocation, with the early construction context: those
/// statements, the invocation's qualifying expression and its own arguments
/// (JLS 8.8.7.1). `None` when
/// the body has no explicit invocation.
pub fn early_construction_context(
    block: &SyntaxNode,
) -> Option<(Vec<SyntaxNode>, Vec<SyntaxNode>)> {
    let (prologue, call) = constructor_prologue(block)?;
    // A qualified superclass invocation evaluates the expression before
    // `.super(...)` in the same early context as its arguments. The argument
    // list belongs to this call, even when its qualifier is itself a call.
    let receiver = call
        .receiver()
        .and_then(|expr| {
            if let Some(super_expr) = SuperExpr::cast(expr.syntax().clone()) {
                super_expr.qualifier()
            } else {
                call.dot_token().map(|_| expr)
            }
        })
        .map(|expr| expr.syntax().clone());
    let arguments = call.arg_list().map(|list| list.syntax().clone());
    // A local class declaration is a block statement too, even though the
    // expression-statement checks over `prologue` do not inspect its body.
    let early = block
        .children()
        .take_while(|stmt| Some(stmt) != call.syntax().parent().as_ref())
        .chain(receiver)
        .chain(arguments)
        .collect();
    Some((prologue, early))
}

/// Whether `node` is the left-hand side of an assignment.
fn is_assign_target(node: &SyntaxNode) -> bool {
    let target = node
        .ancestors()
        .take_while(|ancestor| ancestor == node || ancestor.kind() == SyntaxKind::PAREN_EXPR)
        .last();
    target.is_some_and(|target| {
        target.parent().is_some_and(|p| {
            p.kind() == SyntaxKind::ASSIGN_EXPR
                && p.children().next().as_ref() == Some(&target)
                && p.children_with_tokens().any(|e| e.kind() == SyntaxKind::EQ)
        })
    })
}

// ── J24002 / J24006 — constructor prologue ───────────────────────────────

/// J24002 — an instance-field read in the constructor prologue.
pub struct ReferenceBeforeCtorCheck;

impl SemanticCheck for ReferenceBeforeCtorCheck {
    fn name(&self) -> &'static str {
        "ReferenceBeforeCtorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::ReferenceBeforeConstructorCalled,
            DiagnosticKind::ReturnBeforeConstructorInvocation,
        ]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PrologueVisitor)
    }
}

struct PrologueVisitor;

impl SemanticVisitor for PrologueVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
        ]
    }
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = class_body(node) else { return };
        let class_name = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| name_ident(&n));
        let this_tid = declared_class(cx, node);

        for ctor in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        {
            let Some(block) = ctor_body(&ctor) else {
                continue;
            };
            let Some((_, early)) = early_construction_context(&block) else {
                continue;
            };
            for part in &early {
                // `this` and `super` are unusable there, except as `this.f`
                // being assigned; `return` may not end the prologue (J24006).
                prologue_instance_uses(part, cx, this_tid, class_name.as_ref(), false, out);
            }
        }
    }
}

/// Whether the qualifier expression `qualifier` of a `THIS_EXPR` or
/// `SUPER_EXPR` selects the instance of `this_tid` currently under
/// construction rather than an enclosing class instance (JLS 15.8.4, 15.11.2,
/// 15.12.1). `Intf.super.m()` invokes a default method of a direct
/// superinterface on `this`, even when `Intf` also encloses the class.
fn qualifies_self_instance<'db>(
    node: &SyntaxNode,
    qualifier: &SyntaxNode,
    cx: &SemanticContext<'db>,
    this_tid: Option<vlie_salsa::TypeId<'db>>,
    class_name: Option<&SmolStr>,
) -> bool {
    let idents: Vec<_> = qualifier
        .descendants_with_tokens()
        .filter_map(|t| t.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .collect();
    let Some((last, prefix)) = idents.split_last() else {
        return true;
    };
    if let Some(this_tid) = this_tid {
        let written = vlie_item_tree::TypeRef::named(
            prefix
                .iter()
                .map(|t| vlie_item_tree::Name::new(t.text()))
                .collect::<Vec<_>>(),
            vlie_item_tree::Name::new(last.text()),
        );
        let Some(target) = resolve_class_including_local(cx, node, &written) else {
            return false;
        };
        if target == this_tid {
            return true;
        }
        return node.kind() == SyntaxKind::SUPER_EXPR
            && is_interface(cx, target)
            && vlie_inference_bodies::direct_supertypes(cx.db(), cx.view(), this_tid)
                .contains(&target);
    }
    class_name.is_some_and(|name| name == last.text())
}

/// Reports each use of the instance under construction, and each `return`,
/// in a prologue statement: `this` other than a field-assignment target and
/// `Outer.this`, and `super` (including `SuperInterface.super`). Nested and
/// anonymous class bodies run later and are skipped, and a `return` inside a
/// lambda ends the lambda, not the constructor.
fn prologue_instance_uses<'db>(
    node: &SyntaxNode,
    cx: &SemanticContext<'db>,
    this_tid: Option<vlie_salsa::TypeId<'db>>,
    class_name: Option<&SmolStr>,
    in_lambda: bool,
    out: &mut Vec<Diagnostic>,
) {
    use SyntaxKind::*;
    match node.kind() {
        CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL => return,
        RETURN_STMT if !in_lambda => {
            out.push(Diagnostic::new(
                DiagnosticKind::ReturnBeforeConstructorInvocation,
                node.text_range(),
            ));
        }
        THIS_EXPR | SUPER_EXPR => {
            let self_instance = node.children().next().is_none_or(|qualifier| {
                qualifies_self_instance(node, &qualifier, cx, this_tid, class_name)
            });
            let assigned_field = node.kind() == THIS_EXPR
                && node
                    .parent()
                    .is_some_and(|p| p.kind() == FIELD_ACCESS_EXPR && is_assign_target(&p));
            if self_instance && !assigned_field {
                let word = if node.kind() == THIS_EXPR {
                    "this"
                } else {
                    "super"
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ReferenceBeforeConstructorCalled,
                    node.text_range(),
                    [SmolStr::new(word)],
                ));
            }
        }
        _ => {}
    }
    for child in node.children() {
        if matches!(
            child.kind(),
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL
        ) || (child.kind() == CLASS_BODY && node.kind() == NEW_EXPR)
        {
            continue;
        }
        let in_lambda = in_lambda || child.kind() == LAMBDA_EXPR;
        prologue_instance_uses(&child, cx, this_tid, class_name, in_lambda, out);
    }
}

// ── J24005 SuperCallInEnumConstructor ────────────────────────────────────

/// J24005 — a `super(...)` call inside an enum constructor.
pub struct SuperInEnumCtorCheck;

impl SemanticCheck for SuperInEnumCtorCheck {
    fn name(&self) -> &'static str {
        "SuperInEnumCtorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SuperCallInEnumConstructor]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SuperInEnumCtorVisitor)
    }
}

struct SuperInEnumCtorVisitor;

impl SemanticVisitor for SuperInEnumCtorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::ENUM_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(body) = class_body(node) else { return };
        for ctor in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        {
            let Some(block) = ctor_body(&ctor) else {
                continue;
            };
            if let Some(call) = explicit_constructor_call(&block)
                && constructor_invocation(call.syntax()).map(|(i, _)| i) == Some(Invocation::Super)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::SuperCallInEnumConstructor,
                    call.syntax().text_range(),
                ));
            }
        }
    }
}

// ── J24014 SuperCallInObject ─────────────────────────────────────────────

/// J24014 — `super(...)` in a constructor of the class that is the
/// platform's `java.lang.Object`: javac's `Attr.visitApply` reports
/// `no.superclass` at the `super` keyword when the enclosing class is
/// `syms.objectType`. A source `java.lang.Object` is that class when the
/// compilation has no modules, below release 9, or when the file belongs to
/// `java.base`, patched into it or compiled as its source; anywhere else it
/// is a class of another module, and its `super()` calls the real `Object`.
pub struct SuperCallInObjectCheck;

impl SemanticCheck for SuperCallInObjectCheck {
    fn name(&self) -> &'static str {
        "SuperCallInObjectCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SuperCallInObject]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SuperCallInObjectVisitor)
    }
}

struct SuperCallInObjectVisitor;

impl SemanticVisitor for SuperCallInObjectVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let top_level = node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::SOURCE_FILE);
        let named_object = node
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| name_ident(&n))
            .is_some_and(|n| n == "Object");
        if !top_level || !named_object {
            return;
        }
        let Some(root) = node.ancestors().last() else {
            return;
        };
        if crate::module_graph::file_package(&root).as_deref() != Some("java.lang") {
            return;
        }
        let db = cx.db();
        let release = vlie_salsa::resolve_target_versions(db, cx.file().file_id(db)).java;
        let platform_object = release.0 < 9
            || crate::module_graph::file_module(db, cx.file()).as_deref() == Some("java.base");
        if !platform_object {
            return;
        }
        let Some(body) = class_body(node) else { return };
        for ctor in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        {
            let Some(block) = ctor_body(&ctor) else {
                continue;
            };
            if let Some(call) = explicit_constructor_call(&block)
                && let Some((Invocation::Super, keyword)) = constructor_invocation(call.syntax())
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::SuperCallInObject,
                    keyword.text_range(),
                ));
            }
        }
    }
}
