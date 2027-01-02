// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional hierarchy, slot, delegation, and incremental recomputation invariants.

use super::*;

// ── Section 10: Additional hierarchy, slot, and delegation invariants ────────

#[test]
fn slot_uncertainty_propagates_from_unrelated_unresolved_inherited_overload() {
    let (db, file) = setup_kt(
        "interface Known {\n\
             fun op(x: String)\n\
         }\n\
         interface Broken {\n\
             fun op(x: MissingType)\n\
         }\n\
         class Sub : Known, Broken",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Sub");

    let op_slots = slots_for(&table, "op");
    assert_eq!(op_slots.len(), 2);
    assert!(
        op_slots.iter().all(|s| s.uncertain),
        "each slot of `op` must be marked uncertain when another inherited overload has an unresolved parameter: {op_slots:?}"
    );
}

#[test]
fn generic_supertype_chain_substitutes_parameters_across_multiple_levels() {
    let (db, file) = setup_kt(
        "interface Repo<K, V> {\n\
             fun find(key: K): V?\n\
             fun save(key: K, value: V)\n\
         }\n\
         abstract class StringKeyRepo<V> : Repo<String, V> {\n\
             override fun find(key: String): V? = null\n\
         }\n\
         class IntRepo : StringKeyRepo<Int>() {\n\
             override fun find(key: String): Int? = 1\n\
             override fun save(key: String, value: Int) {}\n\
         }",
    );
    let db = db.db();
    let (view, repo_id, table) = table_of(db, file, "", "IntRepo");
    assert!(table.complete);

    let find_ov = overrides_for(&table, "find");
    assert_eq!(find_ov.overridden.len(), 1);
    assert_eq!(
        table.inherited[find_ov.overridden[0]].owner_name(db),
        SmolStr::new_static("StringKeyRepo")
    );
    let save_ov = overrides_for(&table, "save");
    assert_eq!(save_ov.overridden.len(), 1);
    assert_eq!(
        table.inherited[save_ov.overridden[0]].owner_name(db),
        SmolStr::new_static("Repo")
    );

    let mut comparer = Comparer::new(db, view, repo_id);
    assert!(comparer.conforms(
        declared_member(&table, "find"),
        &table.inherited[find_ov.overridden[0]]
    ));

    // overridden_signatures on IntRepo.find sees both StringKeyRepo.find and Repo.find.
    let all_find = overridden_signatures(db, view, repo_id, declared_member(&table, "find").index);
    assert_eq!(all_find.len(), 2);
}

#[test]
fn delegated_member_through_generic_supertype_and_resolved_supertype_members_arguments() {
    let (db, file) = setup_kt(
        "interface Producer<out T> {\n\
             fun produce(): T\n\
         }\n\
         open class GenericDelegator<E>(p: Producer<E>) : Producer<E> by p\n\
         class StringDelegator(p: Producer<String>) : GenericDelegator<String>(p)",
    );
    let db = db.db();
    let (view, delegator_id, _) = table_of(db, file, "", "GenericDelegator");
    let string_id = kotlin_builtin_type_id_in_view(db, view, "String").expect("String builtin");
    let string_ty = bare_applied(db, string_id);
    let delegator_of_string = Type::new(
        db,
        TypeKind::Applied {
            base: delegator_id,
            args: Box::new([TypeArg::Invariant(string_ty)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    let resolved = resolved_supertype_members(db, view, delegator_of_string);
    assert!(resolved.is_complete());
    assert!(resolved.uncertain_members().is_empty());
    let produce = resolved
        .members()
        .iter()
        .find(|m| m.name.as_str() == "produce")
        .expect("delegated produce() on GenericDelegator<String>");
    assert!(
        produce
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinString)),
        "resolved_supertype_members must substitute E -> String in delegated produce()"
    );

    let (_, _, sub_table) = table_of(db, file, "", "StringDelegator");
    assert!(sub_table.complete);
    let slot = single_slot(&sub_table, "produce");
    assert_eq!(slot.members.len(), 1);
    assert_eq!(sub_table.inherited[slot.members[0]].owner, delegator_id);
    assert!(!sub_table.inherited[slot.members[0]].is_abstract);
}

#[test]
fn generic_property_overrides_and_type_parameter_bounds_on_properties() {
    let (db, file) = setup_kt(
        "interface Bound\n\
         interface OtherBound\n\
         interface PropBase {\n\
             val <T : Bound> T.boundedVal: T\n\
             var <T : Bound> T.boundedVar: T\n\
             val <T : Bound> T.wrongBoundVal: T\n\
         }\n\
         class PropSub : PropBase {\n\
             override val <U : Bound> U.boundedVal: U get() = this\n\
             override var <U : Bound> U.boundedVar: U\n\
                 get() = this\n\
                 set(v) {}\n\
             val <U : OtherBound> U.wrongBoundVal: U get() = this\n\
         }",
    );
    let db = db.db();
    let (view, sub_id, table) = table_of(db, file, "", "PropSub");
    let mut comparer = Comparer::new(db, view, sub_id);

    let val_ov = overrides_for(&table, "boundedVal");
    assert_eq!(val_ov.overridden.len(), 1);
    assert!(!val_ov.uncertain);
    assert!(comparer.conforms(
        declared_member(&table, "boundedVal"),
        &table.inherited[val_ov.overridden[0]]
    ));

    let var_ov = overrides_for(&table, "boundedVar");
    assert_eq!(var_ov.overridden.len(), 1);
    assert!(comparer.same_type(
        declared_member(&table, "boundedVar"),
        &table.inherited[var_ov.overridden[0]]
    ));

    let wrong_ov = overrides_for(&table, "wrongBoundVal");
    assert!(wrong_ov.overridden.is_empty());
    assert!(!wrong_ov.uncertain);
}

#[test]
fn kotlin_object_and_companion_object_override_tables_work_as_ordinary_classes() {
    let (db, file) = setup_kt(
        "interface Greeter {\n\
             fun greet(name: String): String\n\
         }\n\
         object SingletonGreeter : Greeter {\n\
             override fun greet(name: String): String = name\n\
         }\n\
         class Host {\n\
             companion object : Greeter {\n\
                 override fun greet(name: String): String = name\n\
             }\n\
         }",
    );
    let db = db.db();
    let (view, _, singleton) = table_of(db, file, "", "SingletonGreeter");
    assert!(singleton.complete);
    assert_eq!(overrides_for(&singleton, "greet").overridden.len(), 1);
    assert!(single_slot(&singleton, "greet").declared);

    let host_id = resolve(db, view, "", "Host");
    let comp_id = declared_nested_type_id_in(db, view, host_id, "Companion").expect("Companion");
    let comp_table = override_table(db, view, comp_id);
    assert!(comp_table.complete);
    assert_eq!(overrides_for(&comp_table, "greet").overridden.len(), 1);
    assert!(single_slot(&comp_table, "greet").declared);
}

#[test]
fn interface_delegating_chain_with_unknown_super_interface_overload_clears_complete() {
    let (db, file) = setup_kt(
        "interface Top {\n\
             fun handle(x: String)\n\
         }\n\
         interface Sub : Top {\n\
             fun handle(x: MissingArg)\n\
         }\n\
         class Delegator(s: Sub) : Sub by s",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Delegator");
    assert!(
        !table.complete,
        "undecided override comparison inside a delegated interface hierarchy must clear complete"
    );
}

#[test]
fn three_delegated_interfaces_propagate_unknown_duplicates_before_and_after_ambiguous_match() {
    let (db, file) = setup_kt(
        "interface KnownA { fun m(x: String) }\n\
         interface UnknownB { fun m(x: Missing) }\n\
         interface KnownC { fun m(x: String) }\n\
         // Order 1: KnownA, UnknownB, KnownC -> KnownC matches KnownA while UnknownB is already uncertain.\n\
         class OrderKUK(a: KnownA, b: UnknownB, c: KnownC) : KnownA by a, UnknownB by b, KnownC by c\n\
         // Order 2: UnknownB, KnownA, KnownC -> KnownC sees UnknownB (unknown_duplicates) before matching KnownA.\n\
         class OrderUKK(b: UnknownB, a: KnownA, c: KnownC) : UnknownB by b, KnownA by a, KnownC by c",
    );
    let db = db.db();

    let (_, _, kuk) = table_of(db, file, "", "OrderKUK");
    assert_eq!(kuk.delegated.len(), 2);
    assert!(
        kuk.delegated.iter().any(|d| d.ambiguous && d.uncertain),
        "KnownA/KnownC duplicate must be both ambiguous and uncertain in OrderKUK: {:?}",
        kuk.delegated
    );
    assert!(
        kuk.delegated.iter().all(|d| d.uncertain),
        "all delegated m entries in OrderKUK must be marked uncertain: {:?}",
        kuk.delegated
    );

    let (_, _, ukk) = table_of(db, file, "", "OrderUKK");
    assert_eq!(ukk.delegated.len(), 2);
    assert!(
        ukk.delegated.iter().any(|d| d.ambiguous && d.uncertain),
        "KnownC hitting UnknownB then matching KnownA must mark duplicate ambiguous and uncertain: {:?}",
        ukk.delegated
    );
    assert!(
        ukk.delegated.iter().all(|d| d.uncertain),
        "unknown_duplicates entry (UnknownB) must also stay marked uncertain in OrderUKK: {:?}",
        ukk.delegated
    );
}

#[test]
fn delegated_interface_preserves_properties_extensions_suspend_and_generic_methods() {
    let (db, file) = setup_kt(
        "interface Rich {\n\
             val readOnly: Int\n\
             var mutableVal: String\n\
             fun String.ext(n: Int): Boolean\n\
             suspend fun asyncFetch(id: Long): String\n\
             fun <T : Number> transform(x: T): T\n\
         }\n\
         class RichDelegate(r: Rich) : Rich by r",
    );
    let db = db.db();
    let (_, delegate_id, table) = table_of(db, file, "", "RichDelegate");
    assert!(table.complete);
    assert_eq!(table.delegated.len(), 5);
    assert!(table.delegated.iter().all(|d| !d.ambiguous && !d.uncertain));

    let ro = delegated_by(&table, "readOnly");
    assert!(ro.member.property && !ro.member.is_var && !ro.member.is_abstract);
    assert_eq!(ro.member.owner, delegate_id);

    let mv = delegated_by(&table, "mutableVal");
    assert!(mv.member.property && mv.member.is_var && !mv.member.is_abstract);

    let ext = delegated_by(&table, "ext");
    assert!(!ext.member.property && ext.member.extension && ext.member.receivers.len() == 1);
    assert_eq!(ext.member.parameters.len(), 1);

    let af = delegated_by(&table, "asyncFetch");
    assert!(af.member.suspend && !af.member.is_abstract && af.member.is_override);

    let tr = delegated_by(&table, "transform");
    assert!(!tr.member.is_abstract && tr.member.parameters.len() == 1);
    assert!(single_slot(&table, "transform").declared);
}

#[test]
fn kotlin_interface_extending_java_interface_delegates_abstract_and_kotlin_overridden_defaults() {
    let (db, kt_file) = setup_java_and_kt(
        &["package j;\n\
           public interface JBase {\n\
               void javaAbstract();\n\
               default void javaDefault() {}\n\
           }"],
        "interface KThin : j.JBase\n\
         interface KOverridesDefault : j.JBase {\n\
             override fun javaDefault() {}\n\
         }\n\
         class ThinWrapper(w: KThin) : KThin by w\n\
         class OverrideWrapper(w: KOverridesDefault) : KOverridesDefault by w",
    );
    let db = db.db();

    let (_, _, thin) = table_of(db, kt_file, "", "ThinWrapper");
    assert!(thin.complete);
    let thin_names: Vec<&str> = thin
        .delegated
        .iter()
        .map(|d| d.member.name.as_str())
        .collect();
    assert_eq!(
        thin_names,
        vec!["javaAbstract"],
        "inherited Java default method must not be delegated through KThin"
    );

    let (_, _, overridden) = table_of(db, kt_file, "", "OverrideWrapper");
    assert!(overridden.complete);
    let ov_names: Vec<&str> = overridden
        .delegated
        .iter()
        .map(|d| d.member.name.as_str())
        .collect();
    assert!(ov_names.contains(&"javaAbstract"));
    assert!(
        ov_names.contains(&"javaDefault"),
        "Kotlin override of Java default method replaces it with a Kotlin interface member that IS delegated"
    );
    assert_eq!(ov_names.len(), 2);
}

#[test]
fn overridden_signatures_on_java_leaf_includes_both_java_intermediary_and_kotlin_root() {
    let (db, kt_file) = setup_java_and_kt(
        &[
            "package p;\n\
             public abstract class JMid implements KRoot {\n\
                 @Override public void accept(String s) {}\n\
             }",
            "package p;\n\
             public class JLeaf extends JMid {\n\
                 @Override public void accept(String s) {}\n\
             }",
        ],
        "package p\n\
         interface KRoot {\n\
             fun accept(s: String)\n\
         }",
    );
    let db = db.db();
    let (view, leaf_id, leaf_table) = table_of(db, kt_file, "p", "JLeaf");
    let leaf_accept = declared_member(&leaf_table, "accept");

    let sigs = overridden_signatures(db, view, leaf_id, leaf_accept.index);
    let owners: Vec<SmolStr> = sigs.iter().map(|m| m.owner_name(db)).collect();
    assert_eq!(
        sigs.len(),
        2,
        "overridden_signatures must include non-maximal KRoot alongside JMid: {owners:?}"
    );
    assert!(owners.contains(&SmolStr::new_static("JMid")));
    assert!(owners.contains(&SmolStr::new_static("KRoot")));
    let k_root_sig = sigs
        .iter()
        .find(|m| m.owner_name(db) == "KRoot")
        .expect("KRoot.accept");
    assert!(!k_root_sig.is_java);
    assert_eq!(
        k_root_sig.parameters[0].ty.map(|t| t.nullability(db)),
        Some(Nullability::NotNull),
        "Kotlin root signature preserves NotNull parameter nullability"
    );
}

#[test]
fn multi_level_nested_inner_classes_substitute_multiple_enclosing_arguments() {
    let (db, file) = setup_kt(
        "open class Outer<A> {\n\
             open inner class Middle<B> {\n\
                 abstract inner class Base {\n\
                     abstract fun combine(a: A, b: B)\n\
                 }\n\
             }\n\
         }\n\
         class SubOuter<X> : Outer<X>() {\n\
             inner class SubMid<Y> : Middle<Y>() {\n\
                 inner class Leaf : Base() {\n\
                     override fun combine(a: X, b: Y) {}\n\
                 }\n\
                 inner class WrongLeaf : Base() {\n\
                     fun combine(a: Y, b: X) {}\n\
                 }\n\
             }\n\
         }",
    );
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let sub_outer = resolve(db, view, "", "SubOuter");
    let sub_mid = declared_nested_type_id_in(db, view, sub_outer, "SubMid").expect("SubMid");
    let leaf = declared_nested_type_id_in(db, view, sub_mid, "Leaf").expect("Leaf");
    let wrong_leaf = declared_nested_type_id_in(db, view, sub_mid, "WrongLeaf").expect("WrongLeaf");

    let leaf_table = override_table(db, view, leaf);
    assert!(leaf_table.complete);
    assert_eq!(
        overrides_for(&leaf_table, "combine").overridden.len(),
        1,
        "Leaf.combine(X, Y) must override Outer<A>.Middle<B>.Base.combine(A, B)"
    );
    assert!(!overrides_for(&leaf_table, "combine").uncertain);

    let wrong_table = override_table(db, view, wrong_leaf);
    assert!(
        overrides_for(&wrong_table, "combine").overridden.is_empty(),
        "WrongLeaf.combine(Y, X) must NOT match rigid enclosing params (X, Y)"
    );
    assert!(!overrides_for(&wrong_table, "combine").uncertain);
}

#[test]
fn bytecode_interface_hierarchy_handles_maximality_and_protected_cross_package_access() {
    let super_iface = ClassFileBuilder::build(
        &ClassSpec::new("bc/SuperIface")
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .methods(&[MethodSpec::new("step", "(I)V").access(ACC_PUBLIC | ACC_ABSTRACT)]),
    );

    let sub_iface = ClassFileBuilder::build(
        &ClassSpec::new("bc/SubIface")
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .interfaces(&["bc/SuperIface"])
            .methods(&[MethodSpec::new("step", "(I)V")]),
    );

    let prot_base = ClassFileBuilder::build(
        &ClassSpec::new("bc/ProtBase")
            .access(ACC_PUBLIC | ACC_SUPER | ACC_ABSTRACT)
            .methods(&[
                MethodSpec::new("<init>", "()V"),
                MethodSpec::new("onEvent", "(Ljava/lang/String;)V")
                    .access(ACC_PROTECTED | ACC_ABSTRACT),
                MethodSpec::new("pkgInternal", "(Ljava/lang/String;)V").access(0),
            ]),
    );

    let mut db = TestDb::new();
    add_java_lang_stubs(&mut db);
    install_bytecode(
        &mut db,
        &[
            ("bc/SuperIface", super_iface),
            ("bc/SubIface", sub_iface),
            ("bc/ProtBase", prot_base),
        ],
    );
    let (_, kt_file) = db.add_kotlin(
        "package other\n\
         class Impl : bc.ProtBase(), bc.SubIface {\n\
             override fun step(n: Int) {}\n\
             override fun onEvent(msg: String) {}\n\
             fun pkgInternal(msg: String) {}\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let (view, impl_id, table) = table_of(db, kt_file, "other", "Impl");
    assert!(table.complete);

    // SubIface.step hides SuperIface.step in maximal overrides & slots.
    let step_ov = overrides_for(&table, "step");
    assert_eq!(step_ov.overridden.len(), 1);
    assert_eq!(
        table.inherited[step_ov.overridden[0]].owner_name(db),
        SmolStr::new_static("SubIface")
    );
    let all_step = overridden_signatures(db, view, impl_id, declared_member(&table, "step").index);
    assert_eq!(all_step.len(), 2);

    // Protected bytecode method is accessible across packages, package-private is not.
    let on_event_ov = overrides_for(&table, "onEvent");
    assert_eq!(on_event_ov.overridden.len(), 1);
    assert!(!table.inherited[on_event_ov.overridden[0]].inaccessible);

    let pkg_slot = single_slot(&table, "pkgInternal");
    assert!(table.inherited[pkg_slot.members[0]].inaccessible);
    assert!(!pkg_slot.declared);
    assert!(overrides_for(&table, "pkgInternal").overridden.is_empty());
}

#[test]
fn editing_supertype_source_recomputes_override_table_incrementally() {
    let (mut db, sf) = TestDb::single_kotlin(
        "open class Base {\n\
             open fun action(x: Int) {}\n\
         }\n\
         class Sub : Base() {\n\
             override fun action(x: Int) {}\n\
         }",
    );
    db.seal_workspace();
    let file = sf.file_id(db.db());

    {
        let (_, _, table) = table_of(db.db(), file, "", "Sub");
        assert!(table.complete);
        let ov = overrides_for(&table, "action");
        assert_eq!(ov.overridden.len(), 1);
        assert!(!table.inherited[ov.overridden[0]].is_final);
    }

    // Edit Base.action to become final and add a new abstract method.
    db.set_file_text(
        sf,
        "abstract class Base {\n\
             fun action(x: Int) {}\n\
             abstract fun added(): String\n\
         }\n\
         class Sub : Base() {\n\
             override fun action(x: Int) {}\n\
         }",
    );

    let (_, _, updated) = table_of(db.db(), file, "", "Sub");
    assert!(updated.complete);
    let ov = overrides_for(&updated, "action");
    assert_eq!(ov.overridden.len(), 1);
    assert!(
        updated.inherited[ov.overridden[0]].is_final,
        "edit removing `open` from Base.action must invalidate and update override_table"
    );
    let added_slot = single_slot(&updated, "added");
    assert!(!added_slot.declared);
    assert!(updated.inherited[added_slot.members[0]].is_abstract);
}

#[test]
fn empty_interface_enum_and_sealed_classes_build_valid_complete_tables() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nabstract class Enum<E : Enum<E>>\n");
    let (_, file) = db.add_kotlin(
        "interface Empty\n\
         sealed class Expr {\n\
             abstract fun eval(): Int\n\
         }\n\
         class Lit(val value: Int) : Expr() {\n\
             override fun eval(): Int = value\n\
         }\n\
         enum class Mode {\n\
             FAST, SLOW;\n\
             fun code(): Int = 0\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();

    let (_, _, empty) = table_of(db, file, "", "Empty");
    assert!(empty.complete);
    assert!(!empty.cyclic);
    assert!(empty.declared.is_empty());
    assert!(empty.delegated.is_empty());
    assert_eq!(
        empty.inherited.len(),
        3,
        "Empty interface still inherits Any's 3 methods"
    );
    assert_eq!(empty.slots.len(), 3);

    let (_, _, lit) = table_of(db, file, "", "Lit");
    assert!(lit.complete);
    assert_eq!(overrides_for(&lit, "eval").overridden.len(), 1);
    assert!(declared_member(&lit, "value").property);

    let (_, _, mode) = table_of(db, file, "", "Mode");
    assert!(mode.complete);
    assert!(declared_member(&mode, "code").is_final);
}
