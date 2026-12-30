// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolve expected and offered types before rendering completion details.
use vlie_types::{Nullability, PrimitiveType};

use super::*;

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
    let imports = vlie_resolve::file_import_map(db, file);
    let ty = vlie_infer::resolve_type_ref_with_owner(db, &imports, written, owner);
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
    let mut checker = vlie_infer::SubtypeChecker::new(db, access.view);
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

pub(super) fn member_match<'db>(
    access: &Access<'db>,
    member: MemberId<'db>,
    expected: Type<'db>,
) -> i32 {
    let db = access.db;
    let offered = match type_decl(db, access.view, member.owner)
        .member(db, member.index)
        .map(|m| m.kind)
    {
        Some(MemberDeclKind::EnumConstant { .. }) => Some(class_type(db, member.owner)),
        Some(MemberDeclKind::Method { .. }) => return_type(db, access.view, member)
            .and_then(|ty| resolve(access, Some(member.owner), &ty)),
        _ => field_type(db, access.view, member)
            .and_then(|ty| resolve(access, Some(member.owner), &ty)),
    };
    type_match(access, offered, Some(expected))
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
    let boolean = || Some(Type::new_primitive(db, PrimitiveType::Boolean));
    if matches!(token.text(), "!" | "&&" | "||") {
        return boolean();
    }
    for node in cursor.anchor()?.parent_ancestors() {
        match node.kind() {
            THROW_STMT | KT_JUMP_EXPR
                if node.first_token().is_some_and(|t| t.text() == "throw") =>
            {
                let base = vlie_def::resolve_type_id_from(
                    db,
                    access.file.file_id(db),
                    "java.lang",
                    "Throwable",
                )?;
                return Some(class_type(db, base));
            }
            IF_STMT | WHILE_STMT | DO_WHILE_STMT | KT_IF_EXPR | KT_WHILE_STMT
            | KT_DO_WHILE_STMT => return boolean(),
            BINARY_EXPR | KT_BINARY_EXPR
                if node
                    .children_with_tokens()
                    .filter_map(|t| t.into_token())
                    .any(|t| matches!(t.text(), "&&" | "||")) =>
            {
                return boolean();
            }
            ASSIGN_EXPR | KT_ASSIGNMENT_STMT => {
                return expression_type(
                    access,
                    cursor.written_range(node.first_child()?.text_range())?,
                );
            }
            RETURN_STMT | KT_JUMP_EXPR => {
                let method = node
                    .ancestors()
                    .find(|n| matches!(n.kind(), METHOD_DECL | KT_FUN_DECL))?;
                return declared_type(access, &method);
            }
            LOCAL_VAR_DECL | FIELD_DECL | KT_PROPERTY_DECL => return declared_type(access, &node),
            ARG_LIST | KT_VALUE_ARG_LIST => return argument_type(access, cursor, &node, at),
            BLOCK | KT_BLOCK | CLASS_BODY => return None,
            _ => {}
        }
    }
    None
}

fn declared_type<'db>(access: &Access<'db>, node: &SyntaxNode) -> Option<Type<'db>> {
    let ty = node.children().find_map(|child| {
        let written = if access.file.language(access.db) == Language::Java {
            vlie_def::java_type_ref(&child)
        } else {
            vlie_def::kotlin_type_ref(&child)
        };
        (!matches!(written, TypeRef::Error)).then_some(written)
    })?;
    resolve(access, access.classes.first().copied(), &ty)
}

fn expression_type<'db>(access: &Access<'db>, range: TextRange) -> Option<Type<'db>> {
    let db = access.db;
    for func in crate::navigation::file_bodies(db, access.file) {
        let body = vlie_hir::function_body(db, func);
        let body_base = vlie_hir::body_base_offset(db, func);
        let Some((_, &id)) = body
            .source_map
            .expr_sources()
            .find(|(ptr, _)| ptr.file_range(body_base) == range)
        else {
            continue;
        };
        let inference = vlie_infer::inference(db, func);
        // Kotlin inference visits the value of an assignment without reading
        // its target. Resolve that path in the write's own lexical scope.
        if let vlie_hir::Expr::Path(path) = &body.body.exprs[id] {
            use vlie_resolve::{PathResolution, ResolvedName};
            let scope = body
                .scopes
                .expr_scopes
                .get(&id)
                .copied()
                .unwrap_or(body.scopes.root);
            let imports = vlie_resolve::file_import_map(db, access.file);
            // A bare target names a variable, never a function of its name.
            let found = match path.segments.as_ref() {
                [name] if imports.language.is_kotlin() => {
                    PathResolution::Resolved(vlie_resolve::resolve_kotlin_variable_in_body(
                        db,
                        &imports,
                        func,
                        &body,
                        scope,
                        name,
                        &vlie_infer::InferredFacts,
                    ))
                }
                _ => vlie_resolve::resolve_path(
                    db,
                    &imports,
                    func,
                    &body,
                    scope,
                    path,
                    &vlie_infer::InferredFacts,
                ),
            };
            if let PathResolution::Resolved(names) = found {
                match names.as_slice() {
                    [ResolvedName::Local(binding)] => {
                        return inference.binding_types.get(*binding).copied();
                    }
                    [ResolvedName::Captured { owner, binding }] => {
                        return vlie_infer::inference(db, *owner)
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

fn argument_type<'db>(
    access: &Access<'db>,
    cursor: &CursorSyntax,
    arguments: &SyntaxNode,
    at: TextSize,
) -> Option<Type<'db>> {
    let call = cursor.source_range(arguments.parent()?.text_range())?;
    let db = access.db;
    let index = arguments
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.text() == "," && t.text_range().end() <= at)
        .count();
    for func in crate::navigation::file_bodies(db, access.file) {
        let body = vlie_hir::function_body(db, func);
        let body_base = vlie_hir::body_base_offset(db, func);
        let Some((_, &expr)) = body
            .source_map
            .expr_sources()
            .find(|(p, _)| p.file_range(body_base) == call)
        else {
            continue;
        };
        let inference = vlie_infer::inference(db, func);
        let member = crate::signature::call_member(&inference, expr)?;
        let (_, ty) = parameters(db, access.view, member).into_iter().nth(index)?;
        return resolve(access, Some(member.owner), &ty);
    }
    None
}
