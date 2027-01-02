// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A type as a Java type node (JLS 4).

use std::num::NonZeroUsize;

use rustc_hash::FxHashSet;
use vlie_core::JavaVersion;
use vlie_parse_queries::ast::java::make::{self, Identifier, NameContext, Primitive, TypeSegment};
use vlie_parse_queries::ast::java::{ClassType, Type as Node};
use vlie_salsa::{Db, SourceFile, TypeId, WellKnownType};
use vlie_type_model::{CaptureSite, PrimitiveType, Type, TypeArg, TypeKind};

use super::scope::{NameScope, is_anonymous, is_unresolved};
use super::{MAX_DEPTH, Slot, Unrepresentable};

/// A captured variable whose bound is being written.
type Capture<'db> = (TypeId<'db>, u16, CaptureSite);

struct Writer<'a, 'db> {
    db: &'db dyn Db,
    release: JavaVersion,
    names: &'a mut NameScope<'db>,
    /// The captures whose bounds are being written, which an F-bounded
    /// parameter's capture leads back to.
    captures: Vec<Capture<'db>>,
    depth: usize,
}

/// The Java type node of `ty`.
pub(super) fn write<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    names: &mut NameScope<'db>,
    ty: Type<'db>,
    slot: Slot,
) -> Result<Node, Unrepresentable> {
    let release = vlie_salsa::resolve_target_versions(db, file.file_id(db)).java;
    // The type of `null`, which reading it as Java reads Kotlin's `Nothing?`
    // would turn into `Void`.
    if matches!(ty.kind(db), TypeKind::Never) {
        return Err(Unrepresentable::NotDenotable);
    }
    if slot == Slot::Local && release >= JavaVersion(10) {
        check_denotable(db, ty)?;
        return Ok(Node::VarType(make::var_type()));
    }
    Writer {
        db,
        release,
        names,
        captures: Vec::new(),
        depth: 0,
    }
    .node(ty, false)
}

/// The outermost type of `ty` as Java reads it. A primitive is Java's own
/// type wherever it stands, as an array's element does.
fn java_reading<'db>(db: &'db dyn Db, ty: Type<'db>, reference: bool) -> Type<'db> {
    if matches!(ty.kind(db), TypeKind::Primitive(_)) {
        ty
    } else {
        vlie_inference_bodies::type_node_for_java_source(db, ty, reference)
    }
}

/// Refuses what `var` would declare and no source can name: an intersection,
/// an anonymous class, `void`, an unresolved type or one that only inference
/// denotes (JLS 14.4.1), anywhere in the type. A captured variable is checked
/// through its bounds, whose intersection is javac's own to keep.
fn check_denotable<'db>(db: &'db dyn Db, ty: Type<'db>) -> Result<(), Unrepresentable> {
    let mut pending = vec![(ty, false)];
    let mut captures: FxHashSet<Capture<'db>> = FxHashSet::default();
    while let Some((ty, reference)) = pending.pop() {
        if let TypeKind::Flexible { lower, upper } = ty.kind(db) {
            pending.extend([(*lower, reference), (*upper, reference)]);
            continue;
        }
        let ty = java_reading(db, ty, reference);
        let kind = ty.kind(db);
        if is_anonymous(db, kind) {
            return Err(Unrepresentable::Anonymous);
        }
        match kind {
            TypeKind::Primitive(_) | TypeKind::TypeParam { .. } => {}
            TypeKind::Intersection(_) => return Err(Unrepresentable::Intersection),
            TypeKind::Unit => return Err(Unrepresentable::Void),
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::IntegerLiteral(_)
            | TypeKind::Function { .. }
            | TypeKind::InferVar { .. } => return Err(Unrepresentable::NotDenotable),
            TypeKind::Applied { base, args, outer } => {
                if is_unresolved(db, *base) {
                    return Err(Unrepresentable::NotDenotable);
                }
                pending.extend(args.iter().filter_map(TypeArg::inner).map(|t| (t, true)));
                pending.extend(outer.map(|t| (t, true)));
            }
            TypeKind::Array(element) => pending.push((*element, true)),
            TypeKind::Flexible { lower, upper } => {
                pending.extend([(*lower, reference), (*upper, reference)]);
            }
            TypeKind::Captured {
                owner,
                index,
                lower,
                site,
                ..
            } => {
                if !captures.insert((*owner, *index, *site)) {
                    continue;
                }
                pending.extend(lower.map(|t| (t, true)));
                let upper = ty.captured_upper(db).ok_or(Unrepresentable::NotDenotable)?;
                match upper.kind(db) {
                    TypeKind::Intersection(parts) => {
                        pending.extend(parts.iter().map(|&t| (t, true)));
                    }
                    _ => pending.push((upper, true)),
                }
            }
        }
    }
    Ok(())
}

impl<'db> Writer<'_, 'db> {
    fn node(&mut self, ty: Type<'db>, reference: bool) -> Result<Node, Unrepresentable> {
        if self.depth == MAX_DEPTH {
            return Err(Unrepresentable::NotDenotable);
        }
        self.depth += 1;
        let node = self.kind(java_reading(self.db, ty, reference), reference);
        self.depth -= 1;
        node
    }

    fn kind(&mut self, ty: Type<'db>, reference: bool) -> Result<Node, Unrepresentable> {
        let db = self.db;
        match ty.kind(db) {
            TypeKind::Primitive(primitive) => Ok(Node::PrimitiveType(make::primitive_type(
                primitive_of(*primitive),
            ))),
            TypeKind::Unit => Err(Unrepresentable::Void),
            TypeKind::Applied { base, args, outer } => {
                self.class(*base, args, *outer).map(Node::ClassType)
            }
            TypeKind::Array(element) => {
                let mut element = java_reading(db, *element, true);
                let mut dimensions = NonZeroUsize::MIN;
                while let TypeKind::Array(inner) = element.kind(db) {
                    if dimensions.get() == MAX_DEPTH {
                        return Err(Unrepresentable::NotDenotable);
                    }
                    element = java_reading(db, *inner, true);
                    dimensions = dimensions.saturating_add(1);
                }
                let element = self.node(element, true)?;
                Ok(Node::ArrayType(make::array_type(&element, dimensions)))
            }
            TypeKind::TypeParam { owner, index } => {
                let name = self.names.type_parameter(*owner, *index)?;
                let name = self.identifier(&name, NameContext::Type)?;
                make::simple_type(&name)
                    .map(Node::ClassType)
                    .map_err(|_| Unrepresentable::InvalidName)
            }
            // A captured variable has no name; its erasure is its bound's
            // (JLS 4.6), the leftmost of an intersection.
            TypeKind::Captured {
                owner, index, site, ..
            } => {
                let capture = (*owner, *index, *site);
                if self.captures.contains(&capture) {
                    return self.object();
                }
                let Some(mut bound) = ty.captured_upper(db) else {
                    return self.object();
                };
                if let TypeKind::Intersection(parts) = bound.kind(db)
                    && let Some(&first) = parts.first()
                {
                    bound = first;
                }
                self.captures.push(capture);
                let node = self.node(bound, reference);
                self.captures.pop();
                node
            }
            TypeKind::Flexible { lower, .. } => self.node(*lower, reference),
            TypeKind::Intersection(_) => Err(Unrepresentable::Intersection),
            TypeKind::Error
            | TypeKind::Never
            | TypeKind::IntegerLiteral(_)
            | TypeKind::Function { .. }
            | TypeKind::InferVar { .. } => Err(Unrepresentable::NotDenotable),
        }
    }

    fn object(&mut self) -> Result<Node, Unrepresentable> {
        let object = vlie_declaration_index::resolve_type_id(self.db, "java.lang", "Object")
            .ok_or(Unrepresentable::NotDenotable)?;
        self.class(object, &[], None).map(Node::ClassType)
    }

    /// `Outer<A>.Inner<B>`, from the outermost class that carries arguments
    /// or encloses an inner class.
    fn class(
        &mut self,
        base: TypeId<'db>,
        args: &[TypeArg<'db>],
        outer: Option<Type<'db>>,
    ) -> Result<ClassType, Unrepresentable> {
        let db = self.db;
        // The arguments of each class of the chain, by its index in the path.
        let depth = base.fqn_ref(db).class_path.len();
        let mut levels = vec![(depth.saturating_sub(1), args.to_vec())];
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
        // The segments end with the class path from `head`; any segments
        // before the `depth` class names belong to the package.
        let written_classes = depth - head;
        let first_class = segments.len() - written_classes;
        let first_class_name = segments.len().saturating_sub(depth);
        let mut names = Vec::with_capacity(segments.len());
        let mut arguments = Vec::with_capacity(segments.len());
        for (position, segment) in segments.iter().enumerate() {
            let index = position.checked_sub(first_class).map(|i| i + head);
            let context = if position >= first_class_name {
                NameContext::Type
            } else {
                NameContext::Ordinary
            };
            names.push(self.identifier(segment, context)?);
            let args = levels
                .iter()
                .find(|(level, _)| Some(*level) == index)
                .map_or(&[][..], |(_, args)| args);
            arguments.push(
                args.iter()
                    .map(|arg| self.argument(arg))
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        let mut parts = names
            .iter()
            .zip(&arguments)
            .map(|(name, arguments)| TypeSegment { name, arguments });
        let first = parts.next().ok_or(Unrepresentable::NotDenotable)?;
        let rest: Vec<_> = parts.collect();
        make::class_type(first, &rest).map_err(|_| Unrepresentable::InvalidName)
    }

    fn argument(&mut self, arg: &TypeArg<'db>) -> Result<Node, Unrepresentable> {
        let db = self.db;
        let wildcard = |bound| Node::WildcardType(make::wildcard(bound));
        Ok(match arg {
            TypeArg::Invariant(ty) => {
                if let TypeKind::Captured {
                    owner,
                    index,
                    lower,
                    site,
                    ..
                } = ty.kind(db)
                {
                    return self.captured_argument(*ty, (*owner, *index, *site), *lower);
                }
                self.node(*ty, true)?
            }
            TypeArg::Covariant(ty)
                if java_reading(db, *ty, true).is_bare(db, WellKnownType::JavaLangObject) =>
            {
                wildcard(make::Wildcard::Unbounded)
            }
            TypeArg::Covariant(ty) => wildcard(make::Wildcard::Extends(&self.node(*ty, true)?)),
            TypeArg::Contravariant(ty) => wildcard(make::Wildcard::Super(&self.node(*ty, true)?)),
            TypeArg::Star => wildcard(make::Wildcard::Unbounded),
        })
    }

    /// A capture as a type argument is the wildcard it came from, the one
    /// type that contains it (JLS 4.5.1).
    fn captured_argument(
        &mut self,
        ty: Type<'db>,
        capture: Capture<'db>,
        lower: Option<Type<'db>>,
    ) -> Result<Node, Unrepresentable> {
        let db = self.db;
        let unbounded = || {
            Ok(Node::WildcardType(make::wildcard(
                make::Wildcard::Unbounded,
            )))
        };
        if self.captures.contains(&capture) {
            return unbounded();
        }
        let Some(upper) = ty.captured_upper(db) else {
            return unbounded();
        };
        if lower.is_none()
            && (java_reading(db, upper, true).is_bare(db, WellKnownType::JavaLangObject)
                || matches!(upper.kind(db), TypeKind::Intersection(_)))
        {
            return unbounded();
        }
        self.captures.push(capture);
        let bound = self.node(lower.unwrap_or(upper), true);
        self.captures.pop();
        let bound = bound?;
        let wildcard = match lower {
            Some(_) => make::Wildcard::Super(&bound),
            None => make::Wildcard::Extends(&bound),
        };
        Ok(Node::WildcardType(make::wildcard(wildcard)))
    }

    fn identifier(&self, name: &str, context: NameContext) -> Result<Identifier, Unrepresentable> {
        Identifier::new(name, self.release, context).map_err(|_| Unrepresentable::InvalidName)
    }
}

fn primitive_of(primitive: PrimitiveType) -> Primitive {
    match primitive {
        PrimitiveType::Boolean => Primitive::Boolean,
        PrimitiveType::Byte => Primitive::Byte,
        PrimitiveType::Short => Primitive::Short,
        PrimitiveType::Char => Primitive::Char,
        PrimitiveType::Int => Primitive::Int,
        PrimitiveType::Long => Primitive::Long,
        PrimitiveType::Float => Primitive::Float,
        PrimitiveType::Double => Primitive::Double,
    }
}
