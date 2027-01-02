// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type arguments of a written Kotlin type against the bounds of the type
//! parameters they fill. kotlinc 2.5.0 gives the verdict of each source.

use vlie_analysis_declarations_kotlin::semantic::generics::KotlinTypeArgBoundsCheck;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind::KUpperBoundViolated as Violated;
use vlie_salsa::TestDb;

use crate::marked::{Expected, Fixture, reports_of};

const CLASSES: &str = "class Num<T : Number>
class Both<T> where T : Number, T : Comparable<T>
class Pair2<A, B : CharSequence>
class Hold { open class Base; class Sub : Base() }
class Held<T : Hold.Base>
class Outer<T : Number> { inner class In<S : CharSequence> }
typealias Txt = String
typealias Swap<B> = Pair2<Int, B>
typealias First<A> = Pair2<A, String>
open class Base<X>
interface Face
class Impl : Base<Int>(), Face
enum class Kind : Face { One }
class OfAlias<T : Txt>
class OfFace<T : Face>
class OfBase<T : Base<Int>>
class OfEnum<T : Enum<T>>
class OfAny<T : Any>
class Dependent<A, B : A>
class NumQ<T : Number?>
class Free<T>
class OfFun<T : () -> Unit>
class OfFunQ<T : (() -> Unit)?>
class OfFun1<T : (Int) -> Int>
class OfSuspend<T : suspend () -> Unit>
typealias IntQ = Int?
typealias Action = () -> Unit
abstract class DoesIt : () -> Unit
abstract class Counts : (Int) -> Int\n";

fn bounds() -> Fixture {
    Fixture::new(|| Box::new(KotlinTypeArgBoundsCheck)).with("Classes.kt", CLASSES)
}

#[track_caller]
fn all_report(cases: &[(&str, &[Expected<'_>])]) {
    for (source, expected) in cases {
        bounds().reports(source, expected);
    }
}

#[test]
fn an_argument_inside_its_bounds_is_silent() {
    for source in [
        "fun f(x: Num<Int>, y: Num<Number>, z: Num<Int>?) {}",
        "fun f(x: Both<Int>, y: Both<Double>) {}",
        "fun f(x: Held<Hold.Base>, y: Held<Hold.Sub>) {}",
        "fun f(x: Num<out Int>, y: Num<*>) {}",
        "fun f(x: Outer<Int>.In<String>) {}",
        "fun f(x: List<String>) {}",
        // `Nothing` is a subtype of every bound.
        "fun f(x: Num<Nothing>) {}",
    ] {
        bounds().silent(source);
    }
}

#[test]
fn an_argument_outside_its_bound_names_itself_the_parameter_and_the_bound() {
    all_report(&[
        (
            "fun f(x: Num<«String»>) {}",
            &[(Violated, &["String", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«Txt»>) {}",
            &[(Violated, &["Txt", "T", "Number"])],
        ),
        (
            "fun f(x: Pair2<Int, «Int»>) {}",
            &[(Violated, &["Int", "B", "CharSequence"])],
        ),
        (
            "fun f(x: Held<«String»>) {}",
            &[(Violated, &["String", "T", "Base"])],
        ),
        (
            "fun f(x: List<Num<«String»>>) {}",
            &[(Violated, &["String", "T", "Number"])],
        ),
        (
            "fun Num<«String»>.f() {}",
            &[(Violated, &["String", "T", "Number"])],
        ),
        (
            "class C<S : Num<«String»>>",
            &[(Violated, &["String", "T", "Number"])],
        ),
    ]);
}

#[test]
fn a_projected_or_parenthesized_argument_is_held_to_the_bound() {
    all_report(&[
        (
            "fun f(x: Num<«out String»>) {}",
            &[(Violated, &["String", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«in String»>) {}",
            &[(Violated, &["String", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«(String)»>) {}",
            &[(Violated, &["String", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«@Suppress(\"\") String»>) {}",
            &[(Violated, &["String", "T", "Number"])],
        ),
    ]);
}

#[test]
fn only_the_first_of_several_bounds_an_argument_breaks_is_reported() {
    all_report(&[
        (
            "fun f(x: Both<«List<Int>»>) {}",
            &[(Violated, &["List", "T", "Number"])],
        ),
        (
            "fun f(x: Both<«Number»>) {}",
            &[(Violated, &["Number", "T", "Comparable"])],
        ),
    ]);
}

#[test]
fn each_name_of_a_qualified_type_holds_its_own_arguments() {
    bounds().reports(
        "fun f(x: Outer<«String»>.In<«Int»>) {}",
        &[
            (Violated, &["String", "T", "Number"]),
            (Violated, &["Int", "S", "CharSequence"]),
        ],
    );
}

#[test]
fn the_bounds_of_a_java_class_hold_too() {
    bounds()
        .with("Base.java", "public class Base {}")
        .with("Jar.java", "public class Jar<E extends Base> {}")
        .reports(
            "class Sub : Base()\nfun f(x: Jar<Sub>, y: Jar<«String»>, z: Jar<Sub?>) {}",
            &[(Violated, &["String", "E", "Base"])],
        );
}

/// A bound can be any kind of type, and is met through supertypes.
#[test]
fn a_bound_is_met_by_its_class_and_those_beneath_it() {
    all_report(&[
        (
            "fun f(x: OfAlias<String>, y: OfAlias<«Int»>) {}",
            &[(Violated, &["Int", "T", "String"])],
        ),
        (
            "fun f(x: OfFace<Impl>, y: OfFace<Kind>, z: OfFace<«String»>) {}",
            &[(Violated, &["String", "T", "Face"])],
        ),
        (
            "fun f(x: OfBase<Impl>, y: OfBase<Base<Int>>, z: OfBase<«String»>) {}",
            &[(Violated, &["String", "T", "Base"])],
        ),
        (
            "fun f(x: OfEnum<Kind>, y: OfEnum<«String»>) {}",
            &[(Violated, &["String", "T", "Enum"])],
        ),
        ("fun f(x: OfAny<Impl>, y: OfAny<Txt>) {}", &[]),
    ]);
}

#[test]
fn every_written_type_of_a_declaration_is_held_to_its_bounds() {
    for source in [
        "val a: Num<«String»>? = null",
        "fun f(): Num<«String»>? = null",
        "class C : Base<Num<«String»>>()",
        "class C(val x: Num<«String»>)",
        "typealias A = Num<«String»>",
        "val a: (Num<«String»>) -> Unit = {}",
        "fun f() = emptyList<Num<«String»>>()",
        "val f = { x: Num<«String»> -> x }",
    ] {
        bounds().reports(source, &[(Violated, &["String", "T", "Number"])]);
    }
}

/// An argument that breaks its bound is a type with arguments of its own.
#[test]
fn nested_arguments_are_each_held_to_their_own_bounds() {
    bounds().reports(
        "fun f(x: Num<«Num<«String»>»>) {}",
        &[
            (Violated, &["Num", "T", "Number"]),
            (Violated, &["String", "T", "Number"]),
        ],
    );
    bounds().reports(
        "fun f(x: Pair2<Num<«String»>, «Num<Int>»>) {}",
        &[
            (Violated, &["String", "T", "Number"]),
            (Violated, &["Num", "B", "CharSequence"]),
        ],
    );
}

/// The one argument of `First` fills the unbounded parameter of `Pair2`, and
/// that of `Swap` the other one: where each goes is the alias's own matter.
#[test]
fn the_arguments_of_a_typealias_are_not_those_of_its_class() {
    bounds().silent("fun f(x: First<Int>, y: Swap<String>) {}");
}

/// A nullable type is beneath a nullable bound alone, and `T : Any` is the way
/// to ask for a type that isn't.
#[test]
fn a_nullable_argument_needs_a_nullable_bound() {
    all_report(&[
        (
            "fun f(x: Num<«Int?»>) {}",
            &[(Violated, &["Int?", "T", "Number"])],
        ),
        (
            "fun f(x: OfAny<«String?»>) {}",
            &[(Violated, &["String?", "T", "Any"])],
        ),
        (
            "fun f(x: Both<«Int?»>) {}",
            &[(Violated, &["Int?", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«(Int?)»>) {}",
            &[(Violated, &["Int?", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«out Int?»>) {}",
            &[(Violated, &["Int?", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«in Int?»>) {}",
            &[(Violated, &["Int?", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«Nothing?»>) {}",
            &[(Violated, &["Nothing?", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«IntQ»>) {}",
            &[(Violated, &["IntQ", "T", "Number"])],
        ),
        (
            "fun f(x: OfAny<«List<Int>?»>) {}",
            &[(Violated, &["List?", "T", "Any"])],
        ),
        (
            "fun f(x: NumQ<«String?»>) {}",
            &[(Violated, &["String?", "T", "Number"])],
        ),
        (
            "class C : Base<Num<«Int?»>>()",
            &[(Violated, &["Int?", "T", "Number"])],
        ),
    ]);
    for source in [
        "fun f(x: NumQ<Int?>, y: NumQ<IntQ>, z: NumQ<Nothing?>) {}",
        "fun f(x: Free<Int?>, y: Free<IntQ>) {}",
        // The type that has the argument is nullable, and the argument isn't.
        "fun f(x: Num<Int>?) {}",
        "fun f(x: Num<Nothing>) {}",
    ] {
        bounds().silent(source);
    }
}

#[test]
fn a_function_type_is_the_class_of_its_arity() {
    all_report(&[
        (
            "fun f(x: Num<«() -> Unit»>) {}",
            &[(Violated, &["()->Unit", "T", "Number"])],
        ),
        (
            "fun f(x: Num<«Action»>) {}",
            &[(Violated, &["Action", "T", "Number"])],
        ),
        (
            "fun f(x: OfAny<«(() -> Unit)?»>) {}",
            &[(Violated, &["(()->Unit)?", "T", "Any"])],
        ),
        (
            "fun f(x: OfFun1<«(String) -> Int»>) {}",
            &[(Violated, &["(String)->Int", "T", "(Int) -> Int"])],
        ),
        (
            "fun f(x: OfFun1<«(Int) -> String»>) {}",
            &[(Violated, &["(Int)->String", "T", "(Int) -> Int"])],
        ),
        (
            "fun f(x: OfFun<«String»>) {}",
            &[(Violated, &["String", "T", "() -> Unit"])],
        ),
        (
            "fun f(x: OfFun<«Counts»>) {}",
            &[(Violated, &["Counts", "T", "() -> Unit"])],
        ),
        (
            "fun f(x: OfFun<«(Int) -> Unit»>) {}",
            &[(Violated, &["(Int)->Unit", "T", "() -> Unit"])],
        ),
        (
            "fun f(x: OfFun<«(() -> Unit)?»>) {}",
            &[(Violated, &["(()->Unit)?", "T", "() -> Unit"])],
        ),
        (
            "fun f(x: OfFun<«suspend () -> Unit»>) {}",
            &[(Violated, &["suspend()->Unit", "T", "() -> Unit"])],
        ),
        (
            "fun f(x: OfSuspend<«() -> Unit»>) {}",
            &[(Violated, &["()->Unit", "T", "suspend () -> Unit"])],
        ),
    ]);
    for source in [
        "fun f(x: OfAny<() -> Unit>, y: Free<(() -> Unit)?>) {}",
        "fun f(x: OfFun<() -> Unit>, y: OfFun<Action>, z: OfFun<DoesIt>) {}",
        "fun f(x: OfFunQ<(() -> Unit)?>, y: OfFunQ<() -> Unit>) {}",
        // A receiver is the first parameter.
        "fun f(x: OfFun1<(Int) -> Int>, y: OfFun1<Int.() -> Int>) {}",
        "fun f(x: OfFun1<(Any) -> Int>) {}",
        "fun f(x: OfSuspend<suspend () -> Unit>) {}",
    ] {
        bounds().silent(source);
    }
}

/// kotlinc 2.5.0 reports an argument where the row of a bound has an `x`.
#[test]
fn each_kind_of_argument_meets_each_kind_of_bound_as_kotlinc_says() {
    const ARGUMENTS: [&str; 19] = [
        "Int",
        "Int?",
        "IntQ",
        "String",
        "Impl",
        "Impl?",
        "Kind",
        "Nothing",
        "Nothing?",
        "Action",
        "Action?",
        "DoesIt",
        "() -> Unit",
        "(() -> Unit)?",
        "Int.() -> Int",
        "suspend () -> Unit",
        "Any",
        "Any?",
        "*",
    ];
    for (bound, verdicts) in [
        ("Any", ".xx..x..x.x..x...x."),
        ("Any?", "..................."),
        ("Number", ".xxxxxx.xxxxxxxxxx."),
        ("Number?", "...xxxx..xxxxxxxxx."),
        ("CharSequence", "xxx.xxx.xxxxxxxxxx."),
        ("Face", "xxxx.x..xxxxxxxxxx."),
        ("Face?", "xxxx.....xxxxxxxxx."),
        ("Enum<Kind>", "xxxxxx..xxxxxxxxxx."),
        ("() -> Unit", "xxxxxxx.x.x..xxxxx."),
        ("(() -> Unit)?", "xxxxxxx.......xxxx."),
        ("(Int) -> Int", "xxxxxxx.xxxxxx.xxx."),
        ("suspend () -> Unit", "xxxxxxx.xxxxxxx.xx."),
    ] {
        let mut text = String::new();
        for argument in ARGUMENTS {
            text += &format!("val x: Bound<{argument}>? = null\n");
        }
        let expected: Vec<_> = (0..)
            .zip(ARGUMENTS)
            .zip(verdicts.chars())
            .filter_map(|(place, verdict)| (verdict == 'x').then_some(place))
            .map(|(line, argument)| (line, Violated, argument))
            .collect();
        text += &format!("class Bound<T : {bound}>\n");
        assert_eq!(bounds().kinds(&text), expected, "{bound}");
    }
}

/// The declared bounds of a type parameter determine its nullability.
#[test]
fn a_type_parameter_marked_nullable_needs_a_nullable_bound() {
    bounds().reports(
        "fun <T : Number> f(x: Num<«T?»>) {}",
        &[(Violated, &["T?", "T", "Number"])],
    );
    all_report(&[
        (
            "fun <T> f(x: OfAny<«T»>) {}",
            &[(Violated, &["T", "T", "Any"])],
        ),
        (
            "fun <T : Number?> f(x: Num<«T»>) {}",
            &[(Violated, &["T", "T", "Number"])],
        ),
        (
            "fun <T : CharSequence> f(x: Num<«T»>) {}",
            &[(Violated, &["T", "T", "Number"])],
        ),
    ]);
    for source in [
        "fun <T : Number> f(x: Num<T>, y: NumQ<T?>) {}",
        "fun <T : Number?> f(x: NumQ<T>, y: Num<T & Any>) {}",
    ] {
        bounds().silent(source);
    }
}

/// The local class has its own identity and supertypes.
#[test]
fn a_local_class_is_not_judged_by_an_outer_namesake() {
    bounds().reports(
        "fun f() { class String : Number2()\n val x: Num<«String»>? = null }
open class Number2",
        &[(Violated, &["String", "T", "Number"])],
    );
    bounds().silent(
        "fun f() { open class Number\n class Box<T : Number>
class Sub : Number()\n val x: Box<Sub>? = null }",
    );
    bounds().reports("fun f() { open class Number2; class Box<T : Number2>; class Other; val x: Box<«Other»>? = null }",
        &[(Violated, &["Other", "T", "Number2"])]);
    bounds().reports(
        "fun f() { class Local\n val x: Num<«Local?»>? = null }",
        &[(Violated, &["Local?", "T", "Number"])],
    );
    bounds().reports(
        "fun f() { class Box<T : Number>\n val x: Num<«String»>? = null }",
        &[(Violated, &["String", "T", "Number"])],
    );
}

/// `KClass<T?>` is another report, at the same argument.
#[test]
fn the_nullable_argument_of_a_class_literal_type_is_left_to_its_own_check() {
    bounds().silent("fun f(x: kotlin.reflect.KClass<Int?>) {}");
}

#[test]
fn an_argument_of_an_unknown_class_or_a_wrong_number_of_them_is_not_judged() {
    for source in [
        "fun f(x: Num<Missing>, y: Missing<String>) {}",
        "fun f(x: Num<String, String>) {}",
        "fun f(x: Pair2<Int>) {}",
        "fun <T : Number> f(x: Num<T>) {}",
    ] {
        bounds().silent(source);
    }
    bounds().malformed().silent("fun f(x: Num<>) {}");
}

#[test]
fn a_script_holds_its_arguments_to_bounds_too() {
    bounds().script().reports(
        "val x: Num<«Int?»>? = null\nclass Own<T : () -> Unit>\nval y: Own<«Num<Int>»>? = null",
        &[
            (Violated, &["Int?", "T", "Number"]),
            (Violated, &["Num", "T", "() -> Unit"]),
        ],
    );
}

/// The file with the argument isn't edited: the bound of a class in another
/// file is, then the typealias the argument names.
#[test]
fn an_edit_of_the_bound_or_of_the_alias_changes_the_verdict_elsewhere() {
    let mut db = TestDb::new();
    let (class, _) = db.add_file_at("Class.kt", "class C<T : Number>", Language::Kotlin);
    let (alias, _) = db.add_file_at("Alias.kt", "typealias A = Int", Language::Kotlin);
    let (user, _) = db.add_file_at("User.kt", "val x: C<A>? = null", Language::Kotlin);
    db.seal_workspace();
    let broken = |db: &TestDb| -> Vec<String> {
        reports_of(db, user, Box::new(KotlinTypeArgBoundsCheck))
            .into_iter()
            .map(|(.., args)| args.join(" "))
            .collect()
    };
    assert_eq!(broken(&db), [""; 0]);
    db.set_file_text(class, "class C<T : CharSequence>");
    assert_eq!(broken(&db), ["A T CharSequence"]);
    db.set_file_text(alias, "typealias A = String");
    assert_eq!(broken(&db), [""; 0]);
    db.set_file_text(alias, "typealias A = String?");
    assert_eq!(broken(&db), ["A T CharSequence"]);
    db.set_file_text(class, "class C<T : CharSequence?>");
    assert_eq!(broken(&db), [""; 0]);
}

#[test]
fn sibling_bounds_are_substituted_before_comparison() {
    bounds().reports(
        "fun f(x: Dependent<Number, Int>, y: Dependent<String, «Int»>) {}",
        &[(Violated, &["Int", "B", "String"])],
    );
    bounds().reports(
        "fun f(x: OfBase<«Base<String>»>) {}",
        &[(Violated, &["Base", "T", "Base"])],
    );
}

const BINARY_ANNOTATIONS: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/relocated-annotations.jar");

#[test]
fn binary_bounds_are_resolved_in_their_archive() {
    let binary = bounds().archive("/virtual/relocated-annotations.jar", BINARY_ANNOTATIONS);
    binary.reports(
        "import shaded.ann.*\nfun f(x: AnnotatedHolder<Foo>, y: AnnotatedHolder<«Klass»>) {}",
        &[(Violated, &["Klass", "T", "Foo"])],
    );
    bounds()
        .archive_class(
            "/virtual/partial",
            BINARY_ANNOTATIONS,
            "shaded/ann/AnnotatedHolder.class",
        )
        .silent("import shaded.ann.AnnotatedHolder\nfun f(x: AnnotatedHolder<String>) {}");
}

#[test]
fn extension_property_type_parameters_use_their_own_bounds() {
    bounds().silent("class T\nval <T : Number> T.good: Num<T> get() = TODO()");
    bounds().reports(
        "class T\nval <T : CharSequence> T.bad: Num<«T»> get() = TODO()",
        &[(Violated, &["T", "T", "Number"])],
    );
    bounds().reports(
        "val <T> T.bad: OfAny<«T»> get() = TODO()",
        &[(Violated, &["T", "T", "Any"])],
    );
    bounds().silent("interface Host<T> { val <T : Number> T.good: Num<T> }");
    bounds().reports(
        "interface Host<T : Number> { val <T : CharSequence> T.bad: Num<«T»> }",
        &[(Violated, &["T", "T", "Number"])],
    );
}

#[test]
fn local_function_type_parameters_shadow_and_follow_enclosing_bounds() {
    bounds().silent("class T\nfun outer() { fun <T : Number> good(x: Num<T>) {} }");
    bounds().reports(
        "fun <T : Number> outer() { fun <T : CharSequence> bad(x: Num<«T»>) {} }",
        &[(Violated, &["T", "T", "Number"])],
    );
    bounds().reports(
        "fun outer() { fun <T> bad(x: OfAny<«T»>) {} }",
        &[(Violated, &["T", "T", "Any"])],
    );
    bounds().silent("fun <A : Number> outer() { fun <B : A> good(x: Num<B>) {} }");
    bounds().reports(
        "fun outer() { fun <A : CharSequence> middle() { fun <B : A> bad(x: Num<«B»>) {} } }",
        &[(Violated, &["B", "T", "Number"])],
    );
    bounds().silent("fun outer() { fun <A : Number> middle() { fun <B : A> good(x: Num<B>) {} } }");
    bounds().reports(
        "fun outer() { fun <A : CharSequence> local() { class Local { fun <B : A> bad(x: Num<«B»>) {} } } }",
        &[(Violated, &["B", "T", "Number"])],
    );
    bounds().silent("fun outer() { fun <A : CharSequence> local() { class Local { fun <A : Number> method() { fun <B : A> good(x: Num<B>) {} } } } }");
}

#[test]
fn typealias_parameters_are_bound_at_expansion() {
    for source in [
        "class T\ntypealias Alias<T> = Num<T>",
        "class T\ntypealias Alias<T : Number> = Num<T>",
        "class T\ntypealias Alias<T : CharSequence> = Num<T>",
        "class T\ntypealias Nested<T> = List<Num<T>>",
        "typealias Alias<A, B> = Dependent<A, B>",
        "class Host<T : String> { typealias Alias<T> = Num<T> }",
    ] {
        bounds().silent(source);
    }
    bounds().silent("class T\ntypealias Deferred<T> = Num<List<T>>");
    bounds().reports(
        "class T\ntypealias Concrete<T> = Num<«String»>",
        &[(Violated, &["String", "T", "Number"])],
    );
}
