// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Names and member accesses of the structural fallback (REQ-8758): what a
//! receiver such as `timer`, `holder.timer` or `java.util` stands for when
//! the qualified `this`, `super` or class literal the next line begins took
//! it as its qualifier, which lowering keeps as text.
//!
//! The chain is read one name at a time from its first, so its length
//! costs no recursion (REQ-9889): the first name in the scopes in force
//! where it stands, then each further name as a field, property or enum
//! constant of the value so far, read as a member of the value's type so
//! that a type argument replaces the type variable it declares
//! (`box.value` on a `Box<Timer>` is a `Timer`), or as a member type or
//! package after a type or package.

use rowan::TextRange;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{BindingId, FunctionLoc, ScopeIdx};
use vlie_item_tree::{MemberItem, Name};
use vlie_name_resolution::{Namespace, ResolvedName};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Nullability, Type, TypeKind};

use super::{Receiver, named_type, unlowered_super_type, unlowered_this_type};
use crate::completion::declared_class;
use crate::implementation::{class_of, member_supertypes};
use crate::navigation::type_decl;

/// What the names of a chain read so far stand for.
enum Step<'db> {
    /// A value of this type.
    Value(Type<'db>),
    /// A Java array value whose element type its declaration writes.
    Array,
    /// The type the names name, whose static members and member types
    /// follow.
    Type(TypeId<'db>),
    /// The package the names name.
    Package,
}

/// What a name stands for in the scopes in force where it is written.
enum Lookup<'db> {
    Found(Step<'db>),
    /// A value whose type is unknown, after which nothing can be offered
    /// (REQ-9330).
    UnknownType,
    /// No value in force there.
    NotFound,
}

/// Whether `kind` is a member access, `base.name`.
fn is_member_access(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::FIELD_ACCESS_EXPR | SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
    )
}

/// What `receiver`, a name or a member access no body lowered, stands for:
/// a value's class, an array, a type or a package; `None` when it is a
/// value of unknown type, or stands for nothing.
pub(super) fn chain_receiver<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    receiver: &SyntaxNode,
    bodies: &[FunctionLoc<'db>],
    kotlin: bool,
) -> Option<Receiver<'db>> {
    // `base.a.b` as its base and the names `a`, `b` selected from it.
    let mut names = Vec::new();
    let mut base = receiver.clone();
    while is_member_access(base.kind()) {
        names.push(accessed_name(&base)?);
        base = access_base(&base)?;
    }
    names.reverse();

    let (mut step, mut path) = match base.kind() {
        SyntaxKind::THIS_EXPR | SyntaxKind::KT_THIS_EXPR => {
            let core = core_range(&base);
            let tid = unlowered_this_type(db, file, &base, core, bodies)?;
            (Step::Value(class_type(db, tid)), Vec::new())
        }
        SyntaxKind::SUPER_EXPR | SyntaxKind::KT_SUPER_EXPR => {
            let core = core_range(&base);
            let tid = unlowered_super_type(db, file, &base, core, bodies)?;
            (Step::Value(class_type(db, tid)), Vec::new())
        }
        SyntaxKind::NAME_EXPR | SyntaxKind::KT_NAME_EXPR => {
            let segments = crate::navigation::name_segments(&base);
            let [segment] = segments.as_slice() else {
                return None;
            };
            let segment = segment.clone();
            let step = match name_value(db, file, &segment, bodies, kotlin) {
                Lookup::Found(step) => step,
                Lookup::UnknownType => return None,
                Lookup::NotFound => match named_type(db, file, std::slice::from_ref(&segment)) {
                    Some(tid) => Step::Type(tid),
                    None if vlie_declaration_index::package_exists(
                        db,
                        file.language(db),
                        vlie_parse_queries::identifier_name(segment.text()),
                    ) =>
                    {
                        Step::Package
                    }
                    None => return None,
                },
            };
            (step, vec![segment])
        }
        _ => return None,
    };

    let imports = vlie_name_resolution::file_import_map(db, file);
    for name in names {
        let ident = vlie_parse_queries::identifier_name(name.text());
        path.push(name.clone());
        step = match step {
            Step::Value(ty) => {
                let (declarer, index) = named_field(db, file, class_of(db, ty)?, ident)?;
                let receiver = match ty.capture_upper_bound(db).kind(db) {
                    TypeKind::Applied { .. } => ty.capture_upper_bound(db),
                    _ => class_type(db, class_of(db, ty)?),
                };
                Step::Value(vlie_inference_bodies::member_field_type(
                    db, &imports, receiver, declarer, index,
                )?)
            }
            // An array's own field, `length`, is an `int`, which has no
            // members.
            Step::Array => return None,
            Step::Type(tid) => match named_field(db, file, tid, ident) {
                Some((declarer, index)) => Step::Value(vlie_inference_bodies::member_field_type(
                    db,
                    &imports,
                    class_type(db, tid),
                    declarer,
                    index,
                )?),
                None => Step::Type(named_type(db, file, &path)?),
            },
            Step::Package => match named_type(db, file, &path) {
                Some(tid) => Step::Type(tid),
                None if vlie_declaration_index::package_exists(
                    db,
                    file.language(db),
                    &dotted(&path),
                ) =>
                {
                    Step::Package
                }
                None => return None,
            },
        };
    }

    match step {
        Step::Value(ty) => {
            if !kotlin && matches!(ty.capture_upper_bound(db).kind(db), TypeKind::Array(_)) {
                Some(Receiver::Array)
            } else {
                class_of(db, ty).map(Receiver::Value)
            }
        }
        Step::Array => Some(Receiver::Array),
        Step::Type(tid) => Some(Receiver::Type(tid)),
        Step::Package => Some(Receiver::Package),
    }
}

/// The range of `node` without the trivia before it.
fn core_range(node: &SyntaxNode) -> TextRange {
    let start = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map_or(node.text_range().start(), |t| t.text_range().start());
    TextRange::new(start, node.text_range().end())
}

/// `segments` joined by dots.
fn dotted(segments: &[SyntaxToken]) -> String {
    segments
        .iter()
        .map(|t| vlie_parse_queries::identifier_name(t.text()))
        .collect::<Vec<_>>()
        .join(".")
}

/// The type of a value of the class `tid`, with no type arguments.
fn class_type<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// Whether `kind` is a node that holds just the identifier of a name.
fn is_name_node(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::NAME_REF | SyntaxKind::KT_NAME_REF)
}

/// The expression a member access selects from: its first node that isn't
/// the selected name.
fn access_base(access: &SyntaxNode) -> Option<SyntaxNode> {
    access.children().find(|child| !is_name_node(child.kind()))
}

/// The name a member access selects: the identifier of its last name node,
/// or a bare identifier token among its own.
fn accessed_name(access: &SyntaxNode) -> Option<SyntaxToken> {
    let identifier = |node: &SyntaxNode| {
        node.children_with_tokens()
            .filter_map(|element| element.into_token())
            .filter(|token| token.kind() == SyntaxKind::IDENT)
            .last()
    };
    access
        .children()
        .filter(|child| is_name_node(child.kind()))
        .last()
        .and_then(|name| identifier(&name))
        .or_else(|| identifier(access))
}

/// The function body and scope of the innermost lowered expression that
/// covers `core`: the names in force where an unlowered expression stands.
fn enclosing_scope<'db>(
    db: &'db dyn Db,
    bodies: &[FunctionLoc<'db>],
    core: TextRange,
) -> Option<(FunctionLoc<'db>, ScopeIdx<'db>)> {
    let mut best: Option<(rowan::TextSize, FunctionLoc<'db>, ScopeIdx<'db>)> = None;
    for &func in bodies {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        for (ptr, expr) in body.source_map.expr_sources() {
            let len = ptr.file_range(body_base).len();
            if !ptr.file_range(body_base).contains_range(core)
                || best.is_some_and(|(best_len, ..)| best_len <= len)
            {
                continue;
            }
            if let Some(&scope) = body.scopes.expr_scopes.get(expr) {
                best = Some((len, func, scope));
            }
        }
    }
    best.map(|(_, func, scope)| (func, scope))
}

/// What the simple name `segment` stands for as a variable, resolved in the
/// scopes in force where it stands: a local, a parameter, or a field,
/// property or enum constant of an enclosing class, as name resolution
/// finds it (JLS 6.4, 6.3).
fn name_value<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segment: &SyntaxToken,
    bodies: &[FunctionLoc<'db>],
    kotlin: bool,
) -> Lookup<'db> {
    let Some((func, scope)) = enclosing_scope(db, bodies, segment.text_range()) else {
        return Lookup::NotFound;
    };
    let body = vlie_hir_queries::function_body(db, func);
    let imports = vlie_name_resolution::file_import_map(db, file);
    let ident = vlie_parse_queries::identifier_name(segment.text());
    // The segment is read, not called, so Kotlin takes no function for it.
    let resolved = if kotlin {
        vlie_name_resolution::resolve_kotlin_variable_in_body(
            db,
            &imports,
            func,
            &body,
            scope,
            ident,
            &vlie_inference_bodies::InferredFacts,
        )
    } else {
        vlie_name_resolution::resolve_name_in_body(
            db,
            &imports,
            func,
            &body,
            scope,
            ident,
            Namespace::Value,
            &vlie_inference_bodies::InferredFacts,
        )
    };
    match resolved
        .iter()
        .find(|name| !matches!(name, ResolvedName::Error))
    {
        Some(&ResolvedName::Local(binding)) => {
            binding_value(db, file, segment, func, binding, kotlin)
        }
        Some(&ResolvedName::Captured { owner, binding }) => {
            binding_value(db, file, segment, owner, binding, kotlin)
        }
        Some(&ResolvedName::Member {
            owner,
            member_index,
        }) => match vlie_inference_bodies::member_field_type(
            db,
            &imports,
            class_type(db, owner),
            owner,
            member_index,
        ) {
            Some(ty) => Lookup::Found(Step::Value(ty)),
            None => Lookup::UnknownType,
        },
        _ => Lookup::NotFound,
    }
}

/// What the local or parameter `binding` of `func` stands for: its inferred
/// type, or the type its declaration writes.
fn binding_value<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segment: &SyntaxToken,
    func: FunctionLoc<'db>,
    binding: BindingId<'db>,
    kotlin: bool,
) -> Lookup<'db> {
    let inference = vlie_inference_bodies::inference(db, func);
    if let Some(&ty) = inference.binding_types.get(binding)
        && (class_of(db, ty).is_some()
            || matches!(ty.capture_upper_bound(db).kind(db), TypeKind::Array(_)))
    {
        return Lookup::Found(Step::Value(ty));
    }
    let Some(root) = segment.parent_ancestors().last() else {
        return Lookup::UnknownType;
    };
    let body = vlie_hir_queries::function_body(db, func);
    let node = match body.source_map.binding_source(binding) {
        Some(Some(ptr)) => ptr.node_in_file(&root, vlie_hir_queries::body_base_offset(db, func)),
        _ => body
            .source_map
            .binding_name_range_at(binding, vlie_hir_queries::body_base_offset(db, func))
            .and_then(|name| match root.covering_element(name) {
                rowan::NodeOrToken::Node(node) => Some(node),
                rowan::NodeOrToken::Token(token) => token.parent(),
            }),
    };
    let Some(node) = node else {
        return Lookup::UnknownType;
    };
    let has_array =
        |decl: &SyntaxNode| !kotlin && decl.children().any(|c| c.kind() == SyntaxKind::ARRAY_TYPE);
    if has_array(&node) || node.parent().as_ref().is_some_and(has_array) {
        return Lookup::Found(Step::Array);
    }
    let declared = declared_class(db, file, &node).or_else(|| {
        node.parent()
            .and_then(|statement| declared_class(db, file, &statement))
    });
    match declared {
        Some(tid) => Lookup::Found(Step::Value(class_type(db, tid))),
        _ => Lookup::UnknownType,
    }
}

/// The field, property or enum constant `name` that `owner` or one of its
/// supertypes declares, the class's own first: its declaring class and its
/// index there.
fn named_field<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    owner: TypeId<'db>,
    name: &str,
) -> Option<(TypeId<'db>, u32)> {
    let view = crate::navigation::view_of(db, file);
    let member_name = Name::new(name);
    std::iter::once(owner)
        .chain(member_supertypes(db, view, owner))
        .find_map(|tid| {
            let index = if matches!(
                tid.origin(db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            ) {
                vlie_hir_queries::local_or_anon_members(db, tid).and_then(|items| {
                    items.iter().position(|item| match item {
                        MemberItem::EnumConstant(c) => c.name.as_str() == name,
                        MemberItem::Field(f) => f.name.as_str() == name,
                        MemberItem::Property(p) => p.name.as_str() == name,
                        _ => false,
                    })
                })
            } else {
                type_decl(db, view, tid)
                    .members_by_name(db, &member_name)
                    .iter()
                    .find(|member| {
                        matches!(
                            member.kind,
                            MemberDeclKind::EnumConstant
                                | MemberDeclKind::Field { .. }
                                | MemberDeclKind::Property { .. }
                        )
                    })
                    .map(|member| member.member_index as usize)
            };
            Some((tid, u32::try_from(index?).ok()?))
        })
}
