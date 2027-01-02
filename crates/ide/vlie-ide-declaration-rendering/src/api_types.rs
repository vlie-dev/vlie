// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type of a declaration or an expression as the extension API's owned
//! data (SPC-0332), which a script's host hands on without an inference
//! value or a database lifetime in it.

mod text;

pub use text::type_text;

use rowan::{TextRange, TextSize};
use vlie_declaration_index::ClassViewKey;
use vlie_extension_abi as api;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, VlieDatabase};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::navigation::{def_target, symbol_at, symbol_view, type_decl, unnamed_companion_at};

/// The deepest type converted. A deeper part is `Other`, so an inferred type
/// that nests without end can't exhaust the stack.
pub const MAX_DEPTH: u32 = 64;

/// The type of `symbol`: a type itself, a constructor's class, what a
/// function returns, and a field's, property's, local's or enum constant's
/// own type. A written type keeps its spelling; an inferred one names its
/// classes in full. `None` when neither the source nor inference gives one.
pub fn declaration_type(db: &VlieDatabase, symbol: &DefKind<'_>) -> Option<api::Type> {
    match symbol {
        DefKind::Type(tid) => Some(class(db, *tid)),
        DefKind::TypeAlias(loc) => Some(
            vlie_extension_declarations::alias_declaration(db, ClassViewKey::POOL, *loc)?.aliased,
        ),
        DefKind::Constructor(m) => Some(class(db, m.owner)),
        DefKind::Function(m) | DefKind::Field(m) | DefKind::Property(m) => {
            let view = ClassViewKey::POOL;
            let written = if matches!(
                m.owner.origin(db),
                DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
            ) {
                crate::render::source_return_type(db, view, *m)
                    .as_ref()
                    .map(vlie_extension_declarations::api_model::api_type)
            } else {
                match vlie_extension_declarations::declared_member_declaration(
                    db, view, m.owner, m.index,
                )? {
                    api::Declaration::Field(f) => Some(f.ty),
                    api::Declaration::Property(p) => p.ty,
                    api::Declaration::Method(f) => f.returns,
                    api::Declaration::Function(f) => f.returns,
                    api::Declaration::EnumConstant(_) => Some(class(db, m.owner)),
                    api::Declaration::Class(_)
                    | api::Declaration::Constructor(_)
                    | api::Declaration::TypeAlias(_) => None,
                }
            };
            written.or_else(|| inferred(db, *m))
        }
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let inference = vlie_inference_bodies::inference(db, *body_owner);
            let kotlin = is_kotlin(db, db.lookup_file(body_owner.file(db))?);
            Some(convert(
                db,
                *inference.binding_types.get(*binding)?,
                kotlin,
                0,
            ))
        }
        DefKind::TypeParam { .. } | DefKind::Package(_) => None,
    }
}

/// The type of the smallest expression at `offset` of `file`, or, on a
/// declaration's name, the declaration's type.
pub fn type_at_offset(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Option<api::Type> {
    if !crate::semantic(db) {
        return None;
    }
    // An unnamed companion's keywords stand for its name, and no expression
    // around them has its type.
    if let Some(companion) = unnamed_companion_at(db, file, offset) {
        return declaration_type(db, &DefKind::Type(companion));
    }
    let range = TextRange::empty(offset);
    // A declaration's own name is no expression, so the smallest one around
    // it, such as the enclosing block, has another type.
    if let Some(symbol) = symbol_at(db, file, offset)
        && def_target(db, &symbol).is_some_and(|target| {
            target.file == file.file_id(db) && target.focus_range.contains_inclusive(offset)
        })
        && let Some(ty) = declaration_type(db, &symbol)
    {
        return Some(ty);
    }
    match crate::expression_types::expression_type(db, file, range) {
        Some(ty) => Some(convert(db, ty, is_kotlin(db, file), 0)),
        None => declaration_type(db, &symbol_at(db, file, offset)?),
    }
}

fn is_kotlin(db: &dyn Db, file: SourceFile) -> bool {
    file.language(db) != vlie_core::Language::Java
}

/// What the body of a Kotlin function or property without a written type
/// gives it, including members of classes declared in bodies.
fn inferred<'db>(db: &'db VlieDatabase, member: MemberId<'db>) -> Option<api::Type> {
    let (DeclOrigin::Source(file)
    | DeclOrigin::Local { file, .. }
    | DeclOrigin::Anonymous { file, .. }) = member.owner.origin(db)
    else {
        return None;
    };
    if !crate::semantic(db) {
        return None;
    }
    let source = db
        .lookup_file(file)
        .filter(|file| file.language(db).is_kotlin())?;
    let ty = crate::expression_types::inferred_member_type(db, symbol_view(db, source), member)?;
    (!matches!(ty.kind(db), TypeKind::Error)).then(|| convert(db, ty, true, 0))
}

/// The type `tid` declares, with its own type parameters as arguments.
fn class(db: &dyn Db, tid: TypeId<'_>) -> api::Type {
    let params = type_decl(db, ClassViewKey::POOL, tid).type_params(db);
    api::Type::Class {
        name: tid.fqn(db).display().as_str().into(),
        args: params
            .iter()
            .map(|p| api::Type::Class {
                name: p.name.as_str().into(),
                args: Vec::new(),
                nullable: api::Nullness::Unknown,
            })
            .collect(),
        nullable: api::Nullness::NotNull,
    }
}

fn named(name: &str, nullable: api::Nullness) -> api::Type {
    api::Type::Class {
        name: name.into(),
        args: Vec::new(),
        nullable,
    }
}

fn convert(db: &dyn Db, ty: Type<'_>, kotlin: bool, depth: u32) -> api::Type {
    if depth >= MAX_DEPTH {
        return api::Type::Other;
    }
    let inner = |ty: Type<'_>| convert(db, ty, kotlin, depth + 1);
    let nullable = match ty.nullability(db) {
        Nullability::NotNull => api::Nullness::NotNull,
        Nullability::Nullable => api::Nullness::Nullable,
        _ => api::Nullness::Unknown,
    };
    match ty.kind(db) {
        TypeKind::Never => named("kotlin.Nothing", nullable),
        TypeKind::Unit if kotlin => named("kotlin.Unit", nullable),
        TypeKind::Unit => api::Type::Primitive("void".into()),
        TypeKind::Primitive(p) if kotlin => named(&format!("kotlin.{}", p.kotlin_name()), nullable),
        TypeKind::Primitive(p) => api::Type::Primitive(p.kotlin_name().to_ascii_lowercase().into()),
        TypeKind::Applied { base, args, .. } => api::Type::Class {
            name: base.fqn(db).display().as_str().into(),
            args: args
                .iter()
                .map(|arg| match arg {
                    TypeArg::Invariant(t) => inner(*t),
                    TypeArg::Covariant(t) => api::Type::Wildcard {
                        bound: Some((api::WildcardBound::Extends, Box::new(inner(*t)))),
                    },
                    TypeArg::Contravariant(t) => api::Type::Wildcard {
                        bound: Some((api::WildcardBound::Super, Box::new(inner(*t)))),
                    },
                    TypeArg::Star => api::Type::Wildcard { bound: None },
                })
                .collect(),
            nullable,
        },
        // Kotlin reads `int[]` as `IntArray`, not `Array<Int>`.
        TypeKind::Array(element) => {
            if kotlin && let TypeKind::Primitive(p) = element.kind(db) {
                named(p.kotlin_array_class_name(), nullable)
            } else {
                api::Type::Array {
                    element: Box::new(inner(*element)),
                    nullable,
                }
            }
        }
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => api::Type::Function {
            receiver: receiver.map(|t| Box::new(inner(t))),
            params: params.iter().map(|t| inner(*t)).collect(),
            ret: Box::new(inner(*ret)),
            suspend: *suspend,
            kind: api::FunctionKind::Function,
            nullable,
        },
        TypeKind::TypeParam { owner, index } => {
            let params = vlie_hir_queries::class_type_params(db, ClassViewKey::POOL, *owner);
            match params.get(usize::from(*index)) {
                Some(param) => named(param.name.as_str(), nullable),
                None => api::Type::Other,
            }
        }
        TypeKind::Intersection(parts) => {
            api::Type::Intersection(parts.iter().map(|t| inner(*t)).collect())
        }
        // A flexible type uses the lower bound's shape, but its own
        // outer nullability, which may be unstated even when the lower
        // bound is marked non-null.
        TypeKind::Flexible { lower, .. } => {
            let mut ty = inner(*lower);
            match &mut ty {
                api::Type::Class { nullable: mark, .. }
                | api::Type::Array { nullable: mark, .. }
                | api::Type::Function { nullable: mark, .. } => *mark = nullable,
                _ => {}
            }
            ty
        }
        TypeKind::Captured { .. } => inner(ty.capture_upper_bound(db)),
        TypeKind::Error | TypeKind::IntegerLiteral(_) | TypeKind::InferVar { .. } => {
            api::Type::Other
        }
    }
}
