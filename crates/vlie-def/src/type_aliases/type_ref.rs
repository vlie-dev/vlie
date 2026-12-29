// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rewrites of a [`TypeRef`] that expanding a typealias makes.

use crate::item_tree::{Nullability, TypeRef};

impl TypeRef {
    /// This type made nullable when `use_site` is, as `Alias?` makes the
    /// type `Alias` stands for.
    pub fn or_nullable(mut self, use_site: Nullability) -> Self {
        if use_site == Nullability::Nullable {
            let mut ty = &mut self;
            loop {
                match ty {
                    TypeRef::Named { nullable, .. } | TypeRef::Function { nullable, .. } => {
                        *nullable = Nullability::Nullable;
                        break;
                    }
                    TypeRef::Annotated { inner, .. } => ty = inner,
                    _ => break,
                }
            }
        }
        self
    }

    /// This type with each `Named` type in it that `f` maps replaced. The
    /// arguments of one `f` leaves alone are mapped in turn, and those of a
    /// replacement aren't.
    pub(super) fn map_named(&self, f: &mut dyn FnMut(&TypeRef) -> Option<TypeRef>) -> TypeRef {
        fn list(
            types: &[TypeRef],
            f: &mut dyn FnMut(&TypeRef) -> Option<TypeRef>,
        ) -> Box<[TypeRef]> {
            types.iter().map(|ty| ty.map_named(f)).collect()
        }
        match self {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                nullable,
            } => f(self).unwrap_or_else(|| TypeRef::Named {
                qualifier: qualifier.clone(),
                name: name.clone(),
                type_args: list(type_args, f),
                qualifier_args: qualifier_args.iter().map(|args| list(args, f)).collect(),
                nullable: *nullable,
            }),
            TypeRef::Array { element, nullable } => TypeRef::Array {
                nullable: *nullable,
                element: Box::new(element.map_named(f)),
            },
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend,
                nullable,
            } => TypeRef::Function {
                context: list(context, f),
                receiver: receiver.as_deref().map(|r| Box::new(r.map_named(f))),
                params: list(params, f),
                ret: Box::new(ret.map_named(f)),
                suspend: *suspend,
                nullable: *nullable,
            },
            TypeRef::Wildcard { bound } => TypeRef::Wildcard {
                bound: bound
                    .as_ref()
                    .map(|(kind, ty)| (*kind, Box::new(ty.map_named(f)))),
            },
            TypeRef::DefinitelyNonNull(inner) => {
                TypeRef::DefinitelyNonNull(Box::new(inner.map_named(f)))
            }
            TypeRef::Annotated {
                annotations,
                outward,
                inner,
            } => TypeRef::Annotated {
                annotations: annotations.clone(),
                outward: *outward,
                inner: Box::new(inner.map_named(f)),
            },
            TypeRef::Intersection(parts) => TypeRef::Intersection(list(parts, f)),
            TypeRef::Primitive(_) | TypeRef::TypeVariable { .. } | TypeRef::Error => self.clone(),
        }
    }
}
