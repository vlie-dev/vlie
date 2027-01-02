// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests for `vlie_type_hierarchy::qualified_anonymous` with a
//! mock `BodyInferenceProvider` registered via `inventory`.

use parking_lot::Mutex;
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_hir_queries::FunctionLoc;
use vlie_item_tree::MemberItem;
use vlie_name_resolution::{Namespace, ResolvedName, WrittenFacts};
use vlie_salsa::{Db, FqName, SourceFile, TestDb, TypeId};
use vlie_test_mocks::body_inference::{
    ConfiguredAnonSupertype, FunctionLocKey, clear_anonymous_supertypes,
    configurable_anonymous_supertype_provider, set_anonymous_supertypes,
};
use vlie_test_support as _;
use vlie_type_hierarchy::qualified_anonymous::{
    resolve_callee_in_body, resolve_name_in_body, resolve_name_in_body_any,
};
use vlie_type_hierarchy::supertypes::{
    SignatureScope, SignatureTypeName, body_class_signature_name, direct_supertypes,
    supertypes_resolved,
};

inventory::submit! {
    configurable_anonymous_supertype_provider()
}

fn resolve_fqn<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    package: &str,
    class_path: &[&str],
) -> Option<TypeId<'db>> {
    let (&first, rest) = class_path.split_first()?;
    let mut current = resolve_type_id_in_view(db, view, package, first)?;
    for seg in rest {
        current = vlie_declaration_index::declared_nested_type_id_in(db, view, current, seg)?;
    }
    Some(current)
}

fn find_inner_method<'db>(db: &'db dyn Db, sf: SourceFile, name: &str) -> FunctionLoc<'db> {
    vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|&f| {
            f.inner_step(db).is_some()
                && vlie_hir_queries::inner_member_item(db, f)
                    .is_some_and(|m| matches!(m, MemberItem::Method(m) if m.name.as_str() == name))
        })
        .unwrap_or_else(|| panic!("inner method `{name}` not found"))
}

fn find_top_method<'db>(db: &'db dyn Db, sf: SourceFile, name: &str) -> FunctionLoc<'db> {
    let tree = vlie_item_tree::queries::item_tree(db, sf);
    vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|&f| {
            f.inner_step(db).is_none()
                && f.item_loc(db).is_some_and(|loc| {
                    matches!(
                        (
                            vlie_declaration_index::navigate_class_item(tree, loc),
                            f.owner(db),
                        ),
                        (Some(cls), vlie_hir_queries::BodyOwner::Member(idx))
                            if matches!(
                                cls.members.get(idx as usize),
                                Some(MemberItem::Method(m)) if m.name.as_str() == name
                            )
                    )
                })
        })
        .unwrap_or_else(|| panic!("top method `{name}` not found"))
}

fn set_creator_anon<'db>(
    db: &'db dyn Db,
    creator: FunctionLoc<'db>,
    anon_index: u32,
    package: &str,
    class_path: &[&str],
) {
    set_anonymous_supertypes(vec![ConfiguredAnonSupertype {
        creator: FunctionLocKey::of(db, creator),
        anon_index,
        package: package.to_owned(),
        class_path: class_path.iter().map(|s| (*s).to_owned()).collect(),
    }]);
}

/// Serializes access to the process-wide `vlie_test_mocks::body_inference`
/// anonymous-supertype registry across tests in this isolated binary.
static SERIAL: Mutex<()> = Mutex::new(());

struct ClearOnDrop;

impl Drop for ClearOnDrop {
    fn drop(&mut self) {
        clear_anonymous_supertypes();
    }
}

#[test]
fn non_qualified_body_falls_back_to_name_resolution_unchanged() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    clear_anonymous_supertypes();

    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Base { int x; void ping() {} }\n\
         class Use {\n\
             void f() {\n\
                 new Base() {\n\
                     void run() { int y = x; ping(); }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let run = find_inner_method(db, sf, "run");
    let bwsm = vlie_hir_queries::function_body(db, run);

    let vals = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "x",
        Namespace::Value,
        &WrittenFacts,
    );
    assert_eq!(vals.len(), 1);
    let callees = resolve_callee_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "ping",
        &WrittenFacts,
    );
    assert_eq!(callees.len(), 1);
}

#[test]
fn qualified_anonymous_resolves_inherited_values_methods_types_and_respects_namespaces() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Outer {\n\
             class Inner {\n\
                 int inheritedField;\n\
                 private int hiddenField;\n\
                 void inheritedMethod() {}\n\
                 private void hiddenMethod() {}\n\
                 class SuperNested {}\n\
                 private class SecretNested {}\n\
             }\n\
         }\n\
         class Use {\n\
             void m(Outer o) {\n\
                 o.new Inner() {\n\
                     class OwnNested {}\n\
                     void run() {\n\
                         int localVar = 1;\n\
                     }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = find_top_method(db.db(), sf, "m");
    set_creator_anon(db.db(), creator, 0, "p", &["Outer", "Inner"]);

    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let inner_tid = resolve_fqn(db, view, "p", &["Outer", "Inner"]).expect("Outer.Inner");
    let super_nested =
        resolve_fqn(db, view, "p", &["Outer", "Inner", "SuperNested"]).expect("SuperNested");
    let run = find_inner_method(db, sf, "run");
    let bwsm = vlie_hir_queries::function_body(db, run);

    // Value namespace finds visible inherited field, hides private field, ignores nested classes.
    let field_vis = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "inheritedField",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(matches!(
        field_vis.as_slice(),
        [ResolvedName::Member { owner, .. }] if *owner == inner_tid
    ));

    let hidden_vis = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "hiddenField",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(hidden_vis.is_empty());

    let hidden_any = resolve_name_in_body_any(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "hiddenField",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(matches!(
        hidden_any.as_slice(),
        [ResolvedName::Member { owner, .. }] if *owner == inner_tid
    ));

    for nested in ["OwnNested", "SuperNested"] {
        let as_val = resolve_name_in_body(
            db,
            &fim,
            run,
            &bwsm,
            bwsm.scopes.root,
            nested,
            Namespace::Value,
            &WrittenFacts,
        );
        assert!(as_val.is_empty(), "{nested} must not resolve in Value ns");

        let as_type = resolve_name_in_body(
            db,
            &fim,
            run,
            &bwsm,
            bwsm.scopes.root,
            nested,
            Namespace::Type,
            &WrittenFacts,
        );
        assert!(
            matches!(as_type.as_slice(), [ResolvedName::Type(_)]),
            "{nested} must resolve in Type ns, got {as_type:?}"
        );
    }

    let super_nested_res = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "SuperNested",
        Namespace::Type,
        &WrittenFacts,
    );
    assert_eq!(
        super_nested_res.as_slice(),
        &[ResolvedName::Type(super_nested)]
    );

    // Private inherited member type is inaccessible.
    let secret_res = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "SecretNested",
        Namespace::Type,
        &WrittenFacts,
    );
    assert!(secret_res.is_empty());

    // Callee lookup finds inherited visible method, omits private method.
    let callee = resolve_callee_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "inheritedMethod",
        &WrittenFacts,
    );
    assert!(matches!(
        callee.as_slice(),
        [ResolvedName::Member { owner, .. }] if *owner == inner_tid
    ));
    let hidden_callee = resolve_callee_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "hiddenMethod",
        &WrittenFacts,
    );
    assert!(hidden_callee.is_empty());

    // Namespace::Both resolves both inherited field and inherited nested type.
    let both_type = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "SuperNested",
        Namespace::Both,
        &WrittenFacts,
    );
    assert_eq!(both_type.as_slice(), &[ResolvedName::Type(super_nested)]);
    let both_field = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "inheritedField",
        Namespace::Both,
        &WrittenFacts,
    );
    assert!(matches!(
        both_field.as_slice(),
        [ResolvedName::Member { owner, .. }] if *owner == inner_tid
    ));
}

#[test]
fn qualified_anonymous_own_field_hides_inherited_and_own_method_merges_overloads() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Outer {\n\
             class Inner {\n\
                 int val;\n\
                 void over(int a) {}\n\
             }\n\
         }\n\
         class Use {\n\
             void m(Outer o) {\n\
                 int captured = 42;\n\
                 o.new Inner() {\n\
                     int val;\n\
                     void over(String s) {}\n\
                     void run() {\n\
                         int a = val;\n\
                         int b = captured;\n\
                     }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = find_top_method(db.db(), sf, "m");
    set_creator_anon(db.db(), creator, 0, "p", &["Outer", "Inner"]);

    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let inner_tid = resolve_fqn(db, view, "p", &["Outer", "Inner"]).expect("Outer.Inner");
    let run = find_inner_method(db, sf, "run");
    let bwsm = vlie_hir_queries::function_body(db, run);

    // Own field hides inherited field (JLS 8.3).
    let val_res = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "val",
        Namespace::Value,
        &WrittenFacts,
    );
    assert_eq!(val_res.len(), 1);
    assert!(matches!(
        val_res[0],
        ResolvedName::Member { owner, .. } if owner != inner_tid
    ));

    // Own overloaded method merges with inherited overload.
    let over_res = resolve_callee_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "over",
        &WrittenFacts,
    );
    assert_eq!(over_res.len(), 2);
    assert!(
        over_res
            .iter()
            .any(|r| matches!(r, ResolvedName::Member { owner, .. } if *owner == inner_tid))
    );
    assert!(
        over_res
            .iter()
            .any(|r| matches!(r, ResolvedName::Member { owner, .. } if *owner != inner_tid))
    );

    // Captured local in declaring method resolves when not shadowed by member.
    let cap_res = resolve_name_in_body(
        db,
        &fim,
        run,
        &bwsm,
        bwsm.scopes.root,
        "captured",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(matches!(
        cap_res.as_slice(),
        [ResolvedName::Captured { .. }]
    ));
}

#[test]
fn nested_anonymous_and_local_inside_qualified_anonymous_inherit_deep_members() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Outer {\n\
             class Inner {\n\
                 class Deep {\n\
                     int deepField;\n\
                     void ping() {}\n\
                 }\n\
             }\n\
         }\n\
         class Use {\n\
             void f(Outer outer) {\n\
                 outer.new Inner() {\n\
                     void run() {\n\
                         new Deep() {\n\
                             void call1() { ping(); }\n\
                         };\n\
                         class Sub extends Deep {\n\
                             void call2() { ping(); }\n\
                         }\n\
                     }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = find_top_method(db.db(), sf, "f");
    set_creator_anon(db.db(), creator, 0, "p", &["Outer", "Inner"]);

    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let deep_tid = resolve_fqn(db, view, "p", &["Outer", "Inner", "Deep"]).expect("Deep");
    let run = find_inner_method(db, sf, "run");
    let run_body = vlie_hir_queries::function_body(db, run);
    let nested_anon = vlie_hir_queries::anonymous_class_type_id(db, run, 0);
    let local_sub = vlie_hir_queries::local_class_type_id(db, &run_body.body, run, 0).expect("Sub");

    assert!(direct_supertypes(db, view, nested_anon).contains(&deep_tid));
    assert!(supertypes_resolved(db, view, nested_anon));
    assert!(direct_supertypes(db, view, local_sub).contains(&deep_tid));
    assert!(supertypes_resolved(db, view, local_sub));

    for method in ["call1", "call2"] {
        let f = find_inner_method(db, sf, method);
        let bwsm = vlie_hir_queries::function_body(db, f);
        let resolved =
            resolve_callee_in_body(db, &fim, f, &bwsm, bwsm.scopes.root, "ping", &WrittenFacts);
        assert!(
            resolved.iter().any(|r| matches!(
                r,
                ResolvedName::Member { owner, .. } if *owner == deep_tid
            )),
            "{method} should inherit Deep.ping(), got {resolved:?}"
        );
    }
}

#[test]
fn local_class_in_creator_shadows_inherited_member_type_of_enclosing_qualified_anonymous() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Outer {\n\
             class Inner {\n\
                 class Shared {}\n\
             }\n\
         }\n\
         class Base {}\n\
         class Use {\n\
             void f(Outer outer) {\n\
                 outer.new Inner() {\n\
                     void middle() {\n\
                         class Shared {}\n\
                         new Base() {\n\
                             void innermost() {\n\
                                 Shared s = null;\n\
                             }\n\
                         };\n\
                     }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = find_top_method(db.db(), sf, "f");
    set_creator_anon(db.db(), creator, 0, "p", &["Outer", "Inner"]);

    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let middle = find_inner_method(db, sf, "middle");
    let middle_body = vlie_hir_queries::function_body(db, middle);
    let local_shared =
        vlie_hir_queries::local_class_type_id(db, &middle_body.body, middle, 0).expect("Shared");
    let outer_shared =
        resolve_fqn(db, view, "p", &["Outer", "Inner", "Shared"]).expect("Outer.Inner.Shared");
    let innermost = find_inner_method(db, sf, "innermost");
    let inner_body = vlie_hir_queries::function_body(db, innermost);

    // Regression: `Shared` declared locally in `middle()` must shadow
    // `Outer.Inner.Shared` inherited by the enclosing qualified anonymous class.
    let resolved = resolve_name_in_body(
        db,
        &fim,
        innermost,
        &inner_body,
        inner_body.scopes.root,
        "Shared",
        Namespace::Type,
        &WrittenFacts,
    );
    assert_eq!(
        resolved.as_slice(),
        &[ResolvedName::Type(local_shared)],
        "local Shared in middle() must shadow Outer.Inner.Shared ({outer_shared:?})"
    );
}

#[test]
fn cross_package_qualified_anonymous_hides_package_private_member_type() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    let mut db = TestDb::new();
    db.add_java(
        "package lib;\n\
         public class Outer {\n\
             public class Inner {\n\
                 class PkgNested {}\n\
                 public class PubNested {}\n\
             }\n\
         }\n",
    );
    let (sf, file) = db.add_java(
        "package app;\n\
         import lib.Outer;\n\
         class Use {\n\
             void f(Outer o) {\n\
                 o.new Inner() {\n\
                     void run() {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let creator = find_top_method(db.db(), sf, "f");
    set_creator_anon(db.db(), creator, 0, "lib", &["Outer", "Inner"]);

    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let func = vlie_hir_queries::file_functions(db, sf)
        .into_iter()
        .find(|f| f.inner_class(db).is_none())
        .expect("Use.f");
    let anon = vlie_hir_queries::anonymous_class_type_id(db, func, 0);
    let pub_nested = resolve_fqn(db, view, "lib", &["Outer", "Inner", "PubNested"]).unwrap();

    assert!(
        body_class_signature_name(db, view, &fim, anon, SignatureScope::Members, "PkgNested")
            .is_none(),
        "package-private member type from another package must not be inherited"
    );
    assert!(matches!(
        body_class_signature_name(db, view, &fim, anon, SignatureScope::Members, "PubNested"),
        Some(SignatureTypeName::Class(tid)) if tid == pub_nested
    ));
}

#[test]
fn local_subclass_hiding_field_in_qualified_anonymous_stops_walk() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Outer {\n\
             class Inner {\n\
                 int x;\n\
             }\n\
         }\n\
         class Use {\n\
             void f(Outer o) {\n\
                 o.new Inner() {\n\
                     private int x;\n\
                     void run() {\n\
                         class Sub {\n\
                             void check() {}\n\
                         }\n\
                     }\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());
    let creator = find_top_method(db.db(), sf, "f");
    set_creator_anon(db.db(), creator, 0, "p", &["Outer", "Inner"]);

    let db = db.db();
    let fim = vlie_name_resolution::file_import_map(db, sf);
    let check = find_inner_method(db, sf, "check");
    let bwsm = vlie_hir_queries::function_body(db, check);

    // Enclosing anonymous class declares `private int x`, which is visible to
    // its nested local class `Sub` and hides `Inner.x`.
    let res = resolve_name_in_body(
        db,
        &fim,
        check,
        &bwsm,
        bwsm.scopes.root,
        "x",
        Namespace::Value,
        &WrittenFacts,
    );
    let view = ClassViewKey::of_file(db, file);
    let inner_tid = resolve_fqn(db, view, "p", &["Outer", "Inner"]).unwrap();
    assert_eq!(res.len(), 1);
    assert!(matches!(
        res[0],
        ResolvedName::Member { owner, .. } if owner != inner_tid
    ));
    let _ = FqName::from_segments("p", &["Outer"]);
}

#[test]
fn distinct_creators_in_same_file_do_not_alias_qualified_anonymous_supertypes() {
    let _guard = SERIAL.lock();
    let _clear = ClearOnDrop;
    let (mut db, sf) = TestDb::single_java(
        "package p;\n\
         class Outer {\n\
             class Alpha { int alphaField; }\n\
             class Beta { int betaField; }\n\
         }\n\
         class Use {\n\
             void first(Outer o) {\n\
                 o.new Alpha() {\n\
                     void runFirst() {}\n\
                 };\n\
             }\n\
             void second(Outer o) {\n\
                 o.new Beta() {\n\
                     void runSecond() {}\n\
                 };\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let file = sf.file_id(db);
    let view = ClassViewKey::of_file(db, file);
    let first_creator = find_top_method(db, sf, "first");
    let second_creator = find_top_method(db, sf, "second");
    set_anonymous_supertypes(vec![
        ConfiguredAnonSupertype {
            creator: FunctionLocKey::of(db, first_creator),
            anon_index: 0,
            package: "p".to_owned(),
            class_path: vec!["Outer".to_owned(), "Alpha".to_owned()],
        },
        ConfiguredAnonSupertype {
            creator: FunctionLocKey::of(db, second_creator),
            anon_index: 0,
            package: "p".to_owned(),
            class_path: vec!["Outer".to_owned(), "Beta".to_owned()],
        },
    ]);

    let fim = vlie_name_resolution::file_import_map(db, sf);
    let alpha_tid = resolve_fqn(db, view, "p", &["Outer", "Alpha"]).expect("Alpha");
    let beta_tid = resolve_fqn(db, view, "p", &["Outer", "Beta"]).expect("Beta");

    let run_first = find_inner_method(db, sf, "runFirst");
    let body_first = vlie_hir_queries::function_body(db, run_first);
    let res_first = resolve_name_in_body(
        db,
        &fim,
        run_first,
        &body_first,
        body_first.scopes.root,
        "alphaField",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(matches!(
        res_first.as_slice(),
        [ResolvedName::Member { owner, .. }] if *owner == alpha_tid
    ));
    assert!(
        resolve_name_in_body(
            db,
            &fim,
            run_first,
            &body_first,
            body_first.scopes.root,
            "betaField",
            Namespace::Value,
            &WrittenFacts,
        )
        .is_empty()
    );

    let run_second = find_inner_method(db, sf, "runSecond");
    let body_second = vlie_hir_queries::function_body(db, run_second);
    let res_second = resolve_name_in_body(
        db,
        &fim,
        run_second,
        &body_second,
        body_second.scopes.root,
        "betaField",
        Namespace::Value,
        &WrittenFacts,
    );
    assert!(matches!(
        res_second.as_slice(),
        [ResolvedName::Member { owner, .. }] if *owner == beta_tid
    ));
    assert!(
        resolve_name_in_body(
            db,
            &fim,
            run_second,
            &body_second,
            body_second.scopes.root,
            "alphaField",
            Namespace::Value,
            &WrittenFacts,
        )
        .is_empty()
    );
}
