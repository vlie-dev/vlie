// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `annotations.rs`: Java annotation elements called from
//! Kotlin, Javadoc preservation, `to_kotlin` type rewrites (`Class<?>` ->
//! `KClass<*>`, `Class<? extends Foo>` non-null bound, non-`java.lang`
//! `p.Class` preserved, primitive arrays), nested Java annotations, and
//! non-dotted receiver rejection.

use vlie_core::Language::{Java, Kotlin};
use vlie_salsa::AvailabilityLevel::FullSemantic;

use crate::common::{active_summary, ordered_labels, workspace_help};

#[test]
fn javadoc_on_java_annotation_is_shown_on_kotlin_annotation_and_call() {
    let java = "\
package p;
/** Marks an endpoint with a route. */
public @interface Route {
    String value();
    int priority() default 0;
}
";
    let annotation_use = "\
import p.Route
@Route(|\"/home\")
class Controller
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Route.java", java, Java)],
        "src/Controller.kt",
        annotation_use,
        Kotlin,
    )
    .expect("Java annotation help");
    assert_eq!(
        active_summary(&help),
        ("Route(value: String, priority: Int)", Some(0))
    );
    let doc = help.signatures[0]
        .documentation
        .as_deref()
        .expect("Javadoc on Java annotation");
    assert!(
        doc.contains("Marks an endpoint"),
        "expected Javadoc on @Route, got: {doc:?}"
    );

    let call_use = "\
import p.Route
fun make() { Route(\"/home\", priority = |1) }
";
    let call_help = workspace_help(
        FullSemantic,
        &[("src/p/Route.java", java, Java)],
        "src/Make.kt",
        call_use,
        Kotlin,
    )
    .expect("Java annotation call help");
    assert_eq!(
        active_summary(&call_help),
        ("Route(value: String, priority: Int)", Some(1))
    );
    let call_doc = call_help.signatures[0]
        .documentation
        .as_deref()
        .expect("Javadoc on annotation call");
    assert!(
        call_doc.contains("Marks an endpoint"),
        "expected Javadoc on Route(...), got: {call_doc:?}"
    );
}

#[test]
fn java_class_and_fq_java_lang_class_rewrite_to_kclass() {
    let java = "\
package p;
public @interface Types {
    Class<?> simple();
    java.lang.Class<?> qualified();
}
";
    let kotlin = "\
import p.Types
@Types(simple = |Int::class)
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Types.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("Class<?> rewrite");
    assert_eq!(
        active_summary(&help),
        ("Types(simple: KClass<*>, qualified: KClass<*>)", Some(0))
    );
}

#[test]
fn qualifier_argument_class_rewrites_to_kclass_iteratively() {
    let outer = "\
package p;
public class Outer<T> {
    public class Inner<U> {}
}
";
    let java = "\
package p;
public @interface Carrier {
    Outer<Class<?>>.Inner<Class<String>> value();
}
";
    let kotlin = "\
import p.Carrier
@Carrier(|)
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[
            ("src/p/Outer.java", outer, Java),
            ("src/p/Carrier.java", java, Java),
        ],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("qualifier-argument Class rewrite");
    assert_eq!(
        active_summary(&help),
        ("Carrier(value: Inner<KClass<String>>)", Some(0))
    );
}

#[test]
fn bounded_wildcard_class_element_has_non_null_inner_bound() {
    let foo = "package p;\npublic class Foo {}\n";
    let java = "\
package p;
public @interface Target {
    Class<? extends Foo> value();
    Class<? extends Foo>[] others() default {};
}
";
    let kotlin = "\
import p.Target
@Target(|)
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[
            ("src/p/Foo.java", foo, Java),
            ("src/p/Target.java", java, Java),
        ],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("bounded wildcard Class element");
    let (label, active) = active_summary(&help);
    assert_eq!(active, Some(0), "label: {label}");
    assert_eq!(
        label,
        "Target(value: KClass<out Foo>, others: Array<KClass<out Foo>>)"
    );
    assert!(
        !label.contains('!'),
        "inner bound must be non-null without platform `!`: {label}"
    );
}

#[test]
fn non_java_lang_class_type_is_not_rewritten_to_kclass() {
    let custom_class = "\
package other;
public class Class {}
";
    let annotation = "\
package p;
public @interface Ref {
    other.Class value();
}
";
    let kotlin = "\
import p.Ref
@Ref(|)
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[
            ("src/other/Class.java", custom_class, Java),
            ("src/p/Ref.java", annotation, Java),
        ],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("non-java.lang Class element");
    let (label, active) = active_summary(&help);
    assert_eq!(active, Some(0), "label: {label}");
    assert!(
        !label.contains("KClass"),
        "other.Class must NOT be rewritten to KClass: {label}"
    );
    assert!(
        label.contains("Class"),
        "expected Class type in label: {label}"
    );
}

#[test]
fn primitive_array_elements_render_as_vararg_value_or_primitive_array() {
    let java = "\
package p;
public @interface Numbers {
    int[] value();
    int[] counts() default {};
    long[] ids() default {};
    boolean[] flags() default {};
}
";
    let kotlin = "\
import p.Numbers
@Numbers(1, |2)
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Numbers.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("primitive array annotation elements");
    assert_eq!(
        active_summary(&help),
        (
            "Numbers(vararg value: Int, counts: IntArray, ids: LongArray, flags: BooleanArray)",
            Some(0)
        )
    );
    assert!(
        !help.signatures[0].variadic,
        "variadic is only true when the vararg parameter is last"
    );

    let named = "\
import p.Numbers
@Numbers(1, counts = |[2, 3])
class Use
";
    let named_help = workspace_help(
        FullSemantic,
        &[("src/p/Numbers.java", java, Java)],
        "src/Use.kt",
        named,
        Kotlin,
    )
    .expect("named primitive array element");
    assert_eq!(active_summary(&named_help).1, Some(1));
}

#[test]
fn non_value_primitive_array_cannot_be_passed_positionally() {
    let java = "\
package p;
public @interface Counts {
    int[] counts();
}
";
    let positional = "\
import p.Counts
@Counts(|[1])
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Counts.java", java, Java)],
        "src/Use.kt",
        positional,
        Kotlin,
    )
    .expect("Counts annotation");
    assert_eq!(active_summary(&help), ("Counts(counts: IntArray)", None));
    assert!(!help.signatures[0].variadic);

    let named = "\
import p.Counts
@Counts(counts = |[1])
class Use
";
    let named_help = workspace_help(
        FullSemantic,
        &[("src/p/Counts.java", java, Java)],
        "src/Use.kt",
        named,
        Kotlin,
    )
    .expect("Counts named annotation");
    assert_eq!(
        active_summary(&named_help),
        ("Counts(counts: IntArray)", Some(0))
    );
}

#[test]
fn nested_java_annotation_works_in_annotation_and_call_form() {
    let java = "\
package p;
public class Outer {
    public @interface Ann {
        String value();
        int level() default 1;
    }
}
";
    let as_annotation = "\
import p.Outer
@Outer.Ann(\"x\", level = |2)
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Outer.java", java, Java)],
        "src/Use.kt",
        as_annotation,
        Kotlin,
    )
    .expect("nested @Outer.Ann");
    assert_eq!(
        active_summary(&help),
        ("Ann(value: String, level: Int)", Some(1))
    );

    let as_call = "\
import p.Outer
fun f() { Outer.Ann(\"x\", level = |2) }
";
    let call_help = workspace_help(
        FullSemantic,
        &[("src/p/Outer.java", java, Java)],
        "src/Use.kt",
        as_call,
        Kotlin,
    )
    .expect("nested Outer.Ann(...) call");
    assert_eq!(
        active_summary(&call_help),
        ("Ann(value: String, level: Int)", Some(1))
    );
}

#[test]
fn non_dotted_receiver_before_java_annotation_name_returns_none() {
    let java = "\
package p;
public class Outer {
    public @interface Ann {
        String value();
    }
}
";
    let kotlin = "\
import p.Outer
fun makeOuter(): Outer = Outer()
fun f() { makeOuter().Ann(|\"x\") }
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Outer.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    );
    assert_eq!(
        help, None,
        "foo().Ann(...) must not offer annotation elements"
    );
}

#[test]
fn static_members_on_java_annotation_are_excluded_from_elements() {
    let java = "\
package p;
public @interface Config {
    String DEFAULT = \"none\";
    String value() default DEFAULT;
    int retries() default 3;
}
";
    let kotlin = "\
import p.Config
@Config(|\"fast\")
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Config.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("Config annotation");
    assert_eq!(
        ordered_labels(&help),
        vec!["Config(value: String, retries: Int)"]
    );
    assert_eq!(help.signatures[0].active_parameter, Some(0));
}

#[test]
fn value_element_is_sorted_first_regardless_of_declaration_order() {
    let java = "\
package p;
public @interface Ordered {
    int alpha() default 0;
    boolean beta() default false;
    String value();
    long gamma() default 1L;
}
";
    let kotlin = "\
import p.Ordered
@Ordered(|\"first\", gamma = 2L)
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Ordered.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("Ordered annotation");
    assert_eq!(
        active_summary(&help),
        (
            "Ordered(value: String, alpha: Int, beta: Boolean, gamma: Long)",
            Some(0)
        )
    );
}

#[test]
fn kotlin_annotation_class_uses_constructor_not_java_elements() {
    let kotlin = "\
annotation class Note(val title: String, val priority: Int = 1)
@Note(|\"hello\", 2)
class Use
";
    let help = workspace_help(FullSemantic, &[], "src/Use.kt", kotlin, Kotlin)
        .expect("Kotlin annotation constructor");
    assert_eq!(
        active_summary(&help),
        ("Note(title: String, priority: Int)", Some(0))
    );

    let second_positional = "\
annotation class Note(val title: String, val priority: Int = 1)
@Note(\"hello\", |2)
class Use
";
    let second_help = workspace_help(FullSemantic, &[], "src/Use.kt", second_positional, Kotlin)
        .expect("Kotlin annotation second positional param");
    assert_eq!(
        active_summary(&second_help),
        ("Note(title: String, priority: Int)", Some(1))
    );
}

#[test]
fn kotlin_typealias_to_java_annotation_shows_java_elements() {
    let java = "\
package p;
public @interface Tag {
    String[] value();
    int weight() default 1;
}
";
    let kotlin = "\
import p.Tag
typealias Label = Tag
@Label(\"a\", |\"b\")
class Use
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Tag.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("typealias to Java annotation");
    assert_eq!(
        active_summary(&help),
        ("Tag(vararg value: String, weight: Int)", Some(0))
    );
}
