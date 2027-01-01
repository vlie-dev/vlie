// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::class_stub::ClassStub;
use vlie_binary_declarations::kotlin_model::{KotlinConstructor, KotlinFunction, KotlinProperty};
use vlie_metadata_kotlin::kotlin_metadata::descriptors::RelocationMap;
use vlie_metadata_kotlin::kotlin_metadata::reconcile::{
    DiscardedJvmMethod, enrich_constructors_with_relocations, enrich_members_with_relocations,
};

pub(super) fn enrich_members(
    stub: &mut ClassStub,
    functions: &[KotlinFunction],
    props: &[KotlinProperty],
    package: bool,
    discarded: &[DiscardedJvmMethod],
) {
    let mut relocations = RelocationMap::default();
    enrich_members_with_relocations(
        stub,
        functions.to_vec(),
        props.to_vec(),
        package,
        discarded,
        &mut relocations,
    );
}

pub(super) fn enrich_constructors(stub: &mut ClassStub, constructors: Vec<KotlinConstructor>) {
    let mut relocations = RelocationMap::default();
    enrich_constructors_with_relocations(stub, constructors, &mut relocations);
}
