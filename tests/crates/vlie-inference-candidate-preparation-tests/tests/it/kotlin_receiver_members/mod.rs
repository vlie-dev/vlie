// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_inference_candidate_preparation::kotlin_receiver_members`.

mod converted_parameters;
mod inheritance_and_overrides;
mod override_parameters;

use std::collections::BTreeMap;

use vlie_core::{KotlinVersion, TargetVersions};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::{Candidate, Site};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_receiver_lookup::kotlin_member_signatures::MemberRoot;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{LanguageVersions, TestDb, TypeId};
use vlie_type_model::{Type, TypeArg};

use crate::common::{add_java_lang_stubs, add_kotlin_stdlib_stubs};

pub(super) fn setup_db() -> TestDb {
    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    add_kotlin_stdlib_stubs(&mut db);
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

pub(super) fn root<'a, 'db>(
    tid: TypeId<'db>,
    args: &'a [TypeArg<'db>],
    written: Option<Type<'db>>,
    supers: &[Type<'db>],
) -> MemberRoot<'a, 'db> {
    MemberRoot {
        tid,
        args,
        written,
        supers: supers.into(),
    }
}

pub(super) fn candidate_for<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    site: Site<'db>,
) -> Candidate<'db> {
    let name = ResolvedName::Member {
        owner,
        member_index,
    };
    Candidate::of(ctx, &name, site)
        .unwrap_or_else(|| panic!("expected candidate for ({owner:?}, {member_index})"))
}

pub(super) fn owner_of<'db>(candidate: &Candidate<'db>) -> Option<TypeId<'db>> {
    match candidate.name {
        ResolvedName::Member { owner, .. } => Some(owner),
        _ => None,
    }
}
