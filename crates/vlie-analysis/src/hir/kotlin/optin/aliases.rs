// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Follow explicit dispatch receivers to the declaration that supplies
//! their written type. A captured binding belongs to the enclosing body.

use rustc_hash::FxHashMap;
use vlie_def::{Item, MemberItem, TypeRef, queries::item_tree};
use vlie_hir::{BindingId, DefKind, Expr, ExprId, FunctionLoc, MemberId, Pat, Stmt};
use vlie_salsa::{Db, DeclOrigin, FileId};

use crate::hir::HirContext;

#[derive(Default)]
pub(super) struct Receivers<'db> {
    locals: FxHashMap<FunctionLoc<'db>, FxHashMap<BindingId<'db>, LocalSource<'db>>>,
    aliases: FxHashMap<(FunctionLoc<'db>, ExprId<'db>), bool>,
}

enum LocalSource<'db> {
    Parameter(usize),
    Let(vlie_hir::StmtId<'db>),
}

fn local_sources<'db>(body: &vlie_hir::Body<'db>) -> FxHashMap<BindingId<'db>, LocalSource<'db>> {
    let mut sources = FxHashMap::default();
    for (index, &pat) in body.params.iter().enumerate() {
        if let Pat::Bind { binding, .. } = &body.pats[pat] {
            sources.insert(*binding, LocalSource::Parameter(index));
        }
    }
    for (id, stmt) in body.stmts.iter() {
        if let Stmt::Let { pat, .. } = stmt
            && let Pat::Bind { binding, .. } = &body.pats[*pat]
        {
            sources.entry(*binding).or_insert(LocalSource::Let(id));
        }
    }
    sources
}

/// Follow an inferred local back to its written type. Both expression
/// and binding indices belong to a body, which can change at a capture.
pub(super) fn is_declared_as_alias<'db>(
    cx: &HirContext<'_, 'db>,
    facts: &mut Receivers<'db>,
    value: ExprId<'db>,
) -> bool {
    let db = cx.db();
    let mut key = (cx.func(), value);
    let mut path = Vec::new();
    let result = loop {
        if let Some(&answer) = facts.aliases.get(&key) {
            break answer;
        }
        // A cycle in an incomplete initializer establishes no alias.
        facts.aliases.insert(key, false);
        path.push(key);
        let (func, expr) = key;
        let (other, inferred);
        let (body, inference) = if func == cx.func() {
            (cx.body(), cx.inference())
        } else {
            other = vlie_hir::function_body(db, func);
            inferred = vlie_infer::inference(db, func);
            (&other.body, inferred.as_ref())
        };
        let resolved = inference
            .call_resolutions
            .get(expr)
            .or_else(|| inference.path_resolutions.get(expr))
            .or_else(|| inference.field_resolutions.get(expr));
        let (owner, binding) = match (&body.exprs[expr], resolved.map(|def| def.kind)) {
            (Expr::NotNullAssert(inner) | Expr::SafeCall { call: inner, .. }, _) => {
                key = (func, *inner);
                continue;
            }
            (
                _,
                Some(DefKind::Local {
                    body_owner,
                    binding,
                }),
            ) => (body_owner, binding),
            (Expr::LocalRef(binding), _) => (func, *binding),
            (
                _,
                Some(
                    DefKind::Function(member) | DefKind::Property(member) | DefKind::Field(member),
                ),
            ) => {
                let DeclOrigin::Source(file) = member.owner.origin(db) else {
                    break false;
                };
                break written_type(db, file, member).is_some_and(|ty| {
                    let enclosing = vlie_def::class_and_enclosing(db, member.owner);
                    vlie_def::type_alias_in_scope(db, file, &enclosing, ty).is_some()
                });
            }
            _ => break false,
        };
        let captured;
        let declaring = if owner == func {
            body
        } else {
            captured = vlie_hir::function_body(db, owner);
            &captured.body
        };
        let sources = facts
            .locals
            .entry(owner)
            .or_insert_with(|| local_sources(declaring));
        let declaration;
        let written = match sources.get(&binding) {
            Some(LocalSource::Parameter(index)) => {
                declaration = owner.declaration(db, item_tree(db, cx.file()));
                declaration
                    .as_ref()
                    .and_then(|f| f.params.get(*index))
                    .map(|p| &p.type_ref)
            }
            Some(LocalSource::Let(id)) => match &declaring.stmts[*id] {
                Stmt::Let {
                    type_ref: Some(ty), ..
                } => Some(ty),
                Stmt::Let {
                    initializer: Some(init),
                    ..
                } => {
                    key = (owner, *init);
                    continue;
                }
                _ => None,
            },
            None => None,
        };
        break written.is_some_and(|ty| {
            let enclosing = vlie_resolve::enclosing_type_ids(db, owner);
            vlie_def::type_alias_in_scope(db, owner.file(db), &enclosing, ty).is_some()
        });
    };
    if result {
        for visited in path {
            facts.aliases.insert(visited, true);
        }
    }
    result
}

/// The type that the declaration of `member` in the source `file` writes for
/// it: the result of a function, or the type of a property or a field.
fn written_type<'db>(db: &'db dyn Db, file: FileId, member: MemberId<'db>) -> Option<&'db TypeRef> {
    let tree = item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    match vlie_def::class_item_for_fqn(tree, member.owner.fqn_ref(db)) {
        Some(class) => match class.members.get(index)? {
            MemberItem::Method(function) => function.return_type.as_ref(),
            MemberItem::Property(property) => property.type_ref.as_ref(),
            MemberItem::Field(field) => Some(&field.type_ref),
            _ => None,
        },
        None => match tree.items.get(index)? {
            Item::Function(function) => function.return_type.as_ref(),
            Item::Property(property) => property.type_ref.as_ref(),
            _ => None,
        },
    }
}
