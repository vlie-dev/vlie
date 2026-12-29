// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type arguments signature help writes in place of a callee's type
//! parameters (REQ-8778): the receiver's for the declaring class's, and the
//! call's written or inferred ones for the method's own. A parameter nothing
//! decides keeps its declared name.

use std::sync::Arc;

use vlie_def::{ClassViewKey, TypeRef};
use vlie_hir::{ExprId, InferenceResult, MemberId};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::render::{TypeArgument, TypeArguments};

/// What the call at the cursor says about its callee's type parameters.
#[derive(Default)]
pub(super) struct Instantiation<'db> {
    /// The type of the receiver, or of the object a constructor call creates.
    pub(super) receiver: Option<Type<'db>>,
    /// The type arguments the call writes, `Box.<String>of(x)`.
    pub(super) written: Box<[TypeRef]>,
    /// The call, and the file it is written in.
    pub(super) call: Option<(SourceFile, ExprId<'db>)>,
    /// What inference found in the body of the call.
    pub(super) inference: Option<Arc<InferenceResult<'db>>>,
    /// What the receiver decides for each extension's type parameters.
    pub(super) extensions: Vec<(MemberId<'db>, Box<[Option<Type<'db>>]>)>,
}

impl<'db> Instantiation<'db> {
    /// The arguments of `member`'s type parameters, `chosen` when it is the
    /// method inference chose.
    pub(super) fn arguments(
        &self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        member: MemberId<'db>,
        chosen: bool,
        kotlin: bool,
    ) -> TypeArguments {
        let mut out = TypeArguments::default();
        if let Some(receiver) = self.receiver {
            class_arguments(db, view, receiver, member.owner, kotlin, &mut out);
        }
        let Some(names) = vlie_infer::method_type_param_names(db, view, member.owner, member.index)
        else {
            return out;
        };
        // The method's own parameters shadow the class's.
        for name in &names {
            out.remove(name);
        }
        if self.written.len() == names.len() {
            for (name, written) in names.into_iter().zip(&self.written) {
                out.insert(name, TypeArgument::written(written, kotlin));
            }
            return out;
        }
        if chosen
            && let Some(inference) = &self.inference
            && let Some((file, call)) = self.call
            && let Some(solved) = vlie_infer::solved_method_type_args(
                db,
                file.file_id(db),
                inference,
                call,
                member.owner,
                member.index,
            )
        {
            for (name, &ty) in names.iter().zip(solved) {
                if let Some(argument) = argument(db, ty, kotlin) {
                    out.insert(name.clone(), argument);
                }
            }
        }
        // Inference solves nothing for a call still missing arguments; an
        // extension's receiver is known already.
        if let Some((_, decided)) = self.extensions.iter().find(|(id, _)| *id == member) {
            for (name, ty) in names.into_iter().zip(decided) {
                if let Some(argument) = ty.and_then(|ty| argument(db, ty, kotlin)) {
                    out.entry(name).or_insert(argument);
                }
            }
        }
        out
    }
}

/// The arguments `receiver` gives the type parameters of `owner`, a class it
/// is or extends, and of the classes enclosing it.
fn class_arguments<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    receiver: Type<'db>,
    owner: TypeId<'db>,
    kotlin: bool,
    out: &mut TypeArguments,
) {
    let is_owner =
        |ty: &Type<'db>| matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == owner);
    let mut level = if is_owner(&receiver) {
        Some(receiver)
    } else {
        vlie_infer::parameterized_supertypes(db, view, receiver)
            .iter()
            .copied()
            .find(is_owner)
    };
    while let Some(ty) = level {
        let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
            break;
        };
        for (param, arg) in vlie_hir::class_type_params(db, view, *base)
            .iter()
            .zip(args)
        {
            // A wildcard or projection names no type to show.
            if let TypeArg::Invariant(arg) = arg
                && let Some(argument) = argument(db, *arg, kotlin)
            {
                out.entry(param.name.to_string()).or_insert(argument);
            }
        }
        level = *outer;
    }
}

/// The arguments `class` gives the type parameters of `owner`, a type it
/// is or extends, as a declaration in `class` writes them.
pub(crate) fn class_arguments_of<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
    owner: TypeId<'db>,
    kotlin: bool,
) -> TypeArguments {
    let mut out = TypeArguments::default();
    let receiver = declared_type(db, view, class);
    class_arguments(db, view, receiver, owner, kotlin, &mut out);
    out
}

/// `class` applied to its own type variables, the type its declaration gives
/// it: the type to read its supertypes' arguments from, because a bare generic
/// class is a raw type, whose supertypes have none (JLS 4.8).
pub(crate) fn declared_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> Type<'db> {
    let own = (0..vlie_hir::class_type_params(db, view, class).len())
        .filter_map(|index| u16::try_from(index).ok())
        .map(|index| {
            let kind = TypeKind::TypeParam {
                owner: class,
                index,
            };
            TypeArg::Invariant(Type::new(db, kind, Nullability::NotNull))
        })
        .collect();
    Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: own,
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// `ty` as signature help writes a type, or `None` for one inference doesn't
/// know.
fn argument<'db>(db: &'db dyn Db, ty: Type<'db>, kotlin: bool) -> Option<TypeArgument> {
    if ty.has_error(db) || matches!(ty.kind(db), TypeKind::Never) {
        return None;
    }
    let text = vlie_infer::TypePrinter::new(db)
        .with_kotlin_style(kotlin)
        .with_max_depth(16)
        .display_type(ty);
    Some(TypeArgument {
        text: if kotlin { text } else { text.replace('!', "") },
        compound: matches!(
            ty.kind(db),
            TypeKind::Function { .. } | TypeKind::Intersection(_)
        ) && ty.nullability(db) != Nullability::Nullable,
    })
}
