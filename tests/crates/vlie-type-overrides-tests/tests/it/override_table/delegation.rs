// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `by`-delegation override table tests.

use super::*;

// ── Section 7: Kotlin `by`-delegation (`delegated.rs`) ───────────────────────

#[test]
fn single_delegated_interface_generates_concrete_override_members_and_marks_slots_declared() {
    let (db, file) = setup_kt(
        "interface Service {\n\
             fun start(port: Int): Boolean\n\
             fun stop()\n\
             val label: String\n\
         }\n\
         class Wrapper(s: Service) : Service by s {\n\
             fun ownHelper() {}\n\
         }",
    );
    let db = db.db();
    let (_, wrapper_id, table) = table_of(db, file, "", "Wrapper");

    assert!(table.complete);
    assert_eq!(table.declared.len(), 1);
    assert_eq!(table.delegated.len(), 3);

    for name in ["start", "stop", "label"] {
        let d = delegated_by(&table, name);
        assert_eq!(d.member.owner, wrapper_id);
        assert!(d.member.index >= table.declared.len() as u32);
        assert!(d.member.is_override);
        assert!(!d.member.is_abstract);
        assert!(!d.member.in_interface);
        assert!(!d.ambiguous);
        assert!(!d.uncertain);

        let slot = single_slot(&table, name);
        assert!(
            slot.declared,
            "delegated member `{name}` must mark its inherited slot declared"
        );
        assert!(!slot.uncertain);
    }

    let d_label = delegated_by(&table, "label");
    assert!(d_label.member.property && !d_label.member.is_var);
}

#[test]
fn generic_delegated_interface_substitutes_type_arguments_and_deduplicates_super_interfaces() {
    let (db, file) = setup_kt(
        "interface Top<T> {\n\
             fun get(): T\n\
             fun describe(): String\n\
         }\n\
         interface Mid<U> : Top<U> {\n\
             override fun describe(): String = \"mid\"\n\
             fun put(value: U)\n\
         }\n\
         class StrImpl(m: Mid<String>) : Mid<String> by m",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "StrImpl");

    assert!(table.complete);
    assert_eq!(
        table.delegated.len(),
        3,
        "Mid.describe overrides Top.describe so only get, describe, put are delegated"
    );
    assert!(table.delegated.iter().all(|d| !d.ambiguous && !d.uncertain));

    let d_get = delegated_by(&table, "get");
    assert!(
        d_get
            .member
            .ty
            .is_some_and(|t| t.is_bare(db, WellKnownType::KotlinString)),
        "delegated Top<String>.get() must carry substituted return type String"
    );

    let d_put = delegated_by(&table, "put");
    assert!(
        d_put.member.parameters[0]
            .ty
            .is_some_and(|t| t.is_bare(db, WellKnownType::KotlinString)),
        "delegated Mid<String>.put(U) must carry substituted parameter type String"
    );
}

#[test]
fn delegation_skips_own_overrides_any_redeclarations_and_java_default_methods() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JDel {\n\
               void mustDelegate();\n\
               default void javaDefault() {}\n\
           }"],
        "interface KDel {\n\
             fun overriddenOwn()\n\
             fun delegatedOnly()\n\
             override fun toString(): String\n\
             override fun hashCode(): Int\n\
             override fun equals(other: Any?): Boolean\n\
         }\n\
         class Holder(k: KDel, j: j.JDel) : KDel by k, j.JDel by j {\n\
             override fun overriddenOwn() {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, kt_file, "", "Holder");

    assert!(table.complete);
    let delegated_names: Vec<&str> = table
        .delegated
        .iter()
        .map(|d| d.member.name.as_str())
        .collect();
    assert!(delegated_names.contains(&"delegatedOnly"));
    assert!(delegated_names.contains(&"mustDelegate"));
    assert!(
        !delegated_names.contains(&"overriddenOwn"),
        "own override must suppress delegated generation"
    );
    assert!(
        !delegated_names.contains(&"javaDefault"),
        "Java default methods must not be delegated"
    );
    for any_name in ["toString", "hashCode", "equals"] {
        assert!(
            !delegated_names.contains(&any_name),
            "redeclared Any.{any_name} in delegated interface must not be delegated"
        );
    }
    assert_eq!(table.delegated.len(), 2);
}

#[test]
fn two_delegated_interfaces_mark_conflict_ambiguous_until_overridden_by_class() {
    let (db, file) = setup_kt(
        "interface Left { fun run(x: Int); fun onlyLeft() }\n\
         interface Right { fun run(x: Int); fun onlyRight() }\n\
         class Ambiguous(l: Left, r: Right) : Left by l, Right by r\n\
         class Disambiguated(l: Left, r: Right) : Left by l, Right by r {\n\
             override fun run(x: Int) {}\n\
         }",
    );
    let db = db.db();

    let (_, _, amb) = table_of(db, file, "", "Ambiguous");
    assert!(amb.complete);
    let d_run = delegated_by(&amb, "run");
    assert!(d_run.ambiguous);
    assert!(!d_run.uncertain);
    assert!(!delegated_by(&amb, "onlyLeft").ambiguous);
    assert!(!delegated_by(&amb, "onlyRight").ambiguous);
    assert_eq!(amb.delegated.len(), 3);

    let (_, _, disamb) = table_of(db, file, "", "Disambiguated");
    assert!(disamb.complete);
    assert!(
        disamb
            .delegated
            .iter()
            .all(|d| d.member.name.as_str() != "run"),
        "explicit override fun run must suppress delegated conflict"
    );
    assert_eq!(disamb.delegated.len(), 2);
    assert_eq!(overrides_for(&disamb, "run").overridden.len(), 2);
}

#[test]
fn unresolved_delegated_interface_marks_table_incomplete() {
    let (db, file) = setup_kt("class Broken(m: MissingIface) : MissingIface by m");
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Broken");
    assert!(!table.complete);
    assert!(table.delegated.is_empty());
}

#[test]
fn delegated_unresolved_overload_marks_both_delegates_uncertain_and_propagates_via_supertype_members()
 {
    let (db, file) = setup_kt(
        "interface A { fun m(x: Missing) }\n\
         interface B { fun m(x: String) }\n\
         open class Base(a: A, b: B) : A by a, B by b\n\
         class Sub(a: A, b: B) : Base(a, b)",
    );
    let db = db.db();
    let (view, base_id, base_table) = table_of(db, file, "", "Base");

    assert_eq!(base_table.delegated.len(), 2);
    assert!(
        base_table
            .delegated
            .iter()
            .all(|d| d.uncertain && !d.ambiguous),
        "undecided signature comparison between delegated A.m(Missing) and B.m(String) must mark both uncertain: {:?}",
        base_table.delegated
    );

    let base_super = resolved_supertype_members(db, view, bare_applied(db, base_id));
    assert!(base_super.is_complete());
    assert_eq!(base_super.uncertain_members().len(), 2);
    assert_eq!(base_super.members().len(), 2);

    // Non-Applied type passed to resolved_supertype_members returns empty & incomplete.
    let err_super = resolved_supertype_members(db, view, Type::new_error(db));
    assert!(!err_super.is_complete());
    assert!(err_super.members().is_empty());
    assert!(err_super.uncertain_members().is_empty());

    let unit_super = resolved_supertype_members(db, view, Type::new_unit(db));
    assert!(!unit_super.is_complete());
    assert!(unit_super.members().is_empty());

    let (_, _, sub_table) = table_of(db, file, "", "Sub");
    let sub_slots = slots_for(&sub_table, "m");
    assert!(!sub_slots.is_empty());
    assert!(
        sub_slots.iter().all(|s| s.uncertain),
        "uncertain delegated members inherited from Base must mark Sub's slots uncertain"
    );
}

#[test]
fn subclass_of_delegating_class_inherits_concrete_delegated_implementation() {
    let (db, file) = setup_kt(
        "interface Work {\n\
             fun execute(x: Int): String\n\
         }\n\
         open class Base(w: Work) : Work by w {\n\
             fun helper() {}\n\
         }\n\
         class Sub(w: Work) : Base(w)",
    );
    let db = db.db();
    let (view, base_id, _) = table_of(db, file, "", "Base");

    let base_super = resolved_supertype_members(db, view, bare_applied(db, base_id));
    assert!(base_super.is_complete());
    assert!(base_super.uncertain_members().is_empty());
    assert!(
        base_super
            .members()
            .iter()
            .any(|m| m.name.as_str() == "execute" && !m.is_abstract && m.owner == base_id),
        "resolved_supertype_members must expose Base's delegated concrete execute()"
    );
    assert!(
        base_super
            .members()
            .iter()
            .any(|m| m.name.as_str() == "helper" && m.owner == base_id)
    );

    let (_, _, sub_table) = table_of(db, file, "", "Sub");
    assert!(sub_table.complete);
    let slot = single_slot(&sub_table, "execute");
    assert_eq!(
        slot.members.len(),
        1,
        "Base's delegated execute() must hide Work's abstract execute() in Sub's slot"
    );
    let winner = &sub_table.inherited[slot.members[0]];
    assert_eq!(winner.owner, base_id);
    assert!(!winner.is_abstract);
}

#[test]
fn replaced_by_delegation_identifies_superclass_members_overridden_via_delegation() {
    let (db, file) = setup_kt(
        "interface I {\n\
             fun shared()\n\
             fun overriddenByOwn()\n\
         }\n\
         open class Base {\n\
             open fun shared() {}\n\
             open fun overriddenByOwn() {}\n\
             open fun untouched() {}\n\
         }\n\
         open class Unrelated {\n\
             open fun shared() {}\n\
         }\n\
         class PlainSub : Base() {\n\
             override fun shared() {}\n\
         }\n\
         class DelegatingSub(i: I) : Base(), I by i {\n\
             override fun overriddenByOwn() {}\n\
         }",
    );
    let db = db.db();
    let (view, base_id, base_table) = table_of(db, file, "", "Base");
    let (_, i_id, i_table) = table_of(db, file, "", "I");
    let (_, unrelated_id, unrelated_table) = table_of(db, file, "", "Unrelated");
    let plain_id = resolve(db, view, "", "PlainSub");
    let delegating_id = resolve(db, view, "", "DelegatingSub");

    let base_shared = (base_id, declared_member(&base_table, "shared").index);
    let base_own = (
        base_id,
        declared_member(&base_table, "overriddenByOwn").index,
    );
    let base_untouched = (base_id, declared_member(&base_table, "untouched").index);
    let iface_shared = (i_id, declared_member(&i_table, "shared").index);
    let unrelated_shared = (
        unrelated_id,
        declared_member(&unrelated_table, "shared").index,
    );

    assert!(
        !replaced_by_delegation(db, view, plain_id, base_shared),
        "class without delegated interfaces never replaces by delegation"
    );
    assert!(
        replaced_by_delegation(db, view, delegating_id, base_shared),
        "DelegatingSub replaces Base.shared via I by i"
    );
    assert!(
        !replaced_by_delegation(db, view, delegating_id, base_own),
        "explicit override fun overriddenByOwn is not replaced by delegation"
    );
    assert!(
        !replaced_by_delegation(db, view, delegating_id, base_untouched),
        "Base.untouched is not matched by any delegated member"
    );
    assert!(
        !replaced_by_delegation(db, view, delegating_id, iface_shared),
        "replaced_by_delegation only reports superclass replacements, not interface declarations"
    );
    assert!(
        !replaced_by_delegation(db, view, delegating_id, unrelated_shared),
        "Unrelated is not a superclass of DelegatingSub"
    );
}
