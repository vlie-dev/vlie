// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The structural fallback of receiver resolution (REQ-8758): what the
//! expression before a `.` stands for when body lowering left it out.
//!
//! Java reads `this` after a `.` as a qualified `Outer.this` only after a
//! name, and `super`, `class` and `super(...)` after any expression, so an
//! incomplete `this.` or `timer.` followed on the next line by `this.x`,
//! `super.x()` or `class Local {}` parses as the qualifier of the keyword
//! the next line begins. Lowering keeps such a qualifier as text, so the
//! receiver the cursor follows has no entry in the body's source map and no
//! inferred type. The receiver is then read from the tree around it: `this`
//! and `super` from the enclosing class here, and a name or a member access
//! by [`chain`] from the names in force where it stands. A Kotlin `this`
//! inside an object expression whose body holds no complete expression yet
//! is found the same way.

mod chain;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_hir_queries::FunctionLoc;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::receiver::{Receiver, named_type};
use crate::implementation::all_supertypes;
use crate::navigation::{is_type_declaration, source_type, type_decl};

/// What `receiver`, a node absent from the body source map, stands
/// for. `core` is its range without leading trivia; `bodies` are the file's
/// function bodies. Any other expression, such as a call whose result the
/// qualifier of a `super` took, stands for nothing that can be read
/// without inference, and offers nothing.
pub(super) fn receiver_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[FunctionLoc<'db>],
    kotlin: bool,
) -> Option<Receiver<'db>> {
    match receiver.kind() {
        SyntaxKind::THIS_EXPR | SyntaxKind::KT_THIS_EXPR => {
            unlowered_this_type(db, file, receiver, core, bodies).map(Receiver::Value)
        }
        SyntaxKind::SUPER_EXPR | SyntaxKind::KT_SUPER_EXPR => {
            unlowered_super_type(db, file, receiver, core, bodies).map(Receiver::Value)
        }
        SyntaxKind::NAME_EXPR
        | SyntaxKind::KT_NAME_EXPR
        | SyntaxKind::FIELD_ACCESS_EXPR
        | SyntaxKind::KT_DOT_EXPR
        | SyntaxKind::KT_SAFE_ACCESS_EXPR => {
            chain::chain_receiver(db, file, receiver, bodies, kotlin)
        }
        _ => None,
    }
}

/// The class a Kotlin `this@Label` names, which `receiver` is when it is
/// one, before any lookup of the receiver's own type.
pub(super) fn labeled_this_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
) -> Option<TypeId<'db>> {
    if receiver.kind() != SyntaxKind::KT_THIS_EXPR {
        return None;
    }
    let label = kotlin_label(receiver)??;
    enclosing_labeled_class(db, file, receiver, &label)
}

/// The anonymous or local class `node` declares, among the classes the
/// bodies declare: a creation, an object expression, an enum constant with
/// a body, or a local class declaration. The body of such a class has no
/// lowered expression until it holds a complete one, so the class is found
/// by its declaration, not by the code inside it.
pub(super) fn declared_inner_class<'db>(
    db: &'db dyn Db,
    bodies: &[FunctionLoc<'db>],
    node: &SyntaxNode,
) -> Option<TypeId<'db>> {
    for &func in bodies {
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let declares = |site: &vlie_hir_queries::CstPtr| {
            site.file_range(body_base) == node.text_range() && site.kind() == node.kind()
        };
        let body = vlie_hir_queries::function_body(db, func);
        if let Some(index) = body
            .body
            .anonymous_classes
            .iter()
            .position(|class| class.declaration_site.as_ref().is_some_and(declares))
        {
            return Some(vlie_hir_queries::anonymous_class_type_id(
                db,
                func,
                index as u32,
            ));
        }
        if let Some(index) = body
            .body
            .local_classes
            .iter()
            .position(|class| declares(&class.declaration_site))
        {
            return vlie_hir_queries::local_class_type_id(db, &body.body, func, index as u32);
        }
    }
    None
}

/// The innermost enclosing class (or Kotlin extension receiver) named by an
/// unqualified `this` at `receiver`.
fn innermost_enclosing_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[FunctionLoc<'db>],
) -> Option<TypeId<'db>> {
    let body_holds_core = |ancestor: &SyntaxNode, body_kind: SyntaxKind| {
        ancestor
            .children()
            .any(|c| c.kind() == body_kind && c.text_range().contains_range(core))
    };
    for ancestor in receiver.ancestors().skip(1) {
        if ancestor.kind() == SyntaxKind::KT_FUN_DECL
            && let Some(recv_type) = ancestor
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE)
        {
            return named_type(db, file, &crate::navigation::name_segments(&recv_type));
        }
        let in_anonymous_body = match ancestor.kind() {
            SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT => {
                body_holds_core(&ancestor, SyntaxKind::CLASS_BODY)
            }
            SyntaxKind::KT_OBJECT_LITERAL => body_holds_core(&ancestor, SyntaxKind::KT_CLASS_BODY),
            _ => false,
        };
        if in_anonymous_body && let Some(tid) = declared_inner_class(db, bodies, &ancestor) {
            return Some(tid);
        }
        if is_type_declaration(ancestor.kind()) {
            let is_local = ancestor
                .ancestors()
                .skip(1)
                .any(|a| matches!(a.kind(), SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK));
            if is_local {
                return declared_inner_class(db, bodies, &ancestor);
            }
            return source_type(db, file, &ancestor);
        }
    }
    None
}

/// Label attached to a Kotlin `this@Label` or `super@Label` node:
/// `None` if no `@` token is present, `Some(Some(name))` if labeled, or
/// `Some(None)` if `@` has no label identifier.
fn kotlin_label(node: &SyntaxNode) -> Option<Option<SmolStr>> {
    let at_pos = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::AT)?
        .text_range()
        .end();
    let ident = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT && t.text_range().start() >= at_pos)
        .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())));
    Some(ident)
}

/// The enclosing class declaration whose simple name matches `label`.
fn enclosing_labeled_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    label: &str,
) -> Option<TypeId<'db>> {
    receiver
        .ancestors()
        .skip(1)
        .filter(|n| is_type_declaration(n.kind()))
        .find(|n| {
            crate::navigation::header_name(n)
                .is_some_and(|name| crate::navigation::names(&name, label))
        })
        .and_then(|class| source_type(db, file, &class))
}

fn unlowered_this_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[vlie_hir_queries::FunctionLoc<'db>],
) -> Option<TypeId<'db>> {
    match receiver.kind() {
        SyntaxKind::THIS_EXPR => match receiver.first_child() {
            Some(qualifier)
                if matches!(
                    qualifier.kind(),
                    SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::CLASS_TYPE
                ) =>
            {
                named_type(db, file, &crate::navigation::name_segments(&qualifier))
            }
            Some(_) => None,
            None => innermost_enclosing_class(db, file, receiver, core, bodies),
        },
        SyntaxKind::KT_THIS_EXPR => {
            if let Some(label) = kotlin_label(receiver) {
                let label = label?;
                return enclosing_labeled_class(db, file, receiver, &label);
            }
            innermost_enclosing_class(db, file, receiver, core, bodies)
        }
        _ => None,
    }
}

fn unlowered_super_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    core: TextRange,
    bodies: &[vlie_hir_queries::FunctionLoc<'db>],
) -> Option<TypeId<'db>> {
    let view = crate::navigation::view_of(db, file);
    match receiver.kind() {
        SyntaxKind::SUPER_EXPR => match receiver.first_child() {
            Some(qualifier)
                if matches!(
                    qualifier.kind(),
                    SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::CLASS_TYPE
                ) =>
            {
                let tid = named_type(db, file, &crate::navigation::name_segments(&qualifier))?;
                if matches!(
                    type_decl(db, view, tid).kind(db),
                    vlie_declaration_types::DeclKind::Interface
                        | vlie_declaration_types::DeclKind::FunInterface
                ) {
                    Some(tid)
                } else {
                    all_supertypes(db, view, tid).into_iter().next()
                }
            }
            Some(_) => None,
            None => {
                let tid = innermost_enclosing_class(db, file, receiver, core, bodies)?;
                all_supertypes(db, view, tid).into_iter().next()
            }
        },
        SyntaxKind::KT_SUPER_EXPR => {
            if let Some(explicit) = receiver
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
            {
                return named_type(db, file, &crate::navigation::name_segments(&explicit));
            }
            let tid = if let Some(label) = kotlin_label(receiver) {
                let label = label?;
                enclosing_labeled_class(db, file, receiver, &label)?
            } else {
                innermost_enclosing_class(db, file, receiver, core, bodies)?
            };
            all_supertypes(db, view, tid).into_iter().next()
        }
        _ => None,
    }
}
