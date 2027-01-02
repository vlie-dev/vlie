// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `candidates.rs`: direct `call_resolution`, unfinished bare
//! Kotlin constructors, Java anonymous class constructors, `super(...)`
//! skipping interfaces, nested class constructors via outer name, Java vs
//! Kotlin inner-class shadowing, unresolved subtype matching, array receivers,
//! private superclass hiding, and multi-level Kotlin override deduplication.

use rowan::{TextRange, TextSize};
use vlie_core::Language::{Java, Kotlin};
use vlie_ide_signature::{Call, call_resolution};
use vlie_ide_symbol_queries::access::Access;
use vlie_salsa::AvailabilityLevel::FullSemantic;
use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

use crate::common::{
    active_summary, cursor, ordered_labels, resolve_at, semantic_file, single_help, sorted_labels,
};

#[test]
fn call_resolution_returns_members_default_constructor_and_none() {
    let (db, file, offset) = semantic_file(
        Java,
        "class A { void f(int a) {} void f(String s) {} void u() { f(|1); } }",
    );
    let (_, _, resolved) = resolve_at(&db, file, offset).expect("Java member call");
    match resolved {
        Call::Members(call) => {
            assert!(call.resolved.is_some(), "expected resolved overload");
            assert_eq!(call.overloads.len(), 2, "expected both overloads");
        }
        Call::DefaultConstructor(_) => panic!("expected Call::Members"),
    }

    let (db, file, offset) = semantic_file(Kotlin, "class Plain\nfun u() = Plain(|)");
    let (_, _, resolved) = resolve_at(&db, file, offset).expect("Kotlin default ctor");
    assert!(
        matches!(resolved, Call::DefaultConstructor(_)),
        "expected Call::DefaultConstructor"
    );

    // Out-of-range TextRange returns None.
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let access = Access::at(db.db(), file, &root, offset);
    let huge = TextRange::new(TextSize::from(9000), TextSize::from(9010));
    assert!(call_resolution(&access, huge).is_none());
}

#[test]
fn unfinished_bare_kotlin_constructor_with_zero_args_lists_all_constructors() {
    let source = "\
class Box(val a: Int) {
    constructor(a: Int, b: String) : this(a)
    constructor(flag: Boolean) : this(0)
}
fun f() { Box(|) }
";
    let help = single_help(FullSemantic, Kotlin, source).expect("bare unfinished Box()");
    assert_eq!(
        sorted_labels(&help),
        vec![
            "Box(a: Int)",
            "Box(a: Int, b: String)",
            "Box(flag: Boolean)",
        ]
    );
}

#[test]
fn java_anonymous_class_lists_multiple_superclass_constructors() {
    let source = "\
class Base {
    Base(int a) {}
    Base(int a, String b) {}
}
class Use {
    void f() {
        new Base(1, |\"x\") {};
    }
}
";
    let help = single_help(FullSemantic, Java, source).expect("anonymous class constructors");
    assert_eq!(
        sorted_labels(&help),
        vec!["Base(int a)", "Base(int a, String b)"]
    );
    assert_eq!(active_summary(&help), ("Base(int a, String b)", Some(1)));

    let incomplete = "\
class Base {
    Base(int a) {}
    Base(int a, String b) {}
}
class Use {
    void f() {
        new Base(|) {};
    }
}
";
    let help_empty = single_help(FullSemantic, Java, incomplete).expect("incomplete anon ctor");
    assert_eq!(
        sorted_labels(&help_empty),
        vec!["Base(int a)", "Base(int a, String b)"]
    );
}

#[test]
fn java_anonymous_interface_implementation_returns_none() {
    let source = "\
interface MyInterface {
    void run();
}
class Use {
    void f() {
        new MyInterface(|) {};
    }
}
";
    assert_eq!(single_help(FullSemantic, Java, source), None);
}

#[test]
fn kotlin_secondary_constructor_super_and_this_delegations_list_constructors() {
    let super_src = "\
open class Base(a: Int) {
    constructor(a: Int, b: String) : this(a)
}
class Sub : Base {
    constructor(x: Int) : super(|x)
}
";
    let super_help = single_help(FullSemantic, Kotlin, super_src).expect("Kotlin super(...)");
    assert_eq!(
        sorted_labels(&super_help),
        vec!["Base(a: Int)", "Base(a: Int, b: String)"]
    );
    assert_eq!(active_summary(&super_help), ("Base(a: Int)", Some(0)));

    let this_src = "\
class Holder(a: Int) {
    constructor(a: Int, b: String) : this(|a)
}
";
    let this_help = single_help(FullSemantic, Kotlin, this_src).expect("Kotlin this(...)");
    assert_eq!(
        sorted_labels(&this_help),
        vec!["Holder(a: Int)", "Holder(a: Int, b: String)"]
    );
    assert_eq!(active_summary(&this_help), ("Holder(a: Int)", Some(0)));
}

#[test]
fn java_super_delegation_skips_interfaces_and_lists_superclass_constructors() {
    let source = "\
interface First { void a(); }
interface Second { void b(); }
class S {}
class Parent<T> {
    Parent(T value) {}
    Parent(T value, int count) {}
}
class Child extends Parent<S> implements First, Second {
    Child() {
        super(|);
    }
}
";
    let help = single_help(FullSemantic, Java, source).expect("Java super() skipping interfaces");
    assert_eq!(
        sorted_labels(&help),
        vec!["Parent(S value)", "Parent(S value, int count)"]
    );
}

#[test]
fn nested_class_constructor_via_outer_class_name_lists_constructors() {
    let kotlin = "\
class Outer {
    class Inner(a: Int) {
        constructor(a: Int, b: String) : this(a)
    }
}
fun f() { Outer.Inner(|) }
";
    let kt_help = single_help(FullSemantic, Kotlin, kotlin).expect("Kotlin Outer.Inner()");
    assert_eq!(
        sorted_labels(&kt_help),
        vec!["Inner(a: Int)", "Inner(a: Int, b: String)"]
    );

    let java = "\
class Outer {
    static class Inner {
        Inner(int a) {}
        Inner(int a, String b) {}
    }
}
class Use {
    void f() {
        new Outer.Inner(|);
    }
}
";
    let java_help = single_help(FullSemantic, Java, java).expect("Java new Outer.Inner()");
    assert_eq!(
        sorted_labels(&java_help),
        vec!["Inner(int a)", "Inner(int a, String b)"]
    );
}

#[test]
fn java_inner_class_shadows_outer_method_while_kotlin_inner_includes_both() {
    let java = "\
class Outer {
    void ping(String s) {}
    class Inner {
        void ping(int n) {}
        void use() {
            ping(|);
        }
    }
}
";
    let java_help = single_help(FullSemantic, Java, java).expect("Java inner shadowing");
    assert_eq!(
        ordered_labels(&java_help),
        vec!["ping(int n)"],
        "Java inner class must shadow outer same-named method"
    );

    let kotlin = "\
class Outer {
    fun ping(s: String, flag: Boolean) {}
    inner class Inner {
        fun ping(n: Int, m: Int) {}
        fun use() {
            ping(true, \"a\", 1, |)
        }
    }
}
";
    let kt_help = single_help(FullSemantic, Kotlin, kotlin).expect("Kotlin inner + outer");
    assert_eq!(
        sorted_labels(&kt_help),
        vec!["ping(n: Int, m: Int)", "ping(s: String, flag: Boolean)"],
        "Kotlin inner class must include outer overloads"
    );

    // A non-inner nested class in Kotlin has no implicit outer receiver and
    // must NOT offer outer instance overloads.
    let kt_nested = "\
class Outer {
    fun ping(s: String) {}
    class Nested {
        fun ping(n: Int) {}
        fun use() {
            ping(|)
        }
    }
}
";
    let nested_help = single_help(FullSemantic, Kotlin, kt_nested).expect("Kotlin nested");
    assert_eq!(
        ordered_labels(&nested_help),
        vec!["ping(n: Int)"],
        "Kotlin non-inner nested class must not include outer instance overloads"
    );

    // An inner class that inherits from its enclosing class must not duplicate
    // inherited overloads.
    let kt_dup = "\
open class Outer {
    fun ping(s: String) {}
    inner class Inner : Outer() {
        fun ping(n: Int) {}
        fun use() {
            ping(|)
        }
    }
}
";
    let dup_help = single_help(FullSemantic, Kotlin, kt_dup).expect("Kotlin inner : outer");
    assert_eq!(
        sorted_labels(&dup_help),
        vec!["ping(n: Int)", "ping(s: String)"],
        "inherited overload must not be duplicated across inner and outer"
    );
}

#[test]
fn kotlin_unresolved_call_selects_closest_overload_by_argument_subtype() {
    let source = "\
open class Base
class Sub : Base()
class Other
fun handle(o: Other, n: Int = 0) {}
fun handle(b: Base, n: Int = 0) {}
fun f(sub: Sub) {
    handle(sub, |)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("subtype closest overload");
    assert_eq!(active_summary(&help), ("handle(b: Base, n: Int)", Some(1)));
}

#[test]
fn java_array_receiver_resolves_object_methods() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let (offset, source) = cursor("class A { void f(int[] arr) { arr.equals(|); } }");
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), vec![jdk.clone()].into());
    db.db_mut().set_classpath(classpath);
    let file = db.add_file_lang(&source, Java).0;
    db.seal_workspace();
    let help =
        vlie_ide_signature::signature_help(db.db(), file, offset).expect("Java array equals()");
    let labels = ordered_labels(&help);
    assert!(
        labels.iter().any(|l| l.contains("equals(")),
        "expected Object.equals on Java array: {labels:?}"
    );
}

#[test]
fn kotlin_array_receiver_resolves_kotlin_array_methods() {
    let Some(stdlib) = vlie_binary_archives::detect_kotlin_stdlib() else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let (offset, source) = cursor("fun f(arr: Array<Int>) { arr.get(|) }");
    let mut db = TestDb::new();
    let classpath = ClasspathInput::new(db.db(), vec![JarEntry::new(stdlib, [91; 16])].into());
    db.db_mut().set_classpath(classpath);
    let file = db.add_file_lang(&source, Kotlin).0;
    db.seal_workspace();
    let help =
        vlie_ide_signature::signature_help(db.db(), file, offset).expect("Kotlin Array.get()");
    let labels = ordered_labels(&help);
    assert!(
        labels.iter().any(|l| l.contains("get(index: Int)")),
        "expected Array.get(index: Int): {labels:?}"
    );
}

#[test]
fn private_superclass_method_is_not_visible_in_subclass() {
    let java = "\
class Base {
    private void secret(int x) {}
    void secret(String s) {}
}
class Sub extends Base {
    void f() {
        secret(|);
    }
}
";
    let java_help = single_help(FullSemantic, Java, java).expect("Java subclass secret");
    assert_eq!(ordered_labels(&java_help), vec!["secret(String s)"]);

    let kotlin = "\
open class Base {
    private fun secret(x: Int) {}
    fun secret(s: String) {}
}
class Sub : Base() {
    fun f() {
        secret(|)
    }
}
";
    let kt_help = single_help(FullSemantic, Kotlin, kotlin).expect("Kotlin subclass secret");
    assert_eq!(ordered_labels(&kt_help), vec!["secret(s: String)"]);
}

#[test]
fn multi_level_kotlin_override_deduplicates_across_hierarchy() {
    let source = "\
open class Grand {
    open fun step(a: Int) {}
    fun step(label: String) {}
}
open class Mid : Grand() {
    override fun step(a: Int) {}
}
class Leaf : Mid() {
    override fun step(a: Int) {}
}
fun f(leaf: Leaf) {
    leaf.step(|)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("multi-level override dedup");
    assert_eq!(
        sorted_labels(&help),
        vec!["step(a: Int)", "step(label: String)"],
        "overridden step(a: Int) must appear only once across 3 levels"
    );
}

#[test]
fn java_override_deduplicates_across_generic_superclass() {
    let source = "\
class S {}
class Base<T> {
    void put(T item) {}
    void put(int idx, T item) {}
}
class Sub extends Base<S> {
    @Override
    void put(S item) {}
}
class Use {
    void f(Sub sub) {
        sub.put(|);
    }
}
";
    let help = single_help(FullSemantic, Java, source).expect("Java generic override dedup");
    assert_eq!(
        sorted_labels(&help),
        vec!["put(S item)", "put(int idx, S item)"]
    );
}

#[test]
fn kotlin_safe_call_unwraps_nullable_receiver_for_members_and_extensions() {
    let source = "\
class Box(val n: Int) {
    fun bump(delta: Int) {}
}
fun Box.scale(factor: Int, label: String) {}
fun f(b: Box?) {
    b?.bump(|1)
}
";
    let member_help = single_help(FullSemantic, Kotlin, source).expect("safe call member");
    assert_eq!(active_summary(&member_help), ("bump(delta: Int)", Some(0)));

    let ext_source = "\
class Box(val n: Int)
fun Box.scale(factor: Int, label: String) {}
fun f(b: Box?) {
    b?.scale(2, |\"x\")
}
";
    let ext_help = single_help(FullSemantic, Kotlin, ext_source).expect("safe call extension");
    assert_eq!(
        active_summary(&ext_help),
        ("scale(factor: Int, label: String)", Some(1))
    );
}

#[test]
fn kotlin_object_and_companion_allow_member_calls_through_type_name() {
    let source = "\
object Registry {
    fun register(key: String, value: Int) {}
}
class Service {
    companion object {
        fun start(port: Int, host: String) {}
    }
}
fun f() {
    Registry.register(\"k\", |1)
}
";
    let obj_help = single_help(FullSemantic, Kotlin, source).expect("object method call");
    assert_eq!(
        active_summary(&obj_help),
        ("register(key: String, value: Int)", Some(1))
    );

    let comp_source = "\
class Service {
    companion object {
        fun start(port: Int, host: String) {}
    }
}
fun f() {
    Service.start(8080, |\"localhost\")
}
";
    let comp_help = single_help(FullSemantic, Kotlin, comp_source).expect("companion method call");
    assert_eq!(
        active_summary(&comp_help),
        ("start(port: Int, host: String)", Some(1))
    );
}

#[test]
fn kotlin_unresolved_call_matches_vararg_overload_by_element_subtype() {
    let source = "\
open class Animal
class Dog : Animal()
fun feed(title: String, vararg items: String) {}
fun feed(title: String, vararg pets: Animal) {}
fun f(dog: Dog) {
    feed(\"lunch\", dog, |)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("vararg subtype match");
    assert_eq!(
        active_summary(&help),
        ("feed(title: String, vararg pets: Animal)", Some(1))
    );
}
