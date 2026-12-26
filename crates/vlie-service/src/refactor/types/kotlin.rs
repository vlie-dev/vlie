// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type as a Kotlin type node.

use vlie_common::KotlinVersion;
use vlie_parser::ast::kotlin::make::{
    self, FunctionType, FunctionTypeParameter, Identifier, Projection, TypeSegment,
};
use vlie_parser::ast::kotlin::{KtType, KtTypeProjection};
use vlie_salsa::{Db, SourceFile, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use super::scope::{NameScope, is_anonymous};
use super::{MAX_DEPTH, Unrepresentable};

/// The first language version that writes `T & Any`.
const DEFINITELY_NON_NULL_SINCE: KotlinVersion = KotlinVersion::new(1, 7);

struct Writer<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    names: &'a mut NameScope<'db>,
    depth: usize,
}

/// The Kotlin type node of `ty`.
pub(super) fn write<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    names: &mut NameScope<'db>,
    ty: Type<'db>,
) -> Result<KtType, Unrepresentable> {
    Writer {
        db,
        file,
        names,
        depth: 0,
    }
    .node(ty)
}

impl<'db> Writer<'_, 'db> {
    fn node(&mut self, ty: Type<'db>) -> Result<KtType, Unrepresentable> {
        if self.depth == MAX_DEPTH {
            return Err(Unrepresentable::NotDenotable);
        }
        self.depth += 1;
        let db = self.db;
        // A platform type is written as its nullable form, with the
        // classifier whose members the code could already use.
        let (ty, nullability) = match ty.kind(db) {
            TypeKind::Flexible { lower, .. } => (*lower, Nullability::Nullable),
            _ => (ty, ty.nullability(db)),
        };
        let node = self.non_null(self.kotlin_reading(ty));
        self.depth -= 1;
        let node = node?;
        Ok(if nullability == Nullability::NotNull {
            node
        } else {
            KtType::KtNullableType(make::nullable_type(&node))
        })
    }

    /// The outermost type of `ty` as Kotlin reads it.
    fn kotlin_reading(&self, ty: Type<'db>) -> Type<'db> {
        vlie_infer::type_node_for_kotlin_source(self.db, self.file.file_id(self.db), ty)
    }

    /// `ty`, already read as Kotlin reads it, without its nullability.
    fn non_null(&mut self, ty: Type<'db>) -> Result<KtType, Unrepresentable> {
        let db = self.db;
        if is_anonymous(db, ty.kind(db)) {
            return Err(Unrepresentable::Anonymous);
        }
        match ty.kind(db) {
            TypeKind::Applied { base, args, outer } => self.class(*base, args, *outer),
            TypeKind::Never => self.builtin("Nothing"),
            TypeKind::Unit => self.builtin("Unit"),
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => {
                let receiver = receiver.map(|r| self.node(r)).transpose()?;
                let params = params
                    .iter()
                    .map(|p| self.node(*p))
                    .collect::<Result<Vec<_>, _>>()?;
                let params: Vec<_> = params
                    .iter()
                    .map(|type_| FunctionTypeParameter { name: None, type_ })
                    .collect();
                let result = self.node(*ret)?;
                Ok(KtType::KtFunctionType(make::function_type(FunctionType {
                    suspend: *suspend,
                    receiver: receiver.as_ref(),
                    parameters: &params,
                    result: &result,
                })))
            }
            TypeKind::TypeParam { owner, index } => {
                let name = self.names.type_parameter(*owner, *index)?;
                Ok(KtType::KtUserType(make::simple_type(&identifier(&name)?)))
            }
            TypeKind::Alias { expansion, .. } => self.node(*expansion),
            TypeKind::Intersection(parts) => {
                let version = vlie_salsa::resolve_target_versions(db, self.file.file_id(db)).kotlin;
                match &**parts {
                    &[variable, any]
                        if version >= DEFINITELY_NON_NULL_SINCE
                            && matches!(variable.kind(db), TypeKind::TypeParam { .. })
                            && self
                                .kotlin_reading(any)
                                .is_bare(db, WellKnownType::KotlinAny) =>
                    {
                        let variable = self.non_null(variable)?;
                        let any = self.non_null(self.kotlin_reading(any))?;
                        Ok(KtType::KtDefinitelyNonNullType(
                            make::definitely_non_null_type(&variable, &any),
                        ))
                    }
                    _ => Err(Unrepresentable::Intersection),
                }
            }
            TypeKind::Error
            | TypeKind::Primitive(_)
            | TypeKind::Array(_)
            | TypeKind::Flexible { .. }
            | TypeKind::IntegerLiteral(_)
            | TypeKind::InferVar { .. }
            | TypeKind::Captured { .. } => Err(Unrepresentable::NotDenotable),
        }
    }

    fn builtin(&mut self, name: &str) -> Result<KtType, Unrepresentable> {
        let class =
            vlie_def::kotlin_builtin_type_id_from(self.db, self.file.file_id(self.db), name)
                .ok_or(Unrepresentable::NotDenotable)?;
        self.class(class, &[], None)
    }

    /// `Outer<A>.Inner<B>`, from the outermost class that carries arguments
    /// or encloses an inner class.
    fn class(
        &mut self,
        base: TypeId<'db>,
        args: &[TypeArg<'db>],
        outer: Option<Type<'db>>,
    ) -> Result<KtType, Unrepresentable> {
        let db = self.db;
        let depth = base.fqn_ref(db).class_path.len();
        let mut args = args.to_vec();
        // A raw Java class takes a star for each parameter.
        if args.is_empty() {
            let params = vlie_hir::class_type_params(
                db,
                vlie_def::ClassViewKey::of_file(db, self.file.file_id(db)),
                base,
            );
            args = vec![TypeArg::Star; params.len()];
        }
        let mut levels = vec![(depth.saturating_sub(1), args)];
        let mut outer = outer;
        while let Some(enclosing) = outer {
            let TypeKind::Applied {
                base,
                args,
                outer: next,
            } = enclosing.kind(db)
            else {
                break;
            };
            let index = base.fqn_ref(db).class_path.len().saturating_sub(1);
            levels.push((index, args.to_vec()));
            outer = *next;
        }
        let head = levels.last().map_or(0, |(index, _)| *index);
        let segments = self.names.class_segments(base, head)?;
        let first_class = segments.len() - (depth - head);
        let mut names = Vec::with_capacity(segments.len());
        let mut arguments: Vec<Vec<KtTypeProjection>> = Vec::with_capacity(segments.len());
        for (position, segment) in segments.iter().enumerate() {
            let index = position.checked_sub(first_class).map(|i| i + head);
            names.push(identifier(segment)?);
            let args = levels
                .iter()
                .find(|(level, _)| Some(*level) == index)
                .map_or(&[][..], |(_, args)| args);
            arguments.push(
                args.iter()
                    .map(|arg| self.argument(arg))
                    .collect::<Result<_, _>>()?,
            );
        }
        let mut parts = names
            .iter()
            .zip(&arguments)
            .map(|(name, arguments)| TypeSegment { name, arguments });
        let first = parts.next().ok_or(Unrepresentable::NotDenotable)?;
        let rest: Vec<_> = parts.collect();
        Ok(KtType::KtUserType(make::user_type(first, &rest)))
    }

    fn argument(&mut self, arg: &TypeArg<'db>) -> Result<KtTypeProjection, Unrepresentable> {
        Ok(match arg {
            TypeArg::Invariant(ty) => {
                make::type_projection(Projection::Invariant(&self.node(*ty)?))
            }
            TypeArg::Covariant(ty) => make::type_projection(Projection::Out(&self.node(*ty)?)),
            TypeArg::Contravariant(ty) => make::type_projection(Projection::In(&self.node(*ty)?)),
            TypeArg::Star => make::type_projection(Projection::Star),
        })
    }
}

fn identifier(name: &str) -> Result<Identifier, Unrepresentable> {
    name.parse().map_err(|_| Unrepresentable::InvalidName)
}
