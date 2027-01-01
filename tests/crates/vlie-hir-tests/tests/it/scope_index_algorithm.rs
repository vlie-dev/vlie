// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::Arena;
use smol_str::SmolStr;
use vlie_hir_model::ScopeKind;
use vlie_hir_model::scope_index::ScopeIndex;
use vlie_hir_model::{Binding, BindingId, ScopeData, ScopeIdx};

fn scope<'db>(parent: Option<ScopeIdx<'db>>, bindings: &[BindingId<'db>]) -> ScopeData<'db> {
    ScopeData {
        parent,
        kind: ScopeKind::Block,
        bindings: bindings.iter().copied().collect(),
        introduced_by: None,
        declaration_continuation: false,
    }
}

fn binding<'db>(bindings: &mut Arena<Binding<'db>>, name: &str) -> BindingId<'db> {
    bindings.alloc(Binding {
        name: SmolStr::new(name),
        is_mutable: false,
        annotations: Box::new([]),
    })
}

/// A use finds the nearest declaration of its name around it, and only
/// those: a sibling's declaration is never in scope (JLS 6.3).
#[test]
fn nearest_enclosing_declaration_wins_and_siblings_are_apart() {
    let mut bindings = Arena::new();
    let outer_x = binding(&mut bindings, "x");
    let inner_x = binding(&mut bindings, "x");
    let sibling_y = binding(&mut bindings, "y");
    let mut scopes = Arena::new();
    let root = scopes.alloc(scope(None, &[outer_x]));
    let left = scopes.alloc(scope(Some(root), &[sibling_y]));
    let right = scopes.alloc(scope(Some(root), &[inner_x]));
    let deep = scopes.alloc(scope(Some(right), &[]));
    let index = ScopeIndex::new(&scopes, &bindings);

    let found = |at, name| -> Vec<BindingId<'_>> {
        index.bindings_named(at, name).map(|(_, b)| b).collect()
    };
    assert_eq!(found(deep, "x"), [inner_x, outer_x]);
    assert_eq!(found(left, "x"), [outer_x]);
    assert_eq!(found(deep, "y"), []);
    assert_eq!(found(left, "y"), [sibling_y]);
    assert_eq!(found(root, "z"), []);
}

/// The last of two same-named bindings of one scope is the one found.
#[test]
fn later_binding_of_one_scope_shadows_an_earlier_one() {
    let mut bindings = Arena::new();
    let first = binding(&mut bindings, "it");
    let second = binding(&mut bindings, "it");
    let mut scopes = Arena::new();
    let root = scopes.alloc(scope(None, &[first, second]));
    let index = ScopeIndex::new(&scopes, &bindings);
    let found: Vec<_> = index.bindings_named(root, "it").collect();
    assert_eq!(found, [(root, second)]);
}

/// A child allocated before the parent it was moved under, as lowering
/// does for a switch group's locals, is still found inside that parent.
#[test]
fn reparented_scope_is_enclosed_by_its_new_parent() {
    let mut bindings = Arena::new();
    let a = binding(&mut bindings, "a");
    let mut scopes = Arena::new();
    let root = scopes.alloc(scope(None, &[]));
    let child = scopes.alloc(scope(Some(root), &[]));
    let parent = scopes.alloc(scope(Some(root), &[a]));
    scopes[child].parent = Some(parent);
    let index = ScopeIndex::new(&scopes, &bindings);
    assert!(index.encloses(parent, child));
    assert!(!index.encloses(child, parent));
    assert_eq!(
        index.bindings_named(child, "a").collect::<Vec<_>>(),
        [(parent, a)]
    );
}

/// A chain of declarations as deep as a long Java block finds every
/// name, and a name declared after a use's scope is not in scope there.
#[test]
fn deep_declaration_chain_resolves_every_name() {
    const DEPTH: usize = 10_000;
    let mut bindings = Arena::new();
    let mut scopes = Arena::new();
    let mut parent = scopes.alloc(scope(None, &[]));
    let mut chain = Vec::new();
    for i in 0..DEPTH {
        let b = binding(&mut bindings, &format!("x{i}"));
        parent = scopes.alloc(scope(Some(parent), &[b]));
        chain.push((parent, b));
    }
    let index = ScopeIndex::new(&scopes, &bindings);
    let (deepest, _) = chain[DEPTH - 1];
    for (i, &(declaring, b)) in chain.iter().enumerate() {
        let name = format!("x{i}");
        assert_eq!(
            index.bindings_named(deepest, &name).collect::<Vec<_>>(),
            [(declaring, b)],
            "name: {name}"
        );
    }
    let (middle, _) = chain[DEPTH / 2];
    let later = format!("x{}", DEPTH / 2 + 1);
    assert_eq!(index.bindings_named(middle, &later).count(), 0);
}

/// A raw index is meaningful only with its own body's arena (REQ-9107).
#[test]
fn overlapping_indices_are_relative_to_their_own_tree() {
    let mut bindings = Arena::new();
    let a = binding(&mut bindings, "a");
    let b = binding(&mut bindings, "b");
    let mut left = Arena::new();
    let mut right = Arena::new();
    let l = left.alloc(scope(None, &[a]));
    let r = right.alloc(scope(None, &[b]));
    assert_eq!(l, r);
    let left = ScopeIndex::new(&left, &bindings);
    let right = ScopeIndex::new(&right, &bindings);
    assert_eq!(left.bindings_named(l, "a").next(), Some((l, a)));
    assert_eq!(right.bindings_named(r, "b").next(), Some((r, b)));
    assert_eq!(right.bindings_named(r, "a").next(), None);
}

#[test]
fn out_of_bounds_scope_finds_nothing() {
    let mut bindings = Arena::new();
    let a = binding(&mut bindings, "a");
    let mut scopes = Arena::new();
    scopes.alloc(scope(None, &[a]));
    let index = ScopeIndex::new(&scopes, &bindings);
    let foreign = ScopeIdx::from_raw(la_arena::RawIdx::from(7));
    assert_eq!(index.bindings_named(foreign, "a").count(), 0);
    assert_eq!(index.lambda_scopes(foreign).count(), 0);
    assert_eq!(index.block_scope(foreign), None);
}

/// The lambdas around a scope are found past any chain of declarations
/// between them, nearest first, and the nearest block past the pattern
/// and declaration scopes inside it.
#[test]
fn lambdas_and_blocks_are_found_past_the_scopes_between() {
    const DEPTH: usize = 1_000;
    let bindings = Arena::new();
    let mut scopes = Arena::new();
    let kinded = |parent, kind| ScopeData {
        kind,
        ..scope(Some(parent), &[])
    };
    let root = scopes.alloc(scope(None, &[]));
    let outer = scopes.alloc(kinded(root, ScopeKind::Lambda));
    let mut parent = outer;
    for _ in 0..DEPTH {
        parent = scopes.alloc(kinded(parent, ScopeKind::Declaration));
    }
    let inner = scopes.alloc(kinded(parent, ScopeKind::Lambda));
    let block = scopes.alloc(kinded(inner, ScopeKind::Block));
    let continuation = scopes.alloc(ScopeData {
        declaration_continuation: true,
        ..kinded(block, ScopeKind::Block)
    });
    let mut deepest = continuation;
    for _ in 0..DEPTH {
        deepest = scopes.alloc(kinded(deepest, ScopeKind::Pattern));
    }
    let index = ScopeIndex::new(&scopes, &bindings);
    assert_eq!(
        index.lambda_scopes(deepest).collect::<Vec<_>>(),
        [inner, outer]
    );
    assert_eq!(index.lambda_scopes(parent).collect::<Vec<_>>(), [outer]);
    assert_eq!(index.lambda_scopes(root).count(), 0);
    assert_eq!(index.block_scope(deepest), Some(block));
    assert_eq!(index.block_scope(continuation), Some(block));
    assert_eq!(index.block_scope(parent), Some(outer));
}
