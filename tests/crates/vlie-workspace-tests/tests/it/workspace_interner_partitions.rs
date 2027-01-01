// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;
use vlie_core::{ContentHash, Language};
use vlie_project_model::RepoGroupId;
use vlie_workspace::interner::*;

fn group(name: &str) -> RepoGroupId {
    vlie_project_model::repo_group_id(Path::new(name))
}

#[test]
fn interner_shares_within_partition_and_isolates_across_tenants_and_groups() {
    let interner = ContentInterner::new();
    let p1 = InternerPartition::new(TenantId::LOCAL, group("/repo-a"));
    let p2 = InternerPartition::new(TenantId::new(2), group("/repo-a"));
    let p3 = InternerPartition::new(TenantId::LOCAL, group("/repo-b"));

    let text = "class Shared {}";
    let hash = ContentHash::of(text);

    let e1 = interner.intern(p1, hash, Language::Java, Arc::from(text));
    let e1_again = interner.intern(p1, hash, Language::Java, Arc::from(text));
    assert!(Arc::ptr_eq(&e1, &e1_again));
    assert!(Arc::ptr_eq(&e1.content(), &e1_again.content()));

    let e_kotlin = interner.intern(p1, hash, Language::Kotlin, Arc::from(text));
    assert!(!Arc::ptr_eq(&e1, &e_kotlin));

    let e_tenant = interner.intern(p2, hash, Language::Java, Arc::from(text));
    assert!(!Arc::ptr_eq(&e1, &e_tenant));

    let e_group = interner.intern(p3, hash, Language::Java, Arc::from(text));
    assert!(!Arc::ptr_eq(&e1, &e_group));
}
