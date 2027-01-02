// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod abstract_members {
    use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
    use vlie_test_mocks::TestDb;
    use vlie_type_model::Nullability;

    use vlie_item_tree::Name;
    use vlie_type_model::{Type, TypeArg, TypeKind};
    use vlie_type_overrides::{InheritedConflict, InheritedConflictReason, intersection_conflict};

    #[test]
    fn intersection_conflict_ignores_nullability_difference_on_shared_interface() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        db.add_java("package java.lang; public class Integer {}");
        let (_, file) = db.add_java(
            "interface I<E> { default void m() {} }\n\
             interface B extends I<String> {}\n\
             interface C extends I<Integer> {}\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file);
        let i_id = resolve_type_id_in_view(db, view, "", "I").expect("I");
        let b_id = resolve_type_id_in_view(db, view, "", "B").expect("B");
        let c_id = resolve_type_id_in_view(db, view, "", "C").expect("C");
        let string_not_null = Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let i_string = Type::new(
            db,
            TypeKind::Applied {
                base: i_id,
                args: Box::new([TypeArg::Invariant(string_not_null)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let b_ty = Type::new(
            db,
            TypeKind::Applied {
                base: b_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let c_ty = Type::new(
            db,
            TypeKind::Applied {
                base: c_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );

        assert_eq!(
            intersection_conflict(db, file, &[i_string, b_ty]),
            None,
            "I<String> (NotNull) & B (extending I<String> with Unknown nullability) share one declaration"
        );
        assert_eq!(
            intersection_conflict(db, file, &[i_string, c_ty]),
            Some(InheritedConflict {
                name: Name::new("m"),
                reason: InheritedConflictReason::UnrelatedDefaults,
            }),
            "I<String> & C (extending I<Integer>) must still report a conflict"
        );
    }
}

mod override_table {
    use vlie_declaration_index::{
        ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view,
    };
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{Nullability, Type, TypeKind};
    use vlie_type_overrides::override_table::override_table;

    #[test]
    fn inner_class_override_substitutes_enclosing_supertype_arguments() {
        let (mut db, sf) = TestDb::single_kotlin(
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
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let sub_id = resolve_type_id_in_view(db, view, "", "Sub").expect("Sub");
        let d_id = declared_nested_type_id_in(db, view, sub_id, "D").expect("Sub.D");
        let table = override_table(db, view, d_id);

        assert!(table.complete);
        let f_pos = table
            .declared
            .iter()
            .position(|m| m.name.as_str() == "f")
            .expect("declared f");
        assert!(
            !table.overrides[f_pos].overridden.is_empty(),
            "D.f(t: U) must override Outer<T>.Base.f(t: T) after outer substitution: {table:?}"
        );
        assert!(!table.overrides[f_pos].uncertain);
        let f_slot = table
            .slots
            .iter()
            .find(|s| {
                s.members
                    .iter()
                    .any(|&p| table.inherited[p].name.as_str() == "f")
            })
            .expect("inherited f slot");
        assert!(f_slot.declared);
        assert!(!f_slot.uncertain);
    }

    #[test]
    fn delegated_overloads_with_class_and_function_params_stay_complete() {
        let (mut db, sf) = TestDb::single_kotlin(
            "interface Log {\n\
                 fun log(m: String)\n\
                 fun log(m: () -> String)\n\
             }\n\
             class Impl(l: Log) : Log by l",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let impl_id = resolve_type_id_in_view(db, view, "", "Impl").expect("Impl");
        let table = override_table(db, view, impl_id);

        assert!(
            table.complete,
            "delegating overloads with String vs () -> String must keep table.complete"
        );
        assert_eq!(table.delegated.len(), 2);
        assert!(table.delegated.iter().all(|d| !d.ambiguous && !d.uncertain));
    }

    #[test]
    fn generic_extension_property_and_primitive_vararg_override_match() {
        let mut db = TestDb::new();
        db.add_java("package p; public abstract class Base { public abstract void f(int... xs); }");
        let (_, kt_file) = db.add_kotlin(
            "interface HasExt {\n\
                 val <T> T.prop: T\n\
             }\n\
             class Sub : p.Base(), HasExt {\n\
                 override fun f(vararg xs: Int) {}\n\
                 override val <U> U.prop: U get() = this\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, kt_file);
        let sub_id = resolve_type_id_in_view(db, view, "", "Sub").expect("Sub");
        let table = override_table(db, view, sub_id);

        let prop_pos = table
            .declared
            .iter()
            .position(|m| m.name.as_str() == "prop" && m.property)
            .expect("declared prop");
        assert!(
            !table.overrides[prop_pos].overridden.is_empty(),
            "override val <U> U.prop: U must override val <T> T.prop: T"
        );

        let f_pos = table
            .declared
            .iter()
            .position(|m| m.name.as_str() == "f")
            .expect("declared f");
        assert!(
            !table.overrides[f_pos].overridden.is_empty(),
            "override fun f(vararg xs: Int) must override Java void f(int... xs)"
        );

        let int_array_id =
            vlie_declaration_index::kotlin_builtin_type_id_in_view(db, view, "IntArray")
                .expect("IntArray");
        let int_array = Type::new(
            db,
            TypeKind::Applied {
                base: int_array_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let elem = vlie_type_views::kotlin_view::array_element(db, view, int_array)
            .expect("IntArray unwraps to Int");
        assert_eq!(
            vlie_type_views::kotlin_view::primitive_of(db, elem),
            Some(vlie_type_model::PrimitiveType::Int)
        );
    }
}

mod super_members {
    use vlie_declaration_index::resolve_type_id_in_view;
    use vlie_test_mocks::TestDb;

    use vlie_declaration_index::ClassViewKey;
    use vlie_item_tree::Name;
    use vlie_type_overrides::{SuperAccess, kotlin_super_candidates};

    #[test]
    fn call_scope_prefers_abstract_method_over_concrete_property_of_same_name() {
        let (mut db, sf) = TestDb::single_kotlin(
            "interface Base {\n\
                 fun f()\n\
                 val f: () -> Unit get() = {}\n\
             }\n\
             interface Other {\n\
                 fun f() {}\n\
                 val f: () -> Unit\n\
             }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let base_id = resolve_type_id_in_view(db, view, "", "Base").expect("Base");
        let other_id = resolve_type_id_in_view(db, view, "", "Other").expect("Other");
        let direct = [base_id, other_id];
        let name = Name::new("f");

        assert_eq!(
            kotlin_super_candidates(db, view, &direct, &name, SuperAccess::Call { arguments: 0 }),
            [other_id],
            "concrete callable property must not hide abstract method of the same name"
        );
        assert_eq!(
            kotlin_super_candidates(db, view, &direct, &name, SuperAccess::Property),
            [base_id]
        );
    }

    #[test]
    fn property_may_be_callable_distinguishes_callable_and_plain_properties() {
        let (mut db, sf) = TestDb::single_kotlin(
            "class Plain\n\
             class Invokable { operator fun invoke() {} }\n\
             class Holder {\n\
                 val plain: Plain = Plain()\n\
                 val num: Int = 0\n\
                 val fn: () -> Unit = {}\n\
                 val inv: Invokable = Invokable()\n\
             }\n\
             interface Empty",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let holder = resolve_type_id_in_view(db, view, "", "Holder").expect("Holder");
        let empty = resolve_type_id_in_view(db, view, "", "Empty").expect("Empty");
        let check = |prop: &str| {
            let candidates = kotlin_super_candidates(
                db,
                view,
                &[holder, empty],
                &Name::new(prop),
                SuperAccess::Call { arguments: 0 },
            );
            assert!(candidates.is_empty() || candidates == [holder]);
            !candidates.is_empty()
        };

        assert!(!check("plain"));
        assert!(!check("num"));
        assert!(check("fn"));
        assert!(check("inv"));
    }
}
