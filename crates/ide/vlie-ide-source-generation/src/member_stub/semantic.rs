// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type inference gives, as the declaration syntax of the reader's
//! language: every class by its qualified name and every type parameter by
//! its own, for `super::Types` to write in the overriding file.

use smol_str::SmolStr;
use vlie_core::TargetPlatform;
use vlie_declaration_index::ClassViewKey;
use vlie_item_tree::{Name, PrimitiveType, TypeRef, WildcardBound};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

/// How many nested types a type is read through.
const MAX_DEPTH: u8 = 32;

/// Reads the types of one class view.
pub struct Semantic<'db> {
    pub db: &'db dyn Db,
    pub view: ClassViewKey<'db>,
    /// The reader is a Kotlin file.
    pub kotlin: bool,
}

impl<'db> Semantic<'db> {
    /// `ty` as a declaration writes it. `None` for one no declaration can
    /// write: an anonymous class, a captured type, or one nested too deep.
    pub fn type_ref(&self, ty: Type<'db>) -> Option<TypeRef> {
        self.read(ty, MAX_DEPTH)
    }

    fn read(&self, ty: Type<'db>, depth: u8) -> Option<TypeRef> {
        let db = self.db;
        let depth = depth.checked_sub(1)?;
        let nullable = ty.nullability(db);
        let many = |types: &[Type<'db>]| -> Option<Box<[TypeRef]>> {
            types.iter().map(|ty| self.read(*ty, depth)).collect()
        };
        Some(match ty.kind(db) {
            TypeKind::Primitive(primitive) => TypeRef::Primitive(declared_primitive(*primitive)),
            TypeKind::Unit => class("kotlin.Unit", nullable, Box::default()),
            TypeKind::Never => {
                let name = if self.kotlin {
                    "kotlin.Nothing"
                } else {
                    "java.lang.Void"
                };
                class(name, nullable, Box::default())
            }
            TypeKind::Array(element) => TypeRef::Array {
                element: Box::new(self.read(*element, depth)?),
                nullable,
            },
            TypeKind::Applied { base, args, outer } => {
                self.applied(*base, args, *outer, nullable, depth)?
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } if self.kotlin => TypeRef::Function {
                context: Box::default(),
                receiver: match receiver {
                    Some(receiver) => Some(Box::new(self.read(*receiver, depth)?)),
                    None => None,
                },
                params: many(params)?,
                ret: Box::new(self.read(*ret, depth)?),
                suspend: *suspend,
                nullable,
            },
            // The class kotlinc compiles a function type to.
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend: false,
            } => {
                let mut args = Vec::with_capacity(params.len() + 2);
                for ty in receiver.iter().chain(params.iter()).chain([ret]) {
                    args.push(self.boxed(*ty, depth)?);
                }
                let name = format!("kotlin.jvm.functions.Function{}", args.len() - 1);
                class(&name, nullable, args.into())
            }
            TypeKind::TypeParam { owner, index } => TypeRef::TypeVariable {
                name: vlie_hir_queries::class_type_params(db, self.view, *owner)
                    .get(usize::from(*index))?
                    .name
                    .clone(),
                nullable,
            },
            // `T & Any`, whose Java reading is `T`.
            TypeKind::Intersection(parts) => match parts.as_ref() {
                [variable, any]
                    if matches!(variable.kind(db), TypeKind::TypeParam { .. })
                        && any.is_bare(db, vlie_salsa::WellKnownType::KotlinAny) =>
                {
                    let variable = self.read(*variable, depth)?;
                    if self.kotlin {
                        TypeRef::DefinitelyNonNull(Box::new(variable))
                    } else {
                        variable
                    }
                }
                _ => return None,
            },
            TypeKind::Flexible { lower, .. } => self.read(*lower, depth)?,
            _ => return None,
        })
    }

    /// `ty` as a type argument, which Java writes with the wrapper class of
    /// a primitive.
    fn boxed(&self, ty: Type<'db>, depth: u8) -> Option<TypeRef> {
        match ty.kind(self.db) {
            TypeKind::Primitive(primitive) if !self.kotlin => Some(class(
                primitive.boxed_class_name(),
                Nullability::NotNull,
                Box::default(),
            )),
            _ => self.read(ty, depth),
        }
    }

    fn arguments(&self, args: &[TypeArg<'db>], depth: u8) -> Option<Box<[TypeRef]>> {
        args.iter()
            .map(|arg| {
                let (kind, ty) = match arg {
                    TypeArg::Invariant(ty) => return self.boxed(*ty, depth),
                    TypeArg::Star => return Some(TypeRef::Wildcard { bound: None }),
                    TypeArg::Covariant(ty) => (WildcardBound::Extends, ty),
                    TypeArg::Contravariant(ty) => (WildcardBound::Super, ty),
                };
                Some(TypeRef::Wildcard {
                    bound: Some((kind, Box::new(self.boxed(*ty, depth)?))),
                })
            })
            .collect()
    }

    fn applied(
        &self,
        base: TypeId<'db>,
        args: &[TypeArg<'db>],
        outer: Option<Type<'db>>,
        nullable: Nullability,
        depth: u8,
    ) -> Option<TypeRef> {
        let db = self.db;
        if matches!(base.origin(db), DeclOrigin::Anonymous { .. }) {
            return None;
        }
        let args = self.arguments(args, depth)?;
        let TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } = class(&self.class_name(base), nullable, Box::default())
        else {
            return None;
        };
        // One list per segment before the name, those of the package empty.
        let mut lists: Vec<Box<[TypeRef]>> = vec![Box::default(); qualifier.len()];
        let mut level = outer;
        for list in lists.iter_mut().rev() {
            let Some(TypeKind::Applied { args, outer, .. }) = level.map(|ty| ty.kind(db)) else {
                break;
            };
            *list = self.arguments(args, depth)?;
            level = *outer;
        }
        if lists.iter().all(|list| list.is_empty()) {
            lists.clear();
        }
        Some(TypeRef::Named {
            qualifier,
            name,
            type_args: args,
            qualifier_args: lists.into(),
            nullable,
        })
    }

    /// The qualified name of `class` in the reader's language: the Kotlin
    /// class of a mapped Java one, and the reverse.
    fn class_name(&self, class: TypeId<'db>) -> SmolStr {
        let fqn = class.fqn(self.db);
        let path = fqn.class_path.join(".");
        if fqn.package.is_empty() {
            return path.into();
        }
        let dotted = format!("{}.{path}", fqn.package);
        if self.kotlin {
            return vlie_metadata_kotlin::receiver_key(&dotted);
        }
        let primitive = dotted
            .strip_prefix("kotlin.")
            .and_then(vlie_type_model::PrimitiveType::from_kotlin_name);
        match primitive {
            Some(primitive) => primitive.boxed_class_name().into(),
            None => vlie_declaration_types::jvm_mapped_name(&dotted, TargetPlatform::Jvm).into(),
        }
    }
}

/// The class `dotted` applied to `args`.
fn class(dotted: &str, nullable: Nullability, args: Box<[TypeRef]>) -> TypeRef {
    let (qualifier, name) = match dotted.rsplit_once('.') {
        Some((qualifier, name)) => (qualifier.split('.').map(Name::new).collect(), name),
        None => (Box::default(), dotted),
    };
    TypeRef::Named {
        qualifier,
        name: Name::new(name),
        type_args: args,
        qualifier_args: Box::default(),
        nullable,
    }
}

fn declared_primitive(primitive: vlie_type_model::PrimitiveType) -> PrimitiveType {
    match primitive {
        vlie_type_model::PrimitiveType::Boolean => PrimitiveType::Boolean,
        vlie_type_model::PrimitiveType::Byte => PrimitiveType::Byte,
        vlie_type_model::PrimitiveType::Short => PrimitiveType::Short,
        vlie_type_model::PrimitiveType::Int => PrimitiveType::Int,
        vlie_type_model::PrimitiveType::Long => PrimitiveType::Long,
        vlie_type_model::PrimitiveType::Float => PrimitiveType::Float,
        vlie_type_model::PrimitiveType::Double => PrimitiveType::Double,
        vlie_type_model::PrimitiveType::Char => PrimitiveType::Char,
    }
}
