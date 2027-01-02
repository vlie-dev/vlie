// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inherited hierarchy maximality, diamonds, cycles, and `Any` method rules.

use super::*;

// ── Section 3: Inherited hierarchy, maximality, diamonds, cycles, and Any ───

#[test]
fn multi_level_chain_records_only_maximal_override_while_overridden_signatures_includes_all() {
    let (db, file) = setup_kt(
        "open class GrandBase {\n\
             open fun work(x: Int): Any = x\n\
         }\n\
         open class Mid : GrandBase() {\n\
             override fun work(x: Int): Number = x\n\
         }\n\
         class Sub : Mid() {\n\
             override fun work(x: Int): Int = x\n\
         }",
    );
    let db = db.db();
    let (view, sub_id, table) = table_of(db, file, "", "Sub");
    assert!(table.complete);

    let ov = overrides_for(&table, "work");
    assert!(!ov.uncertain);
    assert_eq!(
        ov.overridden.len(),
        1,
        "overrides must keep only the direct maximal declaration (Mid.work)"
    );
    assert_eq!(
        table.inherited[ov.overridden[0]].owner_name(db),
        SmolStr::new_static("Mid")
    );

    let slot = single_slot(&table, "work");
    assert!(slot.declared);
    assert!(!slot.uncertain);
    assert_eq!(slot.members.len(), 1);
    assert_eq!(
        table.inherited[slot.members[0]].owner_name(db),
        SmolStr::new_static("Mid")
    );

    let work_member = declared_member(&table, "work");
    let all_overridden = overridden_signatures(db, view, sub_id, work_member.index);
    let owner_names: Vec<SmolStr> = all_overridden.iter().map(|m| m.owner_name(db)).collect();
    assert_eq!(
        all_overridden.len(),
        2,
        "overridden_signatures must include non-maximal ancestors too: {owner_names:?}"
    );
    assert!(owner_names.contains(&SmolStr::new_static("Mid")));
    assert!(owner_names.contains(&SmolStr::new_static("GrandBase")));

    // Out-of-range member index returns empty without panicking.
    assert!(overridden_signatures(db, view, sub_id, u32::MAX).is_empty());
}

#[test]
fn diamond_interface_deduplicates_top_member_and_hides_overridden_branch() {
    let (db, file) = setup_kt(
        "interface Top {\n\
             fun shared()\n\
             fun overriddenOnLeft()\n\
         }\n\
         interface Left : Top {\n\
             override fun overriddenOnLeft() {}\n\
         }\n\
         interface Right : Top\n\
         class Diamond : Left, Right {\n\
             override fun shared() {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Diamond");
    assert!(table.complete);

    let shared_slot = single_slot(&table, "shared");
    assert!(shared_slot.declared);
    assert!(!shared_slot.uncertain);
    assert_eq!(
        shared_slot.members.len(),
        1,
        "Top.shared reached via both Left and Right must appear once in the slot"
    );
    assert_eq!(
        table.inherited[shared_slot.members[0]].owner_name(db),
        SmolStr::new_static("Top")
    );
    assert_eq!(overrides_for(&table, "shared").overridden.len(), 1);

    let left_slot = single_slot(&table, "overriddenOnLeft");
    assert!(!left_slot.declared);
    assert!(!left_slot.uncertain);
    assert_eq!(
        left_slot.members.len(),
        1,
        "Left.overriddenOnLeft must hide Top.overriddenOnLeft in Diamond's slot"
    );
    assert_eq!(
        table.inherited[left_slot.members[0]].owner_name(db),
        SmolStr::new_static("Left")
    );
    assert!(!table.inherited[left_slot.members[0]].is_abstract);
}

#[test]
fn unrelated_interfaces_with_same_signature_share_one_multi_member_slot() {
    let (db, file) = setup_kt(
        "interface Alpha { fun collide(x: Int) {} }\n\
         interface Beta { fun collide(x: Int) {} }\n\
         class UnresolvedConflict : Alpha, Beta\n\
         class ResolvedConflict : Alpha, Beta {\n\
             override fun collide(x: Int) {}\n\
         }",
    );
    let db = db.db();

    let (_, _, unresolved) = table_of(db, file, "", "UnresolvedConflict");
    assert!(unresolved.complete);
    let slot = single_slot(&unresolved, "collide");
    assert!(!slot.declared);
    assert!(!slot.uncertain);
    assert_eq!(slot.members.len(), 2);
    let owners: Vec<SmolStr> = slot
        .members
        .iter()
        .map(|&p| unresolved.inherited[p].owner_name(db))
        .collect();
    assert!(owners.contains(&SmolStr::new_static("Alpha")));
    assert!(owners.contains(&SmolStr::new_static("Beta")));

    let (_, _, resolved) = table_of(db, file, "", "ResolvedConflict");
    assert!(resolved.complete);
    let r_slot = single_slot(&resolved, "collide");
    assert!(r_slot.declared);
    assert_eq!(r_slot.members.len(), 2);
    let ov = overrides_for(&resolved, "collide");
    assert!(!ov.uncertain);
    assert_eq!(
        ov.overridden.len(),
        2,
        "overriding collide must record both unrelated interface declarations"
    );
}

#[test]
fn cyclic_inheritance_sets_cyclic_and_incomplete_without_hanging() {
    let (db, file) = setup_kt(
        "open class SelfCycle : SelfCycle() {\n\
             fun f() {}\n\
         }\n\
         open class CycleA : CycleB() { open fun a() {} }\n\
         open class CycleB : CycleA() { open fun b() {} }",
    );
    let db = db.db();

    let (_, _, self_table) = table_of(db, file, "", "SelfCycle");
    assert!(self_table.cyclic);
    assert!(!self_table.complete);

    let (_, _, a_table) = table_of(db, file, "", "CycleA");
    assert!(a_table.cyclic);
    assert!(!a_table.complete);

    let (_, _, b_table) = table_of(db, file, "", "CycleB");
    assert!(b_table.cyclic);
    assert!(!b_table.complete);
}

#[test]
fn unresolved_supertype_marks_table_incomplete_and_non_cyclic() {
    let (db, file) = setup_kt(
        "class Orphan : DoesNotExist() {\n\
             override fun m() {}\n\
         }",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Orphan");
    assert!(!table.complete);
    assert!(!table.cyclic);
    assert_eq!(table.declared.len(), 1);
}

#[test]
fn annotation_supertype_marks_all_elements_concrete_and_final() {
    let (db, file) = setup_kt(
        "annotation class MyAnn(val tag: String, val count: Int)\n\
         class AnnUser : MyAnn",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "AnnUser");

    for prop_name in ["tag", "count"] {
        let member = table
            .inherited
            .iter()
            .find(|m| m.name.as_str() == prop_name)
            .unwrap_or_else(|| panic!("expected annotation member `{prop_name}`"));
        assert!(
            !member.is_abstract,
            "annotation element `{prop_name}` must not be abstract"
        );
        assert!(
            member.is_final,
            "annotation element `{prop_name}` must be final"
        );
    }
}

#[test]
fn any_methods_are_always_inherited_and_yield_to_supertype_declarations_in_overrides() {
    let (db, file) = setup_kt(
        "class Plain {\n\
             override fun toString(): String = \"plain\"\n\
             override fun hashCode(): Int = 7\n\
             override fun equals(other: Any?): Boolean = false\n\
         }\n\
         open class BaseWithToString {\n\
             override fun toString(): String = \"base\"\n\
         }\n\
         class SubWithToString : BaseWithToString() {\n\
             override fun toString(): String = \"sub\"\n\
         }",
    );
    let db = db.db();

    let (_, _, plain) = table_of(db, file, "", "Plain");
    assert!(plain.complete);
    for name in ["toString", "hashCode", "equals"] {
        let ov = overrides_for(&plain, name);
        assert_eq!(ov.overridden.len(), 1);
        assert!(
            plain.inherited[ov.overridden[0]].from_any,
            "Plain.{name} must directly override Any.{name}"
        );
        assert!(single_slot(&plain, name).declared);
    }

    let (_, _, sub) = table_of(db, file, "", "SubWithToString");
    let ov = overrides_for(&sub, "toString");
    assert_eq!(ov.overridden.len(), 1);
    let target = &sub.inherited[ov.overridden[0]];
    assert!(
        !target.from_any,
        "Any.toString must stand behind BaseWithToString.toString in overrides"
    );
    assert_eq!(
        target.owner_name(db),
        SmolStr::new_static("BaseWithToString")
    );
}

// ── Section 4: REGRESSION TEST 1 — Re-abstracted `Any` methods ───────────────

#[test]
fn reabstracted_any_methods_on_abstract_base_class_hide_any_in_subclass_slots() {
    let (db, file) = setup_kt(
        "abstract class Base {\n\
             abstract override fun toString(): String\n\
             abstract override fun hashCode(): Int\n\
             abstract override fun equals(other: Any?): Boolean\n\
         }\n\
         class Sub : Base()",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Sub");
    assert!(table.complete);

    for name in ["toString", "hashCode", "equals"] {
        let slot = single_slot(&table, name);
        assert!(!slot.declared);
        assert!(!slot.uncertain);
        assert_eq!(
            slot.members.len(),
            1,
            "re-abstracted Base.{name} must hide Any.{name} in Sub's slot: {slot:?}"
        );
        let sole = &table.inherited[slot.members[0]];
        assert!(!sole.from_any, "Any.{name} must be hidden by Base.{name}");
        assert!(sole.is_abstract, "remaining Base.{name} must be abstract");
        assert!(!sole.in_interface);
        assert_eq!(sole.owner_name(db), SmolStr::new_static("Base"));
    }
}

#[test]
fn abstract_interface_any_declarations_do_not_hide_concrete_any_methods() {
    let (db, file) = setup_kt(
        "interface I {\n\
             override fun toString(): String\n\
             override fun hashCode(): Int\n\
             override fun equals(other: Any?): Boolean\n\
         }\n\
         class Sub : I",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Sub");
    assert!(table.complete);

    for name in ["toString", "hashCode", "equals"] {
        let slot = single_slot(&table, name);
        assert!(!slot.declared);
        assert!(!slot.uncertain);
        assert_eq!(
            slot.members.len(),
            2,
            "abstract interface I.{name} must NOT hide Any.{name}: {slot:?}"
        );
        let has_concrete_any = slot.members.iter().any(|&p| {
            let m = &table.inherited[p];
            m.from_any && !m.is_abstract
        });
        let has_abstract_iface = slot.members.iter().any(|&p| {
            let m = &table.inherited[p];
            !m.from_any && m.in_interface && m.is_abstract && m.owner_name(db) == "I"
        });
        assert!(
            has_concrete_any,
            "concrete Any.{name} must remain available alongside abstract I.{name}"
        );
        assert!(
            has_abstract_iface,
            "abstract I.{name} must also be present in the slot"
        );
    }
}

#[test]
fn concrete_interface_default_any_methods_hide_any_in_subclass_slots() {
    let (db, file) = setup_kt(
        "interface I {\n\
             override fun toString(): String = \"x\"\n\
             override fun hashCode(): Int = 42\n\
             override fun equals(other: Any?): Boolean = false\n\
         }\n\
         class Sub : I",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Sub");
    assert!(table.complete);

    for name in ["toString", "hashCode", "equals"] {
        let slot = single_slot(&table, name);
        assert!(!slot.declared);
        assert!(!slot.uncertain);
        assert_eq!(
            slot.members.len(),
            1,
            "concrete interface default I.{name} must hide Any.{name}: {slot:?}"
        );
        let sole = &table.inherited[slot.members[0]];
        assert!(
            !sole.from_any,
            "Any.{name} must be hidden by concrete I.{name}"
        );
        assert!(sole.in_interface);
        assert!(!sole.is_abstract);
        assert_eq!(sole.owner_name(db), SmolStr::new_static("I"));
    }
}

#[test]
fn mixed_reabstracted_base_class_and_interface_any_methods_interact_correctly() {
    let (db, file) = setup_kt(
        "abstract class AbsBase {\n\
             abstract override fun toString(): String\n\
         }\n\
         interface AbsIface {\n\
             override fun toString(): String\n\
         }\n\
         interface ConcreteIface {\n\
             override fun toString(): String = \"iface\"\n\
         }\n\
         class SubWithConcreteIface : AbsBase(), ConcreteIface\n\
         class SubWithAbsIface : AbsBase(), AbsIface",
    );
    let db = db.db();

    let (_, _, concrete_mix) = table_of(db, file, "", "SubWithConcreteIface");
    let slot = single_slot(&concrete_mix, "toString");
    assert_eq!(slot.members.len(), 2);
    assert!(
        slot.members
            .iter()
            .all(|&p| !concrete_mix.inherited[p].from_any),
        "Any.toString must be hidden when both AbsBase and ConcreteIface declare toString"
    );
    assert!(
        slot.members
            .iter()
            .any(|&p| concrete_mix.inherited[p].owner_name(db) == "AbsBase"
                && concrete_mix.inherited[p].is_abstract)
    );
    assert!(
        slot.members.iter().any(
            |&p| concrete_mix.inherited[p].owner_name(db) == "ConcreteIface"
                && !concrete_mix.inherited[p].is_abstract
        )
    );

    let (_, _, abs_mix) = table_of(db, file, "", "SubWithAbsIface");
    let abs_slot = single_slot(&abs_mix, "toString");
    assert_eq!(abs_slot.members.len(), 2);
    assert!(
        abs_slot
            .members
            .iter()
            .all(|&p| !abs_mix.inherited[p].from_any && abs_mix.inherited[p].is_abstract),
        "AbsBase hides Any.toString while AbsIface stays alongside AbsBase as abstract"
    );
}
