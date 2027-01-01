// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::Arena;
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use vlie_hir_model::{BodyScopes, ScopeData, ScopeIdx, ScopeKind};

#[test]
fn empty_body_scopes_has_function_root() {
    let scopes: BodyScopes<'_> = BodyScopes::empty();
    let root = scopes.get(scopes.root).expect("the root scope exists");
    assert_eq!(root.kind, ScopeKind::Function);
    assert!(root.parent.is_none());
}

/// An expression looked up in the scopes of another body, as one of a
/// lambda or local class can be, names a scope this tree doesn't have.
#[test]
fn a_scope_of_another_body_is_empty_not_a_panic() {
    let scopes: BodyScopes<'_> = BodyScopes::empty();
    let foreign = ScopeIdx::from_raw(la_arena::RawIdx::from(7));
    assert!(scopes.get(foreign).is_none());
    assert_eq!(scopes.enclosing(foreign).count(), 0);
    assert_eq!(scopes.bindings_named(foreign, "x").count(), 0);
    assert!(!scopes.encloses(scopes.root, foreign));
    assert_eq!(scopes.enclosing(scopes.root).count(), 1);
}

#[test]
fn scope_kind_eq() {
    assert_eq!(ScopeKind::Block, ScopeKind::Block);
    assert_ne!(ScopeKind::Block, ScopeKind::Lambda);
}

#[test]
fn cyclic_parent_scope_terminates() {
    let mut scopes: Arena<ScopeData<'_>> = Arena::new();
    let s0 = scopes.alloc(ScopeData {
        parent: None,
        kind: ScopeKind::Function,
        bindings: SmallVec::new(),
        introduced_by: None,
        declaration_continuation: false,
    });
    let s1 = scopes.alloc(ScopeData {
        parent: Some(s0),
        kind: ScopeKind::Block,
        bindings: SmallVec::new(),
        introduced_by: None,
        declaration_continuation: false,
    });
    scopes[s0].parent = Some(s1);
    let tree = BodyScopes::new(
        scopes,
        FxHashMap::default(),
        FxHashMap::default(),
        s0,
        &Arena::new(),
    );
    assert_eq!(tree.enclosing(s0).count(), 2);
}
