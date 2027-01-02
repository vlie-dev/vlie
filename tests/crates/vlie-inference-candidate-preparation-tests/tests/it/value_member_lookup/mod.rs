// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_preparation::value_member_lookup`.

mod fields_and_projections;
mod paths_and_instability;
mod selection_and_visibility;

use std::collections::BTreeMap;

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{FunctionLoc, function_body};
use vlie_inference_context::context::InferenceContext;
use vlie_name_resolution::import_map::file_import_map;
use vlie_salsa::{Db, LanguageVersions, SourceFile, TestDb, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use crate::common::{add_java_lang_stubs, add_kotlin_stdlib_stubs};

pub(super) fn setup_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
    db.add_kotlin(
        "package kotlin.enums\n\
         interface EnumEntries<E> : kotlin.collections.List<E>\n",
    );
    db
}

pub(super) fn set_kotlin_version(db: &mut TestDb, kotlin: KotlinVersion) {
    let versions = TargetVersions {
        kotlin,
        ..Default::default()
    };
    let input = LanguageVersions::new(db.db_mut(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(input);
}

pub(super) fn class_init_ctx<'db>(
    db: &'db dyn Db,
    sf: SourceFile,
    top_level: u32,
) -> InferenceContext<'db> {
    let func = FunctionLoc::class_init(db, sf.file_id(db), ItemLoc::top_level(top_level));
    let bwsm = function_body(db, func);
    let fim = file_import_map(db, sf);
    InferenceContext::new(db, func, bwsm, fim)
}

pub(super) fn applied_with_outer<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: &[TypeArg<'db>],
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer,
        },
        nullability,
    )
}

pub(super) fn base_of<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}
