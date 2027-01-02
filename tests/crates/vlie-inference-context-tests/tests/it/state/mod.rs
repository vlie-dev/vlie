// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The records a walk keeps: candidates, references, the signatures a
//! refactoring gives, and the facts kept for lowering.

mod candidates;
mod changed_signatures;
mod lowering;

use vlie_declaration_index::resolve_type_id_from;
use vlie_inference_context::InferenceContext;
use vlie_inference_context::state::Declaration;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{Nullability, Type, TypeKind};

use crate::support::{context, kotlin};

/// The class `name` that `ctx` sees in `package`.
fn class_id<'db>(ctx: &InferenceContext<'db>, package: &str, name: &str) -> TypeId<'db> {
    resolve_type_id_from(ctx.db, ctx.file, package, name).expect("a declared class")
}

/// A class of this origin, which need not be declared anywhere.
fn undeclared<'db>(ctx: &InferenceContext<'db>, origin: DeclOrigin, name: &str) -> TypeId<'db> {
    TypeId::new(ctx.db, origin, FqName::from_segments("demo", &[name]))
}

/// The class type of `base` without arguments.
fn class_type<'db>(ctx: &InferenceContext<'db>, base: TypeId<'db>) -> Type<'db> {
    let kind = TypeKind::Applied {
        base,
        args: Box::new([]),
        outer: None,
    };
    Type::new(ctx.db, kind, Nullability::NotNull)
}

/// JLS 15.13.1: a reference whose searches find nothing, or disagree, has no
/// compile-time declaration.
#[test]
fn a_reference_has_a_declaration_only_when_one_method_was_found() {
    let (db, file) = kotlin("class A\nfun f() {}");
    let ctx = context(db.db(), file, 0);
    let owner = class_id(&ctx, "", "A");
    for (declaration, found) in [
        (Declaration::Found(owner, 3), Some((owner, 3))),
        (Declaration::Missing, None),
        (Declaration::Ambiguous, None),
    ] {
        assert_eq!(declaration.found(), found, "{declaration:?}");
    }
}
