// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use la_arena::Arena;
use smol_str::SmolStr;
use vlie_hir_queries::{Binding, Pat};

use vlie_cfg_model::builder::walk_pat_bindings;
use vlie_hir_queries::BindingId;

fn bind<'db>(bindings: &mut Arena<Binding<'db>>, name: &str) -> BindingId<'db> {
    bindings.alloc(Binding {
        name: SmolStr::new(name),
        is_mutable: false,
        annotations: Box::new([]),
    })
}

#[test]
fn deeply_nested_destructure_collects_bindings_in_source_order() {
    const DEPTH: usize = 20_000;
    let mut pats = Arena::new();
    let mut bindings = Arena::new();
    let mut expected = Vec::new();
    // Innermost pattern first; each level is `Destructure[Bind(b_i), inner]`
    // so bindings appear outermost-first in source order.
    let mut inner = pats.alloc(Pat::Wild);
    let mut levels = Vec::new();
    for _ in 0..DEPTH {
        let b = bind(&mut bindings, "x");
        let leaf = pats.alloc(Pat::Bind {
            binding: b,
            subpat: None,
        });
        inner = pats.alloc(Pat::Destructure {
            type_ref: None,
            fields: Box::new([leaf, inner]),
        });
        levels.push(b);
    }
    expected.extend(levels.iter().rev().copied());

    let mut got = Vec::new();
    walk_pat_bindings(&pats, inner, &mut |b| got.push(b));
    assert_eq!(got, expected);
}

#[test]
fn or_pattern_collects_first_alternative_only() {
    let mut pats = Arena::new();
    let mut bindings = Arena::new();
    let a = bind(&mut bindings, "a");
    let b = bind(&mut bindings, "b");
    let pa = pats.alloc(Pat::Bind {
        binding: a,
        subpat: None,
    });
    let pb = pats.alloc(Pat::Bind {
        binding: b,
        subpat: None,
    });
    let or = pats.alloc(Pat::Or(Box::new([pa, pb])));
    let mut got = Vec::new();
    walk_pat_bindings(&pats, or, &mut |x| got.push(x));
    assert_eq!(got, vec![a]);
}
