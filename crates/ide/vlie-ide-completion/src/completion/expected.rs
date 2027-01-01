// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolve expected and offered types before rendering completion details.

use std::cell::RefCell;

use rowan::{NodeOrToken, TextRange, TextSize};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefKind, FunctionLoc, MemberId};
use vlie_item_tree::{MemberItem, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use super::cursor::CursorSyntax;
use super::items::{field_type, source_member};
use super::{CompletionItem, Site};
use crate::access::Access;
use crate::expression_types::inferred_member_type;
use crate::navigation::{NavTarget, type_decl};
use crate::symbol::SymbolId;

fn resolve<'db>(
    access: &Access<'db>,
    owner: Option<TypeId<'db>>,
    written: &TypeRef,
) -> Option<Type<'db>> {
    let db = access.db;
    let file = match owner.map(|o| o.origin(db)) {
        Some(DeclOrigin::Source(id)) => db.lookup_file(id)?,
        _ => access.file,
    };
    let imports = vlie_name_resolution::file_import_map(db, file);
    let ty = vlie_inference_bodies::resolve_type_ref_with_owner(db, &imports, written, owner);
    (!ty.has_error(db)).then_some(ty)
}

fn class_type<'db>(db: &'db dyn Db, base: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

pub(super) fn type_match<'db>(
    access: &Access<'db>,
    offered: Option<Type<'db>>,
    expected: Option<Type<'db>>,
) -> i32 {
    let (Some(source), Some(target)) = (offered, expected) else {
        return 0;
    };
    let db = access.db;
    if source.has_error(db)
        || target.has_error(db)
        || source.has_infer_var(db)
        || target.has_infer_var(db)
    {
        return 0;
    }
    let mut checker = vlie_inference_bodies::SubtypeChecker::new(db, access.view);
    let compatible = if access.file.language(db) == Language::Java {
        checker.is_assignable(source, target)
    } else {
        checker.is_subtype(source, target)
    };
    if compatible { 100 } else { 0 }
}

pub(super) fn type_name_match<'db>(
    access: &Access<'db>,
    item: &CompletionItem,
    expected: Type<'db>,
    expected_symbol: Option<&SymbolId>,
) -> i32 {
    let Some(symbol) = &item.symbol else { return 0 };
    let db = access.db;
    let TypeKind::Applied { .. } = expected.kind(db) else {
        return 0;
    };
    // Keep broad classpath lists lazy. A type's persistent identity includes
    // the archive, so equal simple names never imply a match.
    if symbol.archive.is_some() {
        return if expected_symbol == Some(symbol) {
            100
        } else {
            0
        };
    }
    let Some(DefKind::Type(id)) = symbol.resolve(db) else {
        return 0;
    };
    type_match(access, Some(class_type(db, id)), Some(expected))
}

/// The members gathered where a type is expected whose declaration writes
/// none, by the location and the label of the item. Inferring one reads its
/// body, so the ranking asks only of the items the list can hold.
#[derive(Default)]
pub(super) struct Untyped<'db>(RefCell<FxHashMap<(NavTarget, SmolStr), MemberId<'db>>>);

impl<'db> Untyped<'db> {
    fn insert(&self, item: &CompletionItem, member: MemberId<'db>) {
        if let Some(target) = item.target.clone() {
            let key = (target, item.label.clone());
            self.0.borrow_mut().insert(key, member);
        }
    }

    fn get(&self, item: &CompletionItem) -> Option<MemberId<'db>> {
        let members = self.0.borrow();
        if members.is_empty() {
            return None;
        }
        let key = (item.target.clone()?, item.label.clone());
        members.get(&key).copied()
    }
}

/// Add to `item`, the member `member` of `site`'s class view, the points it
/// gains where a type is expected. A member that writes no type waits for
/// [`score_untyped`].
pub(super) fn score_member<'db>(
    site: &Site<'db>,
    item: &mut CompletionItem,
    member: MemberId<'db>,
) {
    if site.expected.is_none() {
        return;
    }
    let (db, view) = (site.access.db, site.access.view);
    if let Some(declared) = source_member(db, view, member) {
        return score_declared(site, item, member, &declared);
    }
    let decl = type_decl(db, view, member.owner);
    let offered = match decl.member(db, member.index).map(|m| m.kind) {
        Some(MemberDeclKind::EnumConstant) => Some(class_type(db, member.owner)),
        _ => decl
            .member_type_ref(db, member.index)
            .and_then(|ty| resolve(&site.access, Some(member.owner), &ty)),
    };
    item.score += type_match(&site.access, offered, site.expected);
}

/// [`score_member`] for a member of source, which `declared` declares.
pub(super) fn score_declared<'db>(
    site: &Site<'db>,
    item: &mut CompletionItem,
    member: MemberId<'db>,
    declared: &MemberItem,
) {
    if site.expected.is_none() {
        return;
    }
    let written = match declared {
        // A block with no type before it gives no value.
        MemberItem::Method(f) if f.return_type.is_none() && !f.has_expression_body => return,
        MemberItem::Method(f) => f.return_type.as_ref(),
        // Java sees a field of the property, whose type isn't known.
        MemberItem::Field(f) => Some(&f.type_ref).filter(|ty| !matches!(ty, TypeRef::Error)),
        MemberItem::Property(p) => p.type_ref.as_ref(),
        MemberItem::EnumConstant(_) => {
            let offered = class_type(site.access.db, member.owner);
            item.score += type_match(&site.access, Some(offered), site.expected);
            return;
        }
        _ => return,
    };
    let Some(written) = written else {
        site.untyped.insert(item, member);
        return;
    };
    let offered = resolve(&site.access, Some(member.owner), written);
    item.score += type_match(&site.access, offered, site.expected);
}

/// Add to `item` the points of [`score_member`] that the type inference
/// gives its member brings, where the declaration writes none.
pub(super) fn score_untyped(site: &Site<'_>, item: &mut CompletionItem) {
    if let Some(member) = site.untyped.get(item) {
        let offered = inferred_member_type(site.access.db, site.access.view, member);
        item.score += type_match(&site.access, offered, site.expected);
    }
}

pub(super) fn expected_type<'db>(
    access: &Access<'db>,
    root: &SyntaxNode,
    at: TextSize,
) -> Option<Type<'db>> {
    expected_from_cursor(access, &CursorSyntax::original(root, at), at)
}

pub(super) fn expected_from_cursor<'db>(
    access: &Access<'db>,
    cursor: &CursorSyntax,
    at: TextSize,
) -> Option<Type<'db>> {
    use SyntaxKind::*;
    let db = access.db;
    let token = cursor.before.as_ref()?;
    // Kotlin has a class of its own for each.
    let kotlin_class = |name: &str| {
        access
            .file
            .language(db)
            .is_kotlin()
            .then(|| vlie_declaration_index::kotlin_builtin_type_id_in_view(db, access.view, name))
            .flatten()
            .map(|base| class_type(db, base))
    };
    let boolean = || {
        kotlin_class("Boolean").or_else(|| Some(Type::new_primitive(db, PrimitiveType::Boolean)))
    };
    if matches!(token.text(), "!" | "&&" | "||") {
        return boolean();
    }
    for node in cursor.anchor()?.parent_ancestors() {
        match node.kind() {
            THROW_STMT | KT_JUMP_EXPR if has_token(&node, &["throw"]) => {
                return kotlin_class("Throwable").or_else(|| {
                    let from = access.file.file_id(db);
                    vlie_declaration_index::resolve_type_id_from(db, from, "java.lang", "Throwable")
                        .map(|base| class_type(db, base))
                });
            }
            IF_STMT | WHILE_STMT | DO_WHILE_STMT | KT_IF_EXPR | KT_WHILE_STMT
            | KT_DO_WHILE_STMT
                if in_parentheses(&node, at) =>
            {
                return boolean();
            }
            BINARY_EXPR | KT_BINARY_EXPR if has_token(&node, &["&&", "||"]) => {
                return boolean();
            }
            // The operands of a comparison have a type of their own.
            BINARY_EXPR | KT_BINARY_EXPR if has_token(&node, COMPARISONS) => return None,
            ASSIGN_EXPR | KT_ASSIGNMENT_STMT => {
                let target = node.first_child()?.text_range();
                if at < target.end() {
                    return None;
                }
                return expression_type(access, cursor.written_range(target)?);
            }
            RETURN_STMT | KT_JUMP_EXPR => {
                let function = node.ancestors().find(|n| {
                    matches!(
                        n.kind(),
                        METHOD_DECL
                            | LAMBDA_EXPR
                            | KT_FUN_DECL
                            | KT_ANONYMOUS_FUN_EXPR
                            | KT_GETTER
                            | KT_SETTER
                    )
                })?;
                return matches!(function.kind(), METHOD_DECL | KT_FUN_DECL)
                    .then(|| declared_type(access, &function))
                    .flatten();
            }
            LOCAL_VAR_DECL | FIELD_DECL | KT_PROPERTY_DECL => return declared_type(access, &node),
            ARG_LIST | KT_VALUE_ARG_LIST => return argument_type(access, cursor, &node, at),
            // An index, a lambda and the parts of a statement don't take the
            // type of what is around them. A branch of a Kotlin `if` does.
            ARRAY_ACCESS_EXPR | KT_INDEX_EXPR | LAMBDA_EXPR | KT_LAMBDA_EXPR | IF_STMT
            | WHILE_STMT | DO_WHILE_STMT | KT_WHILE_STMT | KT_DO_WHILE_STMT | BLOCK | KT_BLOCK
            | CLASS_BODY => return None,
            _ => {}
        }
    }
    None
}

/// The operators that compare two values of a type the result doesn't tell.
const COMPARISONS: &[&str] = &["==", "!=", "===", "!==", "<", ">", "<=", ">="];

/// Whether `node` itself has a token of one of `texts`.
fn has_token(node: &SyntaxNode, texts: &[&str]) -> bool {
    node.children_with_tokens()
        .filter_map(|t| t.into_token())
        .any(|t| texts.contains(&t.text()))
}

/// Whether `at` is between the parentheses of the statement `node`, which
/// hold its condition.
fn in_parentheses(node: &SyntaxNode, at: TextSize) -> bool {
    let token = |text: &str| {
        node.children_with_tokens()
            .filter_map(|t| t.into_token())
            .find(|t| t.text() == text)
            .map(|t| t.text_range())
    };
    token("(").is_some_and(|open| open.end() <= at)
        && token(")").is_none_or(|close| at <= close.start())
}

fn declared_type<'db>(access: &Access<'db>, node: &SyntaxNode) -> Option<Type<'db>> {
    let ty = node.children().find_map(|child| {
        let written = if access.file.language(access.db) == Language::Java {
            vlie_item_tree::java_type_ref(&child)
        } else {
            vlie_item_tree::kotlin_type_ref(&child)
        };
        (!matches!(written, TypeRef::Error)).then_some(written)
    })?;
    resolve(access, access.classes.first().copied(), &ty)
}

fn expression_type<'db>(access: &Access<'db>, range: TextRange) -> Option<Type<'db>> {
    let db = access.db;
    for func in bodies_around(access, range) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let Some((_, &id)) = body
            .source_map
            .expr_sources()
            .find(|(ptr, _)| ptr.file_range(body_base) == range)
        else {
            continue;
        };
        let inference = vlie_inference_bodies::inference(db, func);
        // Kotlin inference visits the value of an assignment without reading
        // its target. Resolve that path in the write's own lexical scope.
        if let vlie_hir_queries::Expr::Path(path) = &body.body.exprs[id] {
            use vlie_name_resolution::{PathResolution, ResolvedName};
            let scope = body
                .scopes
                .expr_scopes
                .get(&id)
                .copied()
                .unwrap_or(body.scopes.root);
            let imports = vlie_name_resolution::file_import_map(db, access.file);
            // A bare target names a variable, never a function of its name.
            let found = match path.segments.as_ref() {
                [name] if imports.language.is_kotlin() => {
                    PathResolution::Resolved(vlie_name_resolution::resolve_kotlin_variable_in_body(
                        db,
                        &imports,
                        func,
                        &body,
                        scope,
                        name,
                        &vlie_inference_bodies::InferredFacts,
                    ))
                }
                _ => vlie_name_resolution::resolve_path(
                    db,
                    &imports,
                    func,
                    &body,
                    scope,
                    path,
                    &vlie_inference_bodies::InferredFacts,
                ),
            };
            if let PathResolution::Resolved(names) = found {
                match names.as_slice() {
                    [ResolvedName::Local(binding)] => {
                        return inference.binding_types.get(*binding).copied();
                    }
                    [ResolvedName::Captured { owner, binding }] => {
                        return vlie_inference_bodies::inference(db, *owner)
                            .binding_types
                            .get(*binding)
                            .copied();
                    }
                    [
                        ResolvedName::Member {
                            owner,
                            member_index,
                        },
                    ] => {
                        let ty = field_type(db, access.view, MemberId::new(*owner, *member_index))?;
                        return resolve(access, Some(*owner), &ty);
                    }
                    _ => {}
                }
            }
        }
        return inference.expr_types.get(id).filter(|ty| !ty.has_error(db));
    }
    None
}

/// The bodies the expression at `range` can be lowered in.
fn bodies_around<'db>(access: &Access<'db>, range: TextRange) -> Vec<FunctionLoc<'db>> {
    let root = vlie_parse_queries::queries::full_cst(access.db, access.file).cst();
    if !root.text_range().contains_range(range) {
        return Vec::new();
    }
    let site = match root.covering_element(range) {
        NodeOrToken::Node(node) => Some(node),
        NodeOrToken::Token(token) => token.parent(),
    };
    site.map_or_else(Vec::new, |site| {
        crate::cursor_scope::bodies_at(access.db, access.file, &site)
    })
}

/// The type of the value the parameter for the argument at `at` takes.
fn argument_type<'db>(
    access: &Access<'db>,
    cursor: &CursorSyntax,
    arguments: &SyntaxNode,
    at: TextSize,
) -> Option<Type<'db>> {
    let call = cursor.source_range(arguments.parent()?.text_range())?;
    let db = access.db;
    for func in bodies_around(access, call) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let Some((_, &expr)) = body
            .source_map
            .expr_sources()
            .find(|(p, _)| p.file_range(body_base) == call)
        else {
            continue;
        };
        let inference = vlie_inference_bodies::inference(db, func);
        let member = vlie_ide_symbol_queries::callables::call_member(&inference, expr)?;
        let called = (func, member);
        let ty = crate::signature::argument_type_ref(access, called, arguments.clone(), at)?;
        return resolve(access, Some(member.owner), &ty);
    }
    None
}
