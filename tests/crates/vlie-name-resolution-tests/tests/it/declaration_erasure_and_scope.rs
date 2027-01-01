// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_resolution::resolve::member_shape::ParamKeys;
use smol_str::SmolStr;
use vlie_salsa::TypeId;
use vlie_salsa::{DeclOrigin, TestDb};

// These tests resolve below inference, so resolution reads only written facts.

// ── visible_names_at tests ───────────────────────────────────────────

#[test]
fn a_type_variable_parameter_keys_by_its_erasure_not_its_letter() {
    // JLS §8.4.2: an override's signature is compared against the *erasure*
    // of the inherited one, so a parameter written as a type variable keys as
    // that variable's first bound (or `Object`) — not as the letter, and not
    // as whatever wildcard the two declarations happen to spell.
    //
    // The source and bytecode shape walks each erased on their own, and the
    // bytecode one did not do this: `ESTestCase.assertThat(T, Matcher<? super
    // T>)` (source) and Lucene's inherited `assertThat(T, Matcher<? extends
    // T>)` (bytecode) keyed differently, so neither shadowed the other, both
    // stayed applicable, and neither was more specific — a spurious J11006 on
    // each of elasticsearch's 109,150 call sites. One shared key function now
    // answers for both; this pins what it answers.
    use vlie_declaration_resolution::resolve::member_shape::{Substitution, bytecode_named_key, erased_param_key};
    use vlie_item_tree::{Name, TypeRef};
    let named = |n: &str| TypeRef::named([], Name::new(n));
    let subst = Substitution::default();
    let key = &bytecode_named_key;
    let mode = ParamKeys::Resolved;

    // An unbounded method type parameter erases to `Object`, whatever letter
    // it was written with.
    let t_unbounded: Vec<(&str, &[TypeRef])> = vec![("T", &[])];
    let u_unbounded: Vec<(&str, &[TypeRef])> = vec![("U", &[])];
    assert_eq!(
        erased_param_key(&named("T"), &t_unbounded, &[], &subst, mode, key),
        erased_param_key(&named("U"), &u_unbounded, &[], &subst, mode, key),
    );
    assert_eq!(
        erased_param_key(&named("T"), &t_unbounded, &[], &subst, mode, key).as_str(),
        "java.lang.Object",
    );

    // A bounded one erases to its first bound.
    let bounds = [named("Comparable")];
    let t_bounded: Vec<(&str, &[TypeRef])> = vec![("T", &bounds)];
    assert_eq!(
        erased_param_key(&named("T"), &t_bounded, &[], &subst, mode, key).as_str(),
        "Comparable",
    );

    // A name that is not a type variable of either list keys structurally.
    assert_eq!(
        erased_param_key(&named("Matcher"), &t_unbounded, &[], &subst, mode, key).as_str(),
        "Matcher",
    );
}

#[test]
fn a_class_parameter_keys_by_its_qualified_name() {
    // jackson's `CBORFactory.configure(CBORParser.Feature, boolean)` and the
    // `configure(JsonParser.Feature, boolean)` it inherits name two classes
    // whose simple names agree; keyed by the simple name, the first hid the
    // second, and javac hides only an override (JLS 8.4.8).
    use vlie_declaration_resolution::resolve::member_shape::{Substitution, bytecode_named_key, erased_param_key};
    use vlie_item_tree::{Name, TypeRef};
    let nested =
        |outer: &str| TypeRef::named([Name::new("p"), Name::new(outer)], Name::new("Feature"));
    let subst = Substitution::default();
    let mode = ParamKeys::Resolved;
    let parser = erased_param_key(
        &nested("JsonParser"),
        &[],
        &[],
        &subst,
        mode,
        &bytecode_named_key,
    );
    let cbor = erased_param_key(
        &nested("CBORParser"),
        &[],
        &[],
        &subst,
        mode,
        &bytecode_named_key,
    );
    assert_eq!(parser.as_str(), "p.JsonParser.Feature");
    assert_ne!(parser, cbor);
}

// ── per-scope resolution and enumeration ─────────────────────────────

#[test]
fn cyclic_parent_local_index_in_body_scopes_terminates() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_java("class Host { void f() {} }");
    db.seal_workspace();

    let a = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_salsa::FqName::new(
            SmolStr::new_static(""),
            Box::new([SmolStr::new_static("A")]),
        ),
    );
    let b = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        vlie_salsa::FqName::new(
            SmolStr::new_static(""),
            Box::new([SmolStr::new_static("B")]),
        ),
    );

    // Two-node cycle A -> B -> A must terminate with [B].
    let two_cycle =
        vlie_declaration_resolution::hierarchy::collect_body_scope_chain(
            a,
            |cur| {
                if cur == a { Some(b) } else { Some(a) }
            },
        );
    assert_eq!(two_cycle, vec![b]);

    // Self-cycle A -> A must terminate immediately with [].
    let self_cycle = vlie_declaration_resolution::hierarchy::collect_body_scope_chain(a, |_| Some(a));
    assert!(self_cycle.is_empty());
}
