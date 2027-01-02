// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a Kotlin supertype list can name: kinds, finality, repetition and
//! initialization.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinSupertypeListCheck as Check;
use vlie_diagnostics::DiagnosticKind::{
    self, KClassInSupertypeForEnum as ForEnum, KFinalSupertype as Final,
    KManyClassesInSupertypeList as ManyClasses, KNullableSupertype as Nullable,
    KSingletonInSupertype as Singleton, KSupertypeAppearsTwice as Twice,
    KSupertypeInitializedInInterface as Initialized, KSupertypeNotAClassOrInterface as NotAClass,
    KValueClassIllegalSupertype as ForValueClass,
};

use crate::case::{Case, kotlin};

fn with_types(source: &str) -> Case {
    kotlin(source).and_kotlin(
        "interface I
         interface J
         interface Gen<T>
         open class Open
         open class Open2
         abstract class Abs
         sealed class Sealed
         class Fin
         class FinGen<T>
         open class OpenGen<T>
         enum class En
         annotation class Ann
         object Obj
         class Arg
         typealias AliasI = I
         typealias AliasFin = Fin",
    )
}

/// `source` has a mark for each of `kinds` at one place, where each is
/// reported with `name`.
#[track_caller]
fn reports_all(source: &str, kinds: &[DiagnosticKind], name: &str) {
    let name = [name];
    with_types(source).reports(Check, kinds.iter().map(|&kind| (kind, &name[..])));
}

/// `source` has one mark, where `kind` is reported with `name`.
#[track_caller]
fn reports(source: &str, kind: DiagnosticKind, name: &str) {
    with_types(source).reports(Check, [(kind, &[name][..])]);
}

#[track_caller]
fn are_clean(sources: &[&str]) {
    for source in sources {
        with_types(source).is_clean(Check);
    }
}

#[test]
fn a_class_extends_one_open_class_and_any_interfaces() {
    are_clean(&[
        "class A : Open(), I, J",
        "class A : I, Open()",
        "class A : Abs()",
        "class A : Sealed()",
        "class A : Gen<Arg>, OpenGen<Arg>()",
        "object A : Open(), I",
        "val a = object : Open(), I {}",
        "interface A : I, J",
        "class A",
    ]);
}

#[test]
fn a_final_class_cannot_be_extended() {
    reports("class A : «Fin»()", Final, "Fin");
    reports("object A : «Fin»()", Final, "Fin");
    reports("val a = object : «Fin»() {}", Final, "Fin");
    reports("class A : «En»()", Final, "En");
    reports("class A : «Ann»()", Final, "Ann");
    reports("class A : «AliasFin»()", Final, "AliasFin");
}

#[test]
fn a_supertype_is_named_without_its_type_arguments() {
    reports("class A : «FinGen<Arg>»()", Final, "FinGen");
    reports("class A : Gen<Arg>, «Gen<Arg>»", Twice, "Gen");
    reports("class A : Open(), «OpenGen<Arg>»()", ManyClasses, "OpenGen");
}

#[test]
fn a_qualified_supertype_is_named_by_its_last_segment() {
    kotlin("class A : «p.q.Fin»()")
        .and_kotlin("package p.q\nclass Fin")
        .reports(Check, [(Final, &["Fin"][..])]);
}

#[test]
fn a_java_class_is_open_unless_it_says_final() {
    let extend = |java: &str, source: &str| kotlin(source).and_java(java);
    extend("public class K {}", "class A : K()").is_clean(Check);
    extend("public abstract class K {}", "class A : K()").is_clean(Check);
    extend("public final class K {}", "class A : «K»()").reports_marked(Check, Final);
    extend("public record K(int i) {}", "class A : «K»(1)").reports_marked(Check, Final);
    extend("public enum K { X }", "class A : «K»()").reports_marked(Check, Final);
}

#[test]
fn a_second_class_is_one_too_many() {
    reports("class A : Open(), «Open2»()", ManyClasses, "Open2");
    reports("class A : Open(), I, «Abs»()", ManyClasses, "Abs");
    with_types("class A : Open(), «Open2»(), «Abs»()").reports_marked(Check, ManyClasses);
}

#[test]
fn a_final_second_class_breaks_two_rules() {
    with_types("class A : Open(), ««Fin»»()")
        .reports(Check, [(Final, &["Fin"][..]), (ManyClasses, &["Fin"][..])]);
    // The final class counts as the first one.
    with_types("class A : «Fin»(), «Open»()")
        .reports(Check, [(Final, &["Fin"][..]), (ManyClasses, &["Open"][..])]);
}

#[test]
fn any_is_a_class_of_the_list_unless_an_alias_names_it() {
    let aliased = |source: &str| format!("typealias Top = Any\n{source}");
    for source in [
        "class A : Open(), Top()",
        "class A : Top(), Open()",
        "class A : Any(), I",
    ] {
        with_types(&aliased(source)).is_clean(Check);
    }
    reports("class A : Open(), «Any»()", ManyClasses, "Any");
    reports("class A : Any(), «Open»()", ManyClasses, "Open");
    // The rules for an enum class make no such difference.
    with_types(&aliased("enum class A : «Top»()")).reports_marked(Check, ForEnum);
    // An alias of another class is that class.
    reports(
        "typealias Other = Open2\nclass A : Open(), «Other»()",
        ManyClasses,
        "Other",
    );
}

#[test]
fn a_supertype_is_listed_once() {
    reports("class A : I, «I»", Twice, "I");
    reports("class A : I, J, «I»", Twice, "I");
    reports("interface A : I, «I»", Twice, "I");
    reports("class A : I, «AliasI»", Twice, "AliasI");
    // kotlinc compares the classes, so other arguments don't help.
    reports("class A : Gen<Int>, «Gen<Arg>»", Twice, "Gen");
    with_types("class A : Open(), ««Open»»()").reports(
        Check,
        [(ManyClasses, &["Open"][..]), (Twice, &["Open"][..])],
    );
    are_clean(&["class A : I, J", "class A : Missing, Missing"]);
}

#[test]
fn an_object_is_no_supertype() {
    reports("class A : «Obj»()", Singleton, "Obj");
    reports("interface A : «Obj»", Singleton, "Obj");
    reports(
        "open class C { companion object }\nclass A : «C.Companion»()",
        Singleton,
        "Companion",
    );
    reports("class A : I, «Obj»", Singleton, "Obj");
}

#[test]
fn an_object_takes_the_place_of_the_superclass() {
    with_types("class A : «Obj», «Open»()").reports(
        Check,
        [(Singleton, &["Obj"][..]), (ManyClasses, &["Open"][..])],
    );
    reports_all(
        "class A : Open(), ««Obj»»",
        &[Singleton, ManyClasses],
        "Obj",
    );
    with_types("class A : «Obj», «««Obj»»»").reports(
        Check,
        [
            (Singleton, &["Obj"][..]),
            (Singleton, &["Obj"]),
            (ManyClasses, &["Obj"]),
            (Twice, &["Obj"]),
        ],
    );
    reports_all("enum class A : ««Obj»»", &[Singleton, ForEnum], "Obj");
    reports_all(
        "@JvmInline value class A(val i: Int) : ««Obj»»",
        &[Singleton, ForValueClass],
        "Obj",
    );
}

#[test]
fn a_nullable_type_is_no_supertype() {
    reports("class A : «I?»", Nullable, "I?");
    reports("class A : «Gen<Arg>?»", Nullable, "Gen<Arg>?");
    reports("interface A : «I?»", Nullable, "I?");
    // Also one that doesn't resolve.
    reports("class A : «Missing?»", Nullable, "Missing?");
    are_clean(&["class A : Gen<Arg?>"]);
}

#[test]
fn a_nullable_supertype_breaks_the_rules_of_its_class_too() {
    let case = |source: &str, kinds: &[(DiagnosticKind, &str)]| {
        let kinds: Vec<_> = kinds.iter().map(|&(kind, name)| (kind, [name])).collect();
        with_types(source).reports(Check, kinds.iter().map(|(kind, name)| (*kind, &name[..])));
    };
    case("class A : ««Fin?»»", &[(Nullable, "Fin?"), (Final, "Fin")]);
    case(
        "class A : ««Obj?»»",
        &[(Nullable, "Obj?"), (Singleton, "Obj")],
    );
    case(
        "class A : «Open?», «Open2»()",
        &[(Nullable, "Open?"), (ManyClasses, "Open2")],
    );
    case("class A : «I?», «I»", &[(Nullable, "I?"), (Twice, "I")]);
    case(
        "enum class A : ««Open?»»",
        &[(Nullable, "Open?"), (ForEnum, "Open")],
    );
    case(
        "@JvmInline value class A(val i: Int) : ««Open?»»",
        &[(Nullable, "Open?"), (ForValueClass, "Open")],
    );
}

#[test]
fn a_type_parameter_is_no_supertype() {
    reports("class A<T> : «T»", NotAClass, "T");
    reports("class A<T> : «T»()", NotAClass, "T");
    reports("fun <T> f() { class A : «T» }", NotAClass, "T");
    reports("class O<T> { inner class A : «T» }", NotAClass, "T");
    // It has no class, so it isn't a nullable one and no second one.
    with_types("class A<T> : «T?»").reports(Check, [(NotAClass, &["T"][..])]);
    with_types("class A<T> : «T»(), Open()").reports(Check, [(NotAClass, &["T"][..])]);
    with_types("class A<T> : «T», «T»").reports_marked(Check, NotAClass);
    are_clean(&[
        "class A<T> : Gen<T>",
        // A class of this name where the parameter isn't in scope.
        "interface T\nfun <T> f() {}\nclass A : T",
    ]);
}

#[test]
fn a_local_class_hides_a_type_parameter_of_its_name() {
    are_clean(&[
        "fun <T> f() { open class T; class A : T() }",
        "fun <T> f() { open class T; object : T() {} }",
        "class O<T> { fun f() { open class T; class A : T() } }",
    ]);
    // Only from its declaration on, within its block, and not in a class
    // whose own parameter has the name.
    reports(
        "fun <T> f() { class A : «T»(); open class T }",
        NotAClass,
        "T",
    );
    reports(
        "fun <T> f() { if (true) { open class T }; class A : «T»() }",
        NotAClass,
        "T",
    );
    reports(
        "fun f() { open class T; class A<T> : «T»() }",
        NotAClass,
        "T",
    );
}

#[test]
fn a_local_class_hides_an_indexed_one_of_its_name() {
    are_clean(&[
        "fun f() { open class Fin; class A : Fin() }",
        "fun f() { interface Obj; class A : Obj }",
    ]);
    reports(
        "fun f() { class A : «Fin»(); open class Fin }",
        Final,
        "Fin",
    );
}

#[test]
fn an_interface_initializes_no_supertype() {
    reports("interface A : «I»()", Initialized, "I");
    reports("interface A : «Gen<Arg>»()", Initialized, "Gen");
    // Also one that doesn't resolve.
    reports("interface A : «Missing»()", Initialized, "Missing");
}

#[test]
fn an_initialized_supertype_of_an_interface_breaks_its_own_rules_too() {
    reports_all("interface A : ««Fin»»()", &[Initialized, Final], "Fin");
    reports_all("interface A : ««Obj»»()", &[Initialized, Singleton], "Obj");
    reports_all("interface A<T> : ««T»»()", &[Initialized, NotAClass], "T");
    with_types("interface A : «I»(), «I»")
        .reports(Check, [(Initialized, &["I"][..]), (Twice, &["I"][..])]);
    with_types("interface A : «Open»(), «Open2»").reports(
        Check,
        [(Initialized, &["Open"][..]), (ManyClasses, &["Open2"][..])],
    );
    with_types("interface A : ««I?»»()")
        .reports(Check, [(Initialized, &["I"][..]), (Nullable, &["I?"][..])]);
}

#[test]
fn an_enum_class_extends_no_class() {
    reports("enum class A : «Open»()", ForEnum, "Open");
    reports("enum class A : «OpenGen<Arg>»()", ForEnum, "OpenGen");
    with_types("enum class A : ««Fin»»()")
        .reports(Check, [(Final, &["Fin"][..]), (ForEnum, &["Fin"][..])]);
    // `Enum` isn't counted as the first class.
    with_types("enum class A : «Open»(), ««Open2»»()").reports(
        Check,
        [
            (ForEnum, &["Open"][..]),
            (ForEnum, &["Open2"]),
            (ManyClasses, &["Open2"]),
        ],
    );
    are_clean(&["enum class A : I", "enum class A : I, J"]);
}

#[test]
fn a_value_class_extends_no_class() {
    reports(
        "@JvmInline value class A(val i: Int) : «Open»()",
        ForValueClass,
        "Open",
    );
    reports(
        "inline class A(val i: Int) : «Open»()",
        ForValueClass,
        "Open",
    );
    with_types("@JvmInline value class A(val i: Int) : ««Fin»»()").reports(
        Check,
        [(Final, &["Fin"][..]), (ForValueClass, &["Fin"][..])],
    );
    are_clean(&["@JvmInline value class A(val i: Int) : I"]);
}

#[test]
fn a_modifier_counts_only_where_it_makes_the_kind() {
    // An annotation argument isn't a modifier, and an object has no kind.
    are_clean(&[
        "@Suppress(\"enum\") class A : Open()",
        "annotation class value\n@value class A : Open()",
    ]);
}

#[test]
fn an_unresolved_supertype_is_left_to_resolution() {
    are_clean(&[
        "class A : Missing()",
        "class A : Missing<Arg>()",
        "class A : Open(), Missing()",
        "enum class A : Missing()",
        "class A : I by Missing()",
    ]);
    // It doesn't hide the supertypes beside it.
    reports("class A : Missing(), «Fin»()", Final, "Fin");
}

#[test]
fn a_function_type_is_an_interface() {
    are_clean(&[
        "class A : (Int) -> Int { override fun invoke(i: Int) = i }",
        "abstract class A : () -> Unit, Open()",
        "abstract class A : (() -> Unit)",
    ]);
    reports(
        "interface A : «(Int) -> Int»()",
        Initialized,
        "(Int) -> Int",
    );
}

#[test]
fn a_supertype_that_is_still_being_written_is_passed_over() {
    are_clean(&[
        "class A : ",
        "class A : {}",
        "class A : I, ",
        "class A : by x",
    ]);
}

#[test]
fn each_class_of_a_file_is_checked_by_itself() {
    with_types("class A : I, «I» { class B : I, «Fin»() }\nclass C : I")
        .reports(Check, [(Twice, &["I"][..]), (Final, &["Fin"][..])]);
}
