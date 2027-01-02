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

#[test]
fn removing_inactive_scope_bindings_rebuilds_lookup_without_mutating_original() {
    use vlie_hir_model::lower::LoweringCtx;
    use vlie_hir_model::{Binding, Expr, FunctionLoc};
    use vlie_salsa::VlieDatabase;
    let db = VlieDatabase::new();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, vlie_core::FileId::new(1)));
    let binding = |name: &str| Binding {
        name: name.into(),
        is_mutable: false,
        annotations: Box::new([]),
    };
    let outer = ctx.alloc_binding(binding("x"), None, None);
    let resource_scope = ctx.push_scope(ScopeKind::TryResource);
    let resource = ctx.alloc_binding(binding("x"), None, None);
    let use_expr = ctx.alloc_expr(Expr::LocalRef(resource), None);
    let lowered = ctx.finish(Box::new([]), Some(use_expr));
    let scopes = &lowered.scopes;
    assert_eq!(scopes.local_named(use_expr, "x"), Some(resource));
    assert!(scopes.is_try_resource(resource));
    assert!(!scopes.is_try_resource(outer));
    assert!(scopes.strictly_encloses(scopes.root, resource_scope));
    assert!(!scopes.strictly_encloses(resource_scope, resource_scope));
    let invalid = ScopeIdx::from_raw(la_arena::RawIdx::from(99));
    let filtered = scopes.without_bindings_of(&[resource_scope, invalid], &lowered.body.bindings);
    assert_eq!(filtered.local_named(use_expr, "x"), Some(outer));
    assert_eq!(filtered.scope_of(use_expr), resource_scope);
    assert!(!filtered.is_try_resource(resource));
    assert_eq!(scopes.local_named(use_expr, "x"), Some(resource));
    assert!(scopes.is_try_resource(resource));
    let unchanged = scopes.without_bindings_of(&[invalid], &lowered.body.bindings);
    assert!(unchanged == *scopes);
}

#[test]
fn local_function_is_visible_to_calls_but_not_variable_lookup() {
    use vlie_hir_model::lower::LoweringCtx;
    use vlie_hir_model::{Binding, Expr, FunctionLoc};
    let db = vlie_salsa::VlieDatabase::new();
    let mut ctx = LoweringCtx::new(&db, FunctionLoc::script(&db, vlie_core::FileId::new(1)));
    let binding = || Binding {
        name: "f".into(),
        is_mutable: false,
        annotations: Box::new([]),
    };
    let var = ctx.alloc_binding(binding(), None, None);
    let inner = ctx.push_scope(ScopeKind::Block);
    let function = ctx.alloc_binding(binding(), None, None);
    let use_expr = ctx.alloc_expr(Expr::Missing, None);
    let mut lowered = ctx.finish(Box::new([]), Some(use_expr));
    lowered.scopes.local_functions.insert(function);
    assert!(lowered.scopes.is_local_function(function));
    assert!(!lowered.scopes.is_local_function(var));
    assert_eq!(
        lowered
            .scopes
            .bindings_named(inner, "f")
            .map(|(_, b)| b)
            .collect::<Vec<_>>(),
        [function, var]
    );
    assert_eq!(
        lowered
            .scopes
            .variables_named(inner, "f")
            .map(|(_, b)| b)
            .collect::<Vec<_>>(),
        [var]
    );
    assert_eq!(lowered.scopes.local_named(use_expr, "f"), Some(var));
}
