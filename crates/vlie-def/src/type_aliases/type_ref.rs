// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rewrites of a [`TypeRef`] and bounded [`ExpandedAliasType`] projection
//! that expanding a typealias makes.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::Db;

use crate::item_tree::{Name, Nullability, TypeRef, WildcardBound};

use super::expanded::{ExpandedAliasType, ExpandedTypeArg, MAX_TYPE_REF_NODES};

/// Outcome of inspecting a [`TypeRef::Named`] node during bounded mapping.
pub(super) enum MapAction {
    /// Leave the node's head unchanged and recurse into its arguments.
    Keep,
    /// Replace the node with the returned [`TypeRef`] (caller has already
    /// charged any extra replacement nodes against the remaining budget).
    Replace(TypeRef),
    /// The node budget was exceeded; abort the mapping immediately.
    LimitExceeded,
}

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

    /// This type with each `Named` type in it that `f` maps replaced, stopping
    /// with [`TypeRef::Error`] if the resulting tree would exceed
    /// [`MAX_TYPE_REF_NODES`]. The arguments of one `f` leaves alone are mapped
    /// in turn, and those of a replacement aren't.
    pub(super) fn map_named(
        &self,
        f: &mut dyn FnMut(&TypeRef, &mut usize) -> MapAction,
    ) -> TypeRef {
        let mut remaining = MAX_TYPE_REF_NODES;
        map_named_bounded(self, f, &mut remaining).unwrap_or(TypeRef::Error)
    }
}

/// Count the total number of [`TypeRef`] nodes in `root`, returning `None` as
/// soon as the count exceeds `limit`.
pub(super) fn count_type_ref_nodes(root: &TypeRef, limit: usize) -> Option<usize> {
    let mut count = 0usize;
    let mut stack = vec![root];
    while let Some(ty) = stack.pop() {
        count += 1;
        if count > limit {
            return None;
        }
        match ty {
            TypeRef::Named {
                type_args,
                qualifier_args,
                ..
            } => {
                stack.extend(type_args.iter());
                for seg_args in qualifier_args.iter() {
                    stack.extend(seg_args.iter());
                }
            }
            TypeRef::Array { element, .. }
            | TypeRef::DefinitelyNonNull(element)
            | TypeRef::Annotated { inner: element, .. } => {
                stack.push(element);
            }
            TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                ..
            } => {
                stack.extend(context.iter());
                if let Some(r) = receiver.as_deref() {
                    stack.push(r);
                }
                stack.extend(params.iter());
                stack.push(ret);
            }
            TypeRef::Wildcard {
                bound: Some((_, inner)),
            } => {
                stack.push(inner);
            }
            TypeRef::Intersection(parts) => {
                stack.extend(parts.iter());
            }
            TypeRef::Wildcard { bound: None }
            | TypeRef::Primitive(_)
            | TypeRef::TypeVariable { .. }
            | TypeRef::Error => {}
        }
    }
    Some(count)
}

fn map_named_bounded(
    ty: &TypeRef,
    f: &mut dyn FnMut(&TypeRef, &mut usize) -> MapAction,
    remaining: &mut usize,
) -> Option<TypeRef> {
    *remaining = remaining.checked_sub(1)?;
    let list = |types: &[TypeRef],
                f: &mut dyn FnMut(&TypeRef, &mut usize) -> MapAction,
                remaining: &mut usize|
     -> Option<Box<[TypeRef]>> {
        let mut out = Vec::with_capacity(types.len());
        for item in types {
            out.push(map_named_bounded(item, f, remaining)?);
        }
        Some(out.into_boxed_slice())
    };
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable,
        } => {
            match f(ty, remaining) {
                MapAction::Keep => {}
                MapAction::Replace(replaced) => return Some(replaced),
                MapAction::LimitExceeded => return None,
            }
            let type_args = list(type_args, f, remaining)?;
            let mut qargs = Vec::with_capacity(qualifier_args.len());
            for seg_args in qualifier_args.iter() {
                qargs.push(list(seg_args, f, remaining)?);
            }
            Some(TypeRef::Named {
                qualifier: qualifier.clone(),
                name: name.clone(),
                type_args,
                qualifier_args: qargs.into_boxed_slice(),
                nullable: *nullable,
            })
        }
        TypeRef::Array { element, nullable } => Some(TypeRef::Array {
            nullable: *nullable,
            element: Box::new(map_named_bounded(element, f, remaining)?),
        }),
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } => {
            let context = list(context, f, remaining)?;
            let receiver = match receiver.as_deref() {
                Some(r) => Some(Box::new(map_named_bounded(r, f, remaining)?)),
                None => None,
            };
            let params = list(params, f, remaining)?;
            let ret = Box::new(map_named_bounded(ret, f, remaining)?);
            Some(TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend: *suspend,
                nullable: *nullable,
            })
        }
        TypeRef::Wildcard { bound } => Some(TypeRef::Wildcard {
            bound: match bound {
                Some((kind, inner)) => {
                    Some((*kind, Box::new(map_named_bounded(inner, f, remaining)?)))
                }
                None => None,
            },
        }),
        TypeRef::DefinitelyNonNull(inner) => Some(TypeRef::DefinitelyNonNull(Box::new(
            map_named_bounded(inner, f, remaining)?,
        ))),
        TypeRef::Annotated {
            annotations,
            outward,
            inner,
        } => Some(TypeRef::Annotated {
            annotations: annotations.clone(),
            outward: *outward,
            inner: Box::new(map_named_bounded(inner, f, remaining)?),
        }),
        TypeRef::Intersection(parts) => Some(TypeRef::Intersection(list(parts, f, remaining)?)),
        TypeRef::Primitive(_) | TypeRef::TypeVariable { .. } | TypeRef::Error => Some(ty.clone()),
    }
}

/// Project `ty` into a [`TypeRef`] tree, stopping with `None` if the tree
/// exceeds `remaining` nodes.
pub(super) fn project_type_ref(
    db: &dyn Db,
    ty: &ExpandedAliasType<'_>,
    remaining: &mut usize,
) -> Option<TypeRef> {
    *remaining = remaining.checked_sub(1)?;
    match ty {
        ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            nullable,
        } => {
            let fqn = type_id.fqn(db);
            let (simple, enclosing_segments) = fqn.class_path.split_last()?;
            let qualifier: Box<[Name]> = fqn
                .package
                .split('.')
                .filter(|segment| !segment.is_empty())
                .chain(enclosing_segments.iter().map(SmolStr::as_str))
                .map(Name::new)
                .collect();
            let type_args = project_type_args(db, args, remaining)?;
            let qualifier_args =
                project_qualifier_args(db, outer.as_deref(), qualifier.len(), remaining)?;
            Some(TypeRef::Named {
                qualifier,
                name: Name::new(simple.clone()),
                type_args,
                qualifier_args,
                nullable: *nullable,
            })
        }
        ExpandedAliasType::AliasParam { name, nullable, .. }
        | ExpandedAliasType::EnclosingTypeParam { name, nullable, .. } => Some(TypeRef::Named {
            qualifier: Box::default(),
            name: name.clone(),
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: *nullable,
        }),
        ExpandedAliasType::Function(func) => {
            let context = project_type_slice(db, &func.context, remaining)?;
            let receiver = match &func.receiver {
                Some(r) => Some(Box::new(project_type_ref(db, r, remaining)?)),
                None => None,
            };
            let params = project_type_slice(db, &func.params, remaining)?;
            let ret = Box::new(project_type_ref(db, &func.ret, remaining)?);
            Some(TypeRef::Function {
                context,
                receiver,
                params,
                ret,
                suspend: func.suspend,
                nullable: func.nullable,
            })
        }
        ExpandedAliasType::Array { element, nullable } => Some(TypeRef::Array {
            element: Box::new(project_type_ref(db, element, remaining)?),
            nullable: *nullable,
        }),
        ExpandedAliasType::Primitive(p) => Some(TypeRef::Primitive(*p)),
        ExpandedAliasType::DefinitelyNonNull(inner) => Some(TypeRef::DefinitelyNonNull(Box::new(
            project_type_ref(db, inner, remaining)?,
        ))),
        ExpandedAliasType::Intersection(parts) => Some(TypeRef::Intersection(project_type_slice(
            db, parts, remaining,
        )?)),
        ExpandedAliasType::Error(_) => Some(TypeRef::Error),
    }
}

fn project_type_slice(
    db: &dyn Db,
    types: &[Arc<ExpandedAliasType<'_>>],
    remaining: &mut usize,
) -> Option<Box<[TypeRef]>> {
    let mut out = Vec::with_capacity(types.len());
    for ty in types {
        out.push(project_type_ref(db, ty, remaining)?);
    }
    Some(out.into_boxed_slice())
}

fn project_type_args(
    db: &dyn Db,
    args: &[ExpandedTypeArg<'_>],
    remaining: &mut usize,
) -> Option<Box<[TypeRef]>> {
    let mut out = Vec::with_capacity(args.len());
    for arg in args {
        let projected = match arg {
            ExpandedTypeArg::Invariant(ty) => project_type_ref(db, ty, remaining)?,
            ExpandedTypeArg::Covariant(ty) => {
                *remaining = remaining.checked_sub(1)?;
                TypeRef::Wildcard {
                    bound: Some((
                        WildcardBound::Extends,
                        Box::new(project_type_ref(db, ty, remaining)?),
                    )),
                }
            }
            ExpandedTypeArg::Contravariant(ty) => {
                *remaining = remaining.checked_sub(1)?;
                TypeRef::Wildcard {
                    bound: Some((
                        WildcardBound::Super,
                        Box::new(project_type_ref(db, ty, remaining)?),
                    )),
                }
            }
            ExpandedTypeArg::Star => {
                *remaining = remaining.checked_sub(1)?;
                TypeRef::Wildcard { bound: None }
            }
        };
        out.push(projected);
    }
    Some(out.into_boxed_slice())
}

fn project_qualifier_args(
    db: &dyn Db,
    outer: Option<&ExpandedAliasType<'_>>,
    qualifier_len: usize,
    remaining: &mut usize,
) -> Option<Box<[Box<[TypeRef]>]>> {
    let mut chain: Vec<&[ExpandedTypeArg<'_>]> = Vec::new();
    let mut has_any = false;
    let mut current = outer;
    while let Some(ExpandedAliasType::Class { args, outer, .. }) = current {
        if !args.is_empty() {
            has_any = true;
        }
        chain.push(args);
        current = outer.as_deref();
    }
    if !has_any || qualifier_len == 0 {
        return Some(Box::default());
    }
    let mut slots: Vec<Box<[TypeRef]>> = (0..qualifier_len).map(|_| Box::default()).collect();
    for (slot, args) in slots.iter_mut().rev().zip(chain) {
        *slot = project_type_args(db, args, remaining)?;
    }
    Some(slots.into_boxed_slice())
}
