// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `super_member_implementation` and `delegated_interfaces`.

use super::*;

// ============================================================================
// super_member_implementation
// ============================================================================

#[test]
fn super_member_implementation_distinguishes_concrete_abstract_and_redeclared_methods() {
    let (tdb, file) = kotlin_workspace(
        "interface I { fun absMethod(); fun defMethod() {} }\n\
         open class Base : I { override fun absMethod() {} }\n\
         abstract class RedeclaringAbs : Base() {\n\
             abstract override fun absMethod()\n\
             abstract override fun defMethod()\n\
         }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let iface = class_id(db, view, "", "I");
    let base = class_id(db, view, "", "Base");
    let redecl = class_id(db, view, "", "RedeclaringAbs");

    let i_abs = member_id(db, view, iface, "absMethod");
    let i_def = member_id(db, view, iface, "defMethod");
    let base_abs = member_id(db, view, base, "absMethod");
    let redecl_abs = member_id(db, view, redecl, "absMethod");
    let redecl_def = member_id(db, view, redecl, "defMethod");
    let call = SuperAccess::Call { arguments: 0 };
    let has_impl = |start, mem, name: &str| {
        super_member_implementation(db, view, file, start, mem, &Name::new(name), call)
    };

    assert_eq!(has_impl(iface, i_abs, "absMethod"), Some(false));
    assert_eq!(has_impl(iface, i_def, "defMethod"), Some(true));
    assert_eq!(has_impl(base, i_abs, "absMethod"), Some(true));
    assert_eq!(has_impl(base, base_abs, "absMethod"), Some(true));
    assert_eq!(has_impl(base, i_def, "defMethod"), Some(true));
    assert_eq!(has_impl(redecl, redecl_abs, "absMethod"), Some(false));
    assert_eq!(has_impl(redecl, redecl_def, "defMethod"), Some(false));
}

#[test]
fn super_member_implementation_separates_overloads_and_substitutes_generic_supertypes() {
    let (tdb, file) = kotlin_workspace(
        "interface Overloaded { fun op(x: Int) {}; fun op(s: String) }\n\
         interface Box<T> { fun put(value: T) }\n\
         open class StringBox : Box<String> { override fun put(value: String) {} }\n\
         abstract class AbstractStringBox : Box<String>\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let overloaded = class_id(db, view, "", "Overloaded");
    let box_id = class_id(db, view, "", "Box");
    let str_box = class_id(db, view, "", "StringBox");
    let abs_str_box = class_id(db, view, "", "AbstractStringBox");

    let ops = member_ids_named(db, view, overloaded, "op");
    assert_eq!(ops.len(), 2);
    let call1 = SuperAccess::Call { arguments: 1 };
    let has_impl = |start, mem, name: &str| {
        super_member_implementation(db, view, file, start, mem, &Name::new(name), call1)
    };

    assert_eq!(has_impl(overloaded, ops[0], "op"), Some(true));
    assert_eq!(has_impl(overloaded, ops[1], "op"), Some(false));

    let box_put = member_id(db, view, box_id, "put");
    assert_eq!(has_impl(str_box, box_put, "put"), Some(true));
    assert_eq!(has_impl(abs_str_box, box_put, "put"), Some(false));
}

#[test]
fn super_member_implementation_handles_kotlin_by_delegation_for_methods_and_properties() {
    let (tdb, file) = kotlin_workspace(
        "interface Service { fun execute(); val status: String }\n\
         open class DelegatingService(s: Service) : Service by s\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let service = class_id(db, view, "", "Service");
    let delegating = class_id(db, view, "", "DelegatingService");
    let svc_exec = member_id(db, view, service, "execute");
    let svc_status = member_id(db, view, service, "status");
    let call0 = SuperAccess::Call { arguments: 0 };

    // On DelegatingService: `Service by s` implements execute() and status concretely.
    assert_eq!(
        super_member_implementation(
            db,
            view,
            file,
            delegating,
            svc_exec,
            &Name::new("execute"),
            call0
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            file,
            delegating,
            svc_status,
            &Name::new("status"),
            SuperAccess::Property
        ),
        Some(true)
    );
    // Directly on Service (e.g. `super<Service>.execute()`): Service's own members stay abstract.
    assert_eq!(
        super_member_implementation(
            db,
            view,
            file,
            service,
            svc_exec,
            &Name::new("execute"),
            call0
        ),
        Some(false)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            file,
            service,
            svc_status,
            &Name::new("status"),
            SuperAccess::Property
        ),
        Some(false)
    );
}

#[test]
fn super_member_implementation_respects_private_member_identity_rule() {
    let (tdb, file) = kotlin_workspace(
        "interface Task { fun work() }\n\
         abstract class HalfImpl : Task { private fun work() {} }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let task = class_id(db, view, "", "Task");
    let half = class_id(db, view, "", "HalfImpl");
    let task_work = member_id(db, view, task, "work");
    let half_work = member_id(db, view, half, "work");
    let work = Name::new("work");
    let call = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        super_member_implementation(db, view, file, half, half_work, &work, call),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(db, view, file, half, task_work, &work, call),
        Some(false)
    );
}

#[test]
fn super_member_implementation_handles_properties_accessors_and_java_fields() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    tdb.add_kotlin("package kotlin\nopen class Any\n");
    tdb.add_java("package j; public class Data { public int value = 1; }");
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         interface Props {\n\
             val absVal: Int\n\
             val getterVal: Int get() = 1\n\
             var setterVar: Int get() = 1; set(v) {}\n\
         }\n\
         open class PropsImpl : Props { override val absVal: Int = 5 }\n\
         abstract class AbsClass { abstract val absProp: Int; open val concProp: Int = 2 }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);

    let data = class_id(db, view, "j", "Data");
    let props = class_id(db, view, "k", "Props");
    let props_impl = class_id(db, view, "k", "PropsImpl");
    let abs_cls = class_id(db, view, "k", "AbsClass");
    let prop_impl = |start, mem, name: &str| {
        super_member_implementation(
            db,
            view,
            kt_file,
            start,
            mem,
            &Name::new(name),
            SuperAccess::Property,
        )
    };

    let abs_val = member_id(db, view, props, "absVal");
    assert_eq!(prop_impl(props, abs_val, "absVal"), Some(false));
    assert_eq!(
        prop_impl(props, member_id(db, view, props, "getterVal"), "getterVal"),
        Some(true)
    );
    assert_eq!(
        prop_impl(props, member_id(db, view, props, "setterVar"), "setterVar"),
        Some(true)
    );
    assert_eq!(prop_impl(props_impl, abs_val, "absVal"), Some(true));
    assert_eq!(
        prop_impl(data, member_id(db, view, data, "value"), "value"),
        Some(true)
    );
    assert_eq!(
        prop_impl(abs_cls, member_id(db, view, abs_cls, "absProp"), "absProp"),
        Some(false)
    );
    assert_eq!(
        prop_impl(
            abs_cls,
            member_id(db, view, abs_cls, "concProp"),
            "concProp"
        ),
        Some(true)
    );
}

#[test]
fn super_member_implementation_returns_none_on_missing_incomplete_or_unresolved_signatures() {
    let (tdb, file) = kotlin_workspace(
        "interface IncompleteAbs : MissingRoot { fun f() }\n\
         interface IncompleteConcrete : MissingRoot { fun f() {} }\n\
         interface WithUnresolvedSibling { fun g(x: Int); fun g(bad: UnresolvedType) {} }\n\
         interface OwnUnresolved { fun h(bad: UnresolvedType) }\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let inc_abs = class_id(db, view, "", "IncompleteAbs");
    let inc_conc = class_id(db, view, "", "IncompleteConcrete");
    let with_sib = class_id(db, view, "", "WithUnresolvedSibling");
    let own_unres = class_id(db, view, "", "OwnUnresolved");

    let inc_abs_f = member_id(db, view, inc_abs, "f");
    let inc_conc_f = member_id(db, view, inc_conc, "f");
    let sib_gs = member_ids_named(db, view, with_sib, "g");
    let own_h = member_id(db, view, own_unres, "h");
    let call0 = SuperAccess::Call { arguments: 0 };
    let call1 = SuperAccess::Call { arguments: 1 };

    assert_eq!(
        super_member_implementation(db, view, file, inc_abs, inc_abs_f, &Name::new("f"), call0),
        None
    );
    assert_eq!(
        super_member_implementation(db, view, file, inc_conc, inc_conc_f, &Name::new("f"), call0),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(db, view, file, with_sib, sib_gs[0], &Name::new("g"), call1),
        None
    );
    assert_eq!(
        super_member_implementation(db, view, file, own_unres, own_h, &Name::new("h"), call1),
        None
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            file,
            inc_conc,
            inc_conc_f,
            &Name::new("wrongName"),
            call0
        ),
        None
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            file,
            inc_conc,
            MemberId::new(inc_conc, 999),
            &Name::new("f"),
            call0
        ),
        None
    );
}

#[test]
fn super_member_implementation_distinguishes_java_and_kotlin_object_and_interface_rules() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    let (_, java_file) = tdb.add_java(
        "package j;\n\
         public interface JavaIface { void absM(); default void defM() {} }\n\
         public class JavaClass {}\n",
    );
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         interface KtIface\n\
         open class KtSubJava : j.JavaClass()\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let java_view = ClassViewKey::of_file(db, java_file);
    let kt_view = ClassViewKey::of_file(db, kt_file);

    let object = class_id(db, java_view, "java.lang", "Object");
    let obj_to_string = member_id(db, java_view, object, "toString");
    let obj_clone = member_id(db, java_view, object, "clone");
    let j_iface = class_id(db, java_view, "j", "JavaIface");
    let j_cls = class_id(db, java_view, "j", "JavaClass");
    let kt_iface = class_id(db, kt_view, "k", "KtIface");
    let kt_sub_java = class_id(db, kt_view, "k", "KtSubJava");
    let call0 = SuperAccess::Call { arguments: 0 };

    // Java file: Java interface default is concrete, abstract is abstract, Object.clone/toString are concrete.
    assert_eq!(
        super_member_implementation(
            db,
            java_view,
            java_file,
            j_iface,
            member_id(db, java_view, j_iface, "defM"),
            &Name::new("defM"),
            call0
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            java_view,
            java_file,
            j_iface,
            member_id(db, java_view, j_iface, "absM"),
            &Name::new("absM"),
            call0
        ),
        Some(false)
    );
    assert_eq!(
        super_member_implementation(
            db,
            java_view,
            java_file,
            j_cls,
            obj_clone,
            &Name::new("clone"),
            call0
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            java_view,
            java_file,
            j_cls,
            obj_to_string,
            &Name::new("toString"),
            call0
        ),
        Some(true)
    );

    // Kotlin file: Object.toString() is concrete on class reaching Object, absent on interface;
    // Object.clone() is filtered out in Kotlin mode even on a class extending JavaClass.
    assert_eq!(
        super_member_implementation(
            db,
            kt_view,
            kt_file,
            kt_sub_java,
            obj_to_string,
            &Name::new("toString"),
            call0
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            kt_view,
            kt_file,
            kt_iface,
            obj_to_string,
            &Name::new("toString"),
            call0
        ),
        None
    );
    assert_eq!(
        super_member_implementation(
            db,
            kt_view,
            kt_file,
            kt_sub_java,
            obj_clone,
            &Name::new("clone"),
            call0
        ),
        None
    );
}

#[test]
fn super_member_implementation_handles_local_and_anonymous_classes() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    let (sf, java_file) = tdb.add_java(
        "public interface Worker { void run(); void pause(); }\n\
         public class Host {\n\
             void make() {\n\
                 abstract class LocalWorker implements Worker { public void run() {} }\n\
                 Worker w = new Worker() { public void run() {} public void pause() {} };\n\
             }\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, java_file);
    let worker = class_id(db, view, "", "Worker");
    let worker_run = member_id(db, view, worker, "run");
    let worker_pause = member_id(db, view, worker, "pause");

    let func = file_functions(db, sf)
        .iter()
        .copied()
        .find(|&f| {
            let b = &function_body(db, f).body;
            !b.local_classes.is_empty() && !b.anonymous_classes.is_empty()
        })
        .expect("make() body");
    let body = &function_body(db, func).body;
    let local_id = local_class_type_id(db, body, func, 0).expect("LocalWorker");
    let anon_id = anonymous_class_type_id(db, func, 0);
    let local_run = local_member_id(db, local_id, "run");
    let call0 = SuperAccess::Call { arguments: 0 };

    assert_eq!(
        super_member_implementation(
            db,
            view,
            java_file,
            local_id,
            worker_run,
            &Name::new("run"),
            call0
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            java_file,
            local_id,
            local_run,
            &Name::new("run"),
            call0
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            java_file,
            local_id,
            worker_pause,
            &Name::new("pause"),
            call0
        ),
        Some(false)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            java_file,
            anon_id,
            worker_run,
            &Name::new("run"),
            call0
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            java_file,
            anon_id,
            worker_pause,
            &Name::new("pause"),
            call0
        ),
        Some(true)
    );
}

#[test]
fn super_member_implementation_handles_java_map_default_and_mapped_kotlin_map() {
    let obj_cls = ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").major(52).no_super());
    let str_cls = ClassFileBuilder::build(&ClassSpec::new("java/lang/String").major(52));
    let map_cls = ClassFileBuilder::build(
        &ClassSpec::new("java/util/Map")
            .major(52)
            .access(ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT)
            .sig("<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/lang/Object;")
            .methods(&[
                MethodSpec::new(
                    "getOrDefault",
                    "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
                )
                .sig("(Ljava/lang/Object;TV;)TV;"),
                MethodSpec::new("abstractAddition", "(Ljava/lang/Object;)V")
                    .access(ACC_PUBLIC | ACC_ABSTRACT),
            ]),
    );

    let mut tdb = TestDb::new();
    tdb.add_kotlin("package kotlin\nopen class Any\n");
    let (_, kt_file) = tdb.add_kotlin(
        "package kotlin.collections\n\
         interface Map<K, out V>\n",
    );
    tdb.add_kotlin(
        "package app\n\
         abstract class SubJavaMap : java.util.Map<String, String>\n",
    );
    install_classes(
        &mut tdb,
        &[
            ("java/lang/Object", obj_cls),
            ("java/lang/String", str_cls),
            ("java/util/Map", map_cls),
        ],
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let kt_map = class_id(db, view, "kotlin.collections", "Map");
    let java_map = class_id(db, view, "java.util", "Map");
    let sub_java_map = class_id(db, view, "app", "SubJavaMap");
    let get_or_default = member_id(db, view, java_map, "getOrDefault");
    let abs_add = member_id(db, view, java_map, "abstractAddition");

    // Directly on java.util.Map or a subclass reaching java.util.Map: default is concrete, abstract is abstract.
    assert_eq!(
        super_member_implementation(
            db,
            view,
            kt_file,
            java_map,
            get_or_default,
            &Name::new("getOrDefault"),
            SuperAccess::Call { arguments: 2 }
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            kt_file,
            java_map,
            abs_add,
            &Name::new("abstractAddition"),
            SuperAccess::Call { arguments: 1 }
        ),
        Some(false)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            kt_file,
            sub_java_map,
            get_or_default,
            &Name::new("getOrDefault"),
            SuperAccess::Call { arguments: 2 }
        ),
        Some(true)
    );
    assert_eq!(
        super_member_implementation(
            db,
            view,
            kt_file,
            sub_java_map,
            abs_add,
            &Name::new("abstractAddition"),
            SuperAccess::Call { arguments: 1 }
        ),
        Some(false)
    );
    // On kotlin.collections.Map without a direct nominal edge to java.util.Map, owner_reach is None -> None.
    assert_eq!(
        super_member_implementation(
            db,
            view,
            kt_file,
            kt_map,
            get_or_default,
            &Name::new("getOrDefault"),
            SuperAccess::Call { arguments: 2 }
        ),
        None
    );
}

// ============================================================================
// delegated_interfaces
// ============================================================================

#[test]
fn delegated_interfaces_returns_only_by_delegated_supertypes_in_order() {
    let (tdb, file) = kotlin_workspace(
        "open class Base\n\
         interface A\n\
         interface B\n\
         interface C\n\
         interface Gen<T>\n\
         class Outer { interface Nested }\n\
         class Plain : Base(), A\n\
         class Single(a: A) : Base(), A by a, B\n\
         class Multi<T>(a: A, g: Gen<T>, n: Outer.Nested) : A by a, C, Gen<T> by g, Outer.Nested by n\n",
    );
    let db = tdb.db();
    let view = ClassViewKey::of_file(db, file);
    let a = class_id(db, view, "", "A");
    let gen_id = class_id(db, view, "", "Gen");
    let outer = class_id(db, view, "", "Outer");
    let nested = declared_nested_type_id_in(db, view, outer, "Nested").expect("Outer.Nested");

    assert!(delegated_interfaces(db, view, class_id(db, view, "", "Plain")).is_empty());
    assert_eq!(
        delegated_interfaces(db, view, class_id(db, view, "", "Single")),
        vec![a]
    );
    assert_eq!(
        delegated_interfaces(db, view, class_id(db, view, "", "Multi")),
        vec![a, gen_id, nested]
    );
}

#[test]
fn delegated_interfaces_handles_local_classes_unresolved_java_bytecode_and_jvm_view() {
    let obj_cls = ClassFileBuilder::build(&ClassSpec::new("java/lang/Object").major(52).no_super());
    let bin_cls = ClassFileBuilder::build(
        &ClassSpec::new("lib/Compiled")
            .major(52)
            .access(ACC_PUBLIC | ACC_SUPER),
    );

    let mut tdb = TestDb::new();
    let (_, java_file) = tdb.add_java("package app; public class JavaOwner {}");
    let (kt_sf, kt_file) = tdb.add_kotlin(
        "package app\n\
         interface Target\n\
         class KtDelegator(t: Target) : Target by t\n\
         class UnresolvedDelegator(x: Any) : MissingIface by x\n\
         fun host(t: Target) { class LocalDelegator : Target by t }\n",
    );
    install_classes(
        &mut tdb,
        &[("java/lang/Object", obj_cls), ("lib/Compiled", bin_cls)],
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);

    let target = class_id(db, kt_view, "app", "Target");
    let kt_delegator = class_id(db, kt_view, "app", "KtDelegator");
    let unres_delegator = class_id(db, kt_view, "app", "UnresolvedDelegator");
    let java_owner = class_id(db, java_view, "app", "JavaOwner");
    let compiled = class_id(db, java_view, "lib", "Compiled");
    let err_id = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("app", &["Err"]),
    );

    // Kotlin source delegator resolves both in Kotlin view and in Java view (via view.declared()).
    assert_eq!(
        delegated_interfaces(db, kt_view, kt_delegator),
        vec![target]
    );
    assert_eq!(
        delegated_interfaces(db, java_view, kt_delegator),
        vec![target]
    );
    assert!(delegated_interfaces(db, kt_view, unres_delegator).is_empty());

    // Local Kotlin class with `by` delegation.
    let func = file_functions(db, kt_sf)
        .iter()
        .copied()
        .find(|&f| !function_body(db, f).body.local_classes.is_empty())
        .expect("host() body");
    let local_id =
        local_class_type_id(db, &function_body(db, func).body, func, 0).expect("LocalDelegator");
    assert_eq!(delegated_interfaces(db, kt_view, local_id), vec![target]);

    // Java class, bytecode class, and error TypeId have no Kotlin delegated interfaces.
    assert!(delegated_interfaces(db, java_view, java_owner).is_empty());
    assert!(delegated_interfaces(db, kt_view, compiled).is_empty());
    assert!(delegated_interfaces(db, kt_view, err_id).is_empty());
}
