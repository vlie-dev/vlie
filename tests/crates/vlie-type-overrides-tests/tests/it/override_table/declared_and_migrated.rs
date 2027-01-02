// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Migrated override table tests and own declared member metadata.

use super::*;

// ── Section 1: Migrated tests ────────────────────────────────────────────────

#[test]
fn uncertain_delegated_conflict_propagates_to_slot_and_subclass() {
    let (db, file) = setup_kt(
        "interface A {\n\
             fun f(s: String)\n\
         }\n\
         interface B {\n\
             fun f(s: String)\n\
         }\n\
         open class C(a: A, b: B) : A by a, B by b {\n\
             fun f(s: Missing) {}\n\
         }\n\
         class Sub(a: A, b: B) : C(a, b)",
    );
    let db = db.db();
    let (view, c_id, c_table) = table_of(db, file, "", "C");
    assert!(c_table.complete);

    let delegated_f = delegated_by(&c_table, "f");
    assert!(delegated_f.ambiguous);
    assert!(
        delegated_f.uncertain,
        "unresolved own overload must mark delegated conflict uncertain"
    );

    let c_f_slot = single_slot(&c_table, "f");
    assert!(
        c_f_slot.uncertain,
        "uncertain delegated member must mark the matching slot uncertain on C"
    );

    let c_super: Arc<ResolvedSupertypeMembers<'_>> =
        resolved_supertype_members(db, view, bare_applied(db, c_id));
    assert!(c_super.is_complete());
    assert!(
        !c_super.uncertain_members().is_empty(),
        "supertype_members must preserve uncertain delegated members for subclasses"
    );

    let (_, _, sub_table) = table_of(db, file, "", "Sub");
    assert!(sub_table.complete);
    let sub_f_slot = sub_table
        .slots
        .iter()
        .find(|s| {
            s.members.iter().any(|&p| {
                let m = &sub_table.inherited[p];
                m.name.as_str() == "f"
                    && m.parameters.first().is_some_and(|param| param.ty.is_some())
            })
        })
        .expect("inherited f(String) slot on Sub");
    assert!(
        sub_f_slot.uncertain,
        "uncertain delegated member inherited from C must mark Sub's slot uncertain"
    );
}

#[test]
fn inner_class_override_substitutes_enclosing_supertype_arguments() {
    let (db, file) = setup_kt(
        "open class Outer<T> {\n\
             abstract inner class Base {\n\
                 abstract fun f(t: T)\n\
             }\n\
         }\n\
         class Sub<U> : Outer<U>() {\n\
             inner class D : Base() {\n\
                 override fun f(t: U) {}\n\
             }\n\
         }",
    );
    let db = db.db();
    let view = ClassViewKey::of_file(db, file);
    let sub_id = resolve(db, view, "", "Sub");
    let d_id = declared_nested_type_id_in(db, view, sub_id, "D").expect("Sub.D");
    let table = override_table(db, view, d_id);

    assert!(table.complete);
    let ov = overrides_for(&table, "f");
    assert!(
        !ov.overridden.is_empty(),
        "D.f(t: U) must override Outer<T>.Base.f(t: T) after outer substitution: {table:?}"
    );
    assert!(!ov.uncertain);

    let f_slot = single_slot(&table, "f");
    assert!(f_slot.declared);
    assert!(!f_slot.uncertain);
}

#[test]
fn delegated_overloads_with_class_and_function_params_stay_complete() {
    let (db, file) = setup_kt(
        "interface Log {\n\
             fun log(m: String)\n\
             fun log(m: () -> String)\n\
         }\n\
         class Impl(l: Log) : Log by l",
    );
    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "Impl");

    assert!(
        table.complete,
        "delegating overloads with String vs () -> String must keep table.complete"
    );
    assert_eq!(table.delegated.len(), 2);
    assert!(table.delegated.iter().all(|d| !d.ambiguous && !d.uncertain));
}

#[test]
fn generic_extension_property_and_primitive_vararg_override_match() {
    let (db, kt_file) = setup_java_and_kt(
        &["package p; public abstract class Base { public abstract void f(int... xs); }"],
        "interface HasExt {\n\
             val <T> T.prop: T\n\
         }\n\
         class Sub : p.Base(), HasExt {\n\
             override fun f(vararg xs: Int) {}\n\
             override val <U> U.prop: U get() = this\n\
         }",
    );
    let db = db.db();
    let (view, _, table) = table_of(db, kt_file, "", "Sub");

    let prop_pos = table
        .declared
        .iter()
        .position(|m| m.name.as_str() == "prop" && m.property)
        .expect("declared prop");
    assert!(
        !table.overrides[prop_pos].overridden.is_empty(),
        "override val <U> U.prop: U must override val <T> T.prop: T"
    );

    let f_ov = overrides_for(&table, "f");
    assert!(
        !f_ov.overridden.is_empty(),
        "override fun f(vararg xs: Int) must override Java void f(int... xs)"
    );

    let int_array_id =
        kotlin_builtin_type_id_in_view(db, view, "IntArray").expect("IntArray builtin");
    let int_array = bare_applied(db, int_array_id);
    let elem = vlie_type_views::kotlin_view::array_element(db, view, int_array)
        .expect("IntArray unwraps to Int");
    assert_eq!(
        vlie_type_views::kotlin_view::primitive_of(db, elem),
        Some(PrimitiveType::Int)
    );
}

// ── Section 2: Own declared members, modifiers, receivers, and metadata ──────

#[test]
fn declared_methods_capture_modality_suspend_vararg_defaults_and_returns() {
    let (db, file) = setup_kt(
        "open class Super {\n\
             open fun keepOpen() {}\n\
             open fun sealIt() {}\n\
         }\n\
         abstract class Sample : Super() {\n\
             fun implicitFinal() {}\n\
             open fun explicitOpen(): String = \"ok\"\n\
             abstract fun mustImpl(a: Int = 1, vararg bs: String): Boolean\n\
             suspend fun asyncWork(x: Int) {}\n\
             override fun keepOpen() {}\n\
             final override fun sealIt() {}\n\
             fun inferredReturn() = 42\n\
             fun unresolvedParam(x: MissingType): AlsoMissing = throw RuntimeException()\n\
             private fun secret() {}\n\
         }",
    );
    let db = db.db();
    let (_, sample_id, table) = table_of(db, file, "", "Sample");

    assert!(table.complete);
    assert!(!table.cyclic);
    assert!(!table.java_superclass);
    assert!(
        table.declared.iter().all(|m| m.name.as_str() != "secret"),
        "private methods must be excluded from the override table"
    );

    let implicit_final = declared_member(&table, "implicitFinal");
    assert_eq!(implicit_final.owner, sample_id);
    assert!(!implicit_final.property);
    assert!(!implicit_final.is_var);
    assert!(!implicit_final.suspend);
    assert!(!implicit_final.is_override);
    assert!(implicit_final.is_final);
    assert!(!implicit_final.is_abstract);
    assert!(!implicit_final.is_java);
    assert!(!implicit_final.in_interface);
    assert!(!implicit_final.mapped);
    assert!(!implicit_final.from_any);
    assert!(!implicit_final.inaccessible);
    assert!(!implicit_final.extension);
    assert!(implicit_final.receivers.is_empty());
    assert!(implicit_final.parameters.is_empty());
    assert!(
        implicit_final
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinUnit)),
        "block-body function without explicit return type must default to kotlin.Unit"
    );

    let explicit_open = declared_member(&table, "explicitOpen");
    assert!(!explicit_open.is_final);
    assert!(!explicit_open.is_abstract);
    assert!(
        explicit_open
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinString))
    );

    let must_impl = declared_member(&table, "mustImpl");
    assert!(must_impl.is_abstract);
    assert!(!must_impl.is_final);
    assert_eq!(must_impl.parameters.len(), 2);
    let p0: &TableParameter<'_> = &must_impl.parameters[0];
    let p1: &TableParameter<'_> = &must_impl.parameters[1];
    assert!(p0.default);
    assert!(!p0.vararg);
    assert!(
        p0.ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinInt))
    );
    assert!(!p1.default);
    assert!(p1.vararg);
    assert!(
        p1.ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinString)),
        "vararg parameter type must record its element type"
    );
    assert!(
        must_impl
            .ty
            .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinBoolean))
    );

    let async_work = declared_member(&table, "asyncWork");
    assert!(async_work.suspend);
    assert!(async_work.is_final);
    assert_eq!(async_work.parameters.len(), 1);

    let keep_open = declared_member(&table, "keepOpen");
    assert!(keep_open.is_override);
    assert!(
        !keep_open.is_final,
        "an override without `final` stays open for subclasses"
    );

    let seal_it = declared_member(&table, "sealIt");
    assert!(seal_it.is_override);
    assert!(seal_it.is_final);

    let inferred = declared_member(&table, "inferredReturn");
    assert!(
        inferred.ty.is_none(),
        "expression-body function without explicit return type must leave ty = None"
    );

    let unresolved = declared_member(&table, "unresolvedParam");
    assert_eq!(unresolved.parameters.len(), 1);
    assert!(unresolved.parameters[0].ty.is_none());
    assert!(unresolved.ty.is_none());
}

#[test]
fn declared_properties_cover_val_var_modality_interface_getters_and_ctor_props() {
    let (db, file) = setup_kt(
        "interface Props {\n\
             val abstractVal: Int\n\
             var abstractVar: String\n\
             val concreteGetter: Int get() = 1\n\
         }\n\
         abstract class BaseProps(val ctorVal: Int, var ctorVar: String, private val ctorPriv: Int) : Props {\n\
             val finalVal: Int = 0\n\
             open var openVar: String = \"\"\n\
             abstract val absVal: Boolean\n\
             override val abstractVal: Int = 2\n\
             final override var abstractVar: String = \"x\"\n\
             val inferredVal = 123\n\
             private val secretProp: Int = 9\n\
         }",
    );
    let db = db.db();

    let (_, _, iface_table) = table_of(db, file, "", "Props");
    assert!(iface_table.complete);
    let i_val = declared_member(&iface_table, "abstractVal");
    assert!(i_val.property);
    assert!(!i_val.is_var);
    assert!(i_val.is_abstract);
    assert!(!i_val.is_final);
    assert!(i_val.in_interface);
    assert!(i_val.parameters.is_empty());

    let i_var = declared_member(&iface_table, "abstractVar");
    assert!(i_var.property);
    assert!(i_var.is_var);
    assert!(i_var.is_abstract);
    assert!(!i_var.is_final);

    let i_getter = declared_member(&iface_table, "concreteGetter");
    assert!(i_getter.property);
    assert!(
        !i_getter.is_abstract,
        "interface property with custom getter is concrete"
    );
    assert!(!i_getter.is_final);

    let (_, _, base_table) = table_of(db, file, "", "BaseProps");
    assert!(base_table.complete);
    assert!(
        base_table
            .declared
            .iter()
            .all(|m| m.name.as_str() != "secretProp" && m.name.as_str() != "ctorPriv"),
        "private body and constructor properties must be excluded"
    );

    let ctor_val = declared_member(&base_table, "ctorVal");
    assert!(ctor_val.property && !ctor_val.is_var && ctor_val.is_final && !ctor_val.is_abstract);

    let ctor_var = declared_member(&base_table, "ctorVar");
    assert!(ctor_var.property && ctor_var.is_var && ctor_var.is_final && !ctor_var.is_abstract);

    let final_val = declared_member(&base_table, "finalVal");
    assert!(final_val.property && !final_val.is_var && final_val.is_final);

    let open_var = declared_member(&base_table, "openVar");
    assert!(open_var.property && open_var.is_var && !open_var.is_final);

    let abs_val = declared_member(&base_table, "absVal");
    assert!(abs_val.property && abs_val.is_abstract && !abs_val.is_final);

    let ov_val = declared_member(&base_table, "abstractVal");
    assert!(ov_val.is_override && !ov_val.is_final);
    assert_eq!(
        overrides_for(&base_table, "abstractVal").overridden.len(),
        1
    );

    let ov_var = declared_member(&base_table, "abstractVar");
    assert!(ov_var.is_override && ov_var.is_final && ov_var.is_var);
    assert_eq!(
        overrides_for(&base_table, "abstractVar").overridden.len(),
        1
    );

    let inferred = declared_member(&base_table, "inferredVal");
    assert!(inferred.property && inferred.ty.is_none());
}

#[test]
fn extension_receivers_and_context_parameters_preserve_order_and_flags() {
    let (db, file) = setup_kt(
        "class CtxA\n\
         class CtxB\n\
         class Recv\n\
         interface Api {\n\
             fun Recv.extOnly(x: Int): String\n\
             context(a: CtxA, b: CtxB) fun ctxOnly(x: Int): String\n\
             context(a: CtxA, b: CtxB) fun Recv.extAndCtx(x: Int): String\n\
             context(a: CtxA) val Recv.ctxProp: Int\n\
             context(a: MissingCtx) fun brokenCtx()\n\
         }\n\
         class Impl : Api {\n\
             override fun Recv.extOnly(x: Int): String = \"\"\n\
             context(a: CtxA, b: CtxB) override fun ctxOnly(x: Int): String = \"\"\n\
             context(a: CtxA, b: CtxB) override fun Recv.extAndCtx(x: Int): String = \"\"\n\
             context(a: CtxA) override val Recv.ctxProp: Int get() = 1\n\
             context(a: MissingCtx) override fun brokenCtx() {}\n\
         }",
    );
    let db = db.db();
    let (view, _, impl_table) = table_of(db, file, "", "Impl");
    let ctx_a = bare_applied(db, resolve(db, view, "", "CtxA"));
    let ctx_b = bare_applied(db, resolve(db, view, "", "CtxB"));
    let recv = bare_applied(db, resolve(db, view, "", "Recv"));

    let ext_only = declared_member(&impl_table, "extOnly");
    assert!(ext_only.extension);
    assert_eq!(ext_only.receivers.as_ref(), &[Some(recv)]);
    assert_eq!(overrides_for(&impl_table, "extOnly").overridden.len(), 1);
    assert!(!overrides_for(&impl_table, "extOnly").uncertain);

    let ctx_only = declared_member(&impl_table, "ctxOnly");
    assert!(!ctx_only.extension);
    assert_eq!(ctx_only.receivers.as_ref(), &[Some(ctx_a), Some(ctx_b)]);
    assert_eq!(overrides_for(&impl_table, "ctxOnly").overridden.len(), 1);

    let both = declared_member(&impl_table, "extAndCtx");
    assert!(both.extension);
    assert_eq!(
        both.receivers.as_ref(),
        &[Some(recv), Some(ctx_a), Some(ctx_b)],
        "extension receiver must precede context parameters in `receivers`"
    );
    assert_eq!(overrides_for(&impl_table, "extAndCtx").overridden.len(), 1);

    let prop = declared_member(&impl_table, "ctxProp");
    assert!(prop.property);
    assert!(prop.extension);
    assert_eq!(prop.receivers.as_ref(), &[Some(recv), Some(ctx_a)]);
    assert_eq!(overrides_for(&impl_table, "ctxProp").overridden.len(), 1);

    let broken = declared_member(&impl_table, "brokenCtx");
    assert!(!broken.extension);
    assert_eq!(broken.receivers.as_ref(), &[None]);
    assert!(
        overrides_for(&impl_table, "brokenCtx").uncertain,
        "unresolved context parameter must mark override comparison uncertain"
    );
}

#[test]
fn table_member_owner_name_handles_top_level_nested_java_and_any() {
    let (db, kt_file) = setup_java_and_kt(
        &["package com.acme;\n\
           public class JParent {\n\
               public static class JNested {\n\
                   public void nestedJava() {}\n\
               }\n\
               public void fromJava() {}\n\
           }"],
        "package app\n\
         open class KOuter {\n\
             open class KInner {\n\
                 open fun fromInner() {}\n\
             }\n\
         }\n\
         class Child : com.acme.JParent() {\n\
             fun ownMethod() {}\n\
         }\n\
         class InnerChild : KOuter.KInner() {\n\
             override fun fromInner() {}\n\
         }\n\
         class NestedJavaChild : com.acme.JParent.JNested() {\n\
             override fun nestedJava() {}\n\
         }",
    );
    let db = db.db();

    let (_, _, child_table) = table_of(db, kt_file, "app", "Child");
    assert_eq!(
        declared_member(&child_table, "ownMethod").owner_name(db),
        SmolStr::new_static("Child")
    );
    let from_java = child_table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "fromJava")
        .expect("inherited fromJava");
    assert_eq!(from_java.owner_name(db), SmolStr::new_static("JParent"));
    let to_string = child_table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "toString" && m.from_any)
        .expect("Any.toString");
    assert_eq!(to_string.owner_name(db), SmolStr::new_static("Any"));

    let (_, _, inner_table) = table_of(db, kt_file, "app", "InnerChild");
    let from_inner = inner_table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "fromInner")
        .expect("inherited fromInner");
    assert_eq!(from_inner.owner_name(db), SmolStr::new_static("KInner"));

    let (_, _, nested_java_table) = table_of(db, kt_file, "app", "NestedJavaChild");
    let nested_java = nested_java_table
        .inherited
        .iter()
        .find(|m| m.name.as_str() == "nestedJava")
        .expect("inherited nestedJava");
    assert_eq!(nested_java.owner_name(db), SmolStr::new_static("JNested"));
}

#[test]
fn set_memo_capacity_supports_pool_flush_and_restore_budgets() {
    let (mut db, file) = setup_kt(
        "interface I { fun ping(): Int }\n\
         class C : I { override fun ping(): Int = 1 }",
    );
    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Pool {
            threads: 1,
            scale: 1,
        },
    );
    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Pool {
            threads: 4,
            scale: 2,
        },
    );
    set_memo_capacity(db.db_mut(), MemoBudget::Flush);
    set_memo_capacity(
        db.db_mut(),
        MemoBudget::Restore {
            threads: 2,
            scale: 1,
        },
    );

    let db = db.db();
    let (_, _, table) = table_of(db, file, "", "C");
    assert!(table.complete);
    assert_eq!(overrides_for(&table, "ping").overridden.len(), 1);
}
