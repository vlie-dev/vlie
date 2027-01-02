// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public unit tests for `vlie_type_relations::subtype_checker` LUB (`lub.rs`)
//! and GLB (`glb.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_salsa::{Compilation, CompilationId, Db, DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

mod glb;
mod lub_basic;
mod lub_generics;

// ── Shared helpers ────────────────────────────────────────────────────

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: &[TypeArg<'db>]) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn applied_outer<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Type<'db>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::from(args),
            outer: Some(outer),
        },
        Nullability::NotNull,
    )
}

fn nullable<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    Type::new(db, ty.kind(db).clone(), Nullability::Nullable)
}

fn unknown<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    Type::new(db, ty.kind(db).clone(), Nullability::Unknown)
}

fn make_id<'db>(db: &'db dyn Db, pkg: &str, name: &str) -> TypeId<'db> {
    TypeId::new(db, DeclOrigin::Error, FqName::from_segments(pkg, &[name]))
}

fn infer_var<'db>(db: &'db dyn Db, id: u32) -> Type<'db> {
    Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(id),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    )
}

fn func<'db>(
    db: &'db dyn Db,
    receiver: Option<Type<'db>>,
    params: &[Type<'db>],
    ret: Type<'db>,
    suspend: bool,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Function {
            receiver,
            params: Box::from(params),
            ret,
            suspend,
        },
        Nullability::NotNull,
    )
}

fn permutations<T: Copy>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = Vec::new();
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let head = rest.remove(i);
        for mut tail in permutations(&rest) {
            tail.insert(0, head);
            out.push(tail);
        }
    }
    out
}

fn reading(module: &str, archives: &[&Path]) -> (CompilationId, Compilation) {
    let archives: Vec<PathBuf> = archives.iter().map(|p| p.to_path_buf()).collect();
    (
        CompilationId {
            module: module.into(),
            name: "main".into(),
        },
        Compilation {
            archives: Some(Arc::from(archives)),
            depends_on: Vec::new(),
            platform: None,
            patches: Default::default(),
            ..Compilation::default()
        },
    )
}
