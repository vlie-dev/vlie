// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type arguments signature help writes in place of a callee's type
//! parameters (REQ-8778): the receiver's for the declaring class's, and the
//! call's written or inferred ones for the method's own. A parameter nothing
//! decides keeps its declared name.

use vlie_def::{ClassViewKey, TypeRef};
use vlie_hir::MemberId;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::hover::{TypeArguments, type_ref_text};
use crate::navigation::type_decl;

/// What the call at the cursor says about its callee's type parameters.
#[derive(Default)]
pub(super) struct Instantiation<'db> {
    /// The type of the receiver, or of the object a constructor call creates.
    pub(super) receiver: Option<Type<'db>>,
    /// The type arguments the call writes, `Box.<String>of(x)`.
    pub(super) written: Box<[TypeRef]>,
    /// The type arguments inference solved for the method it chose.
    pub(super) inferred: Option<Box<[Type<'db>]>>,
    /// The file the call is written in.
    pub(super) file: Option<SourceFile>,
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
                out.insert(name, type_ref_text(written, kotlin));
            }
            return out;
        }
        if chosen
            && let Some(inferred) = self.inferred.as_deref()
            && inferred.len() == names.len()
        {
            for (name, &ty) in names.iter().zip(inferred) {
                if let Some(text) = text(db, ty, kotlin) {
                    out.insert(name.clone(), text);
                }
            }
        }
        // Inference solves nothing for a call still missing arguments; an
        // extension's receiver is known already.
        let from_receiver = self.extension_arguments(db, view, member, &names);
        for (name, ty) in names.into_iter().zip(from_receiver) {
            if let Some(text) = ty.and_then(|ty| text(db, ty, kotlin)) {
                out.entry(name).or_insert(text);
            }
        }
        out
    }

    fn extension_arguments(
        &self,
        db: &'db dyn Db,
        view: ClassViewKey<'db>,
        member: MemberId<'db>,
        names: &[String],
    ) -> Vec<Option<Type<'db>>> {
        let (Some(receiver), Some(file)) = (self.receiver, self.file) else {
            return Vec::new();
        };
        let (declaring, declared) = match super::extension_receiver(db, member) {
            Some((declaring, declared, _)) => (declaring, declared),
            None => {
                let decl = type_decl(db, view, member.owner);
                let Some(declared) = decl.kotlin_receiver_type(member.index) else {
                    return Vec::new();
                };
                (file, declared)
            }
        };
        vlie_infer::receiver_type_arguments(
            db,
            &vlie_resolve::file_import_map(db, declaring),
            &declared,
            receiver,
            member.owner,
            member.index,
            names,
        )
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
                && let Some(text) = text(db, *arg, kotlin)
            {
                out.entry(param.name.to_string()).or_insert(text);
            }
        }
        level = *outer;
    }
}

/// `ty` as signature help writes a type, or `None` for one inference doesn't
/// know.
fn text<'db>(db: &'db dyn Db, ty: Type<'db>, kotlin: bool) -> Option<String> {
    if ty.has_error(db) || matches!(ty.kind(db), TypeKind::Never) {
        return None;
    }
    let text = vlie_infer::TypePrinter::new(db)
        .with_kotlin_style(kotlin)
        .with_max_depth(16)
        .display_type(ty);
    // Declared types show no platform marker either.
    Some(
        if ty.nullability(db) == Nullability::Unknown || text.contains('!') {
            text.replace('!', "")
        } else {
            text
        },
    )
}
