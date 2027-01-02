// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Places a Kotlin type parameter can't stand in: a `catch` clause, the
//! receiver of a companion's extension, and a nullable argument of `KClass`.
//! kotlinc 2.5.0 gives the verdict of each source.

use vlie_analysis_declarations_kotlin::semantic::generics::{
    KotlinCompanionExtensionReceiverCheck, KotlinNullableKClassTypeArgCheck,
    KotlinTypeParameterInCatchClauseCheck,
};
use vlie_analysis_declarations_kotlin::semantic::resolution::KotlinUnresolvedTypeRefCheck;
use vlie_analysis_declarations_kotlin::semantic::type_parameters::own_type_param_names;
use vlie_diagnostics::DiagnosticKind::{
    KCompanionExtensionReceiverIsTypeParameter as Receiver,
    KNullableTypeParameterInKClassSignature as NullableClass,
    KTypeParameterInCatchClause as Caught, KUnresolvedTypeRef as Unresolved,
};
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

use crate::marked::{Expected, Fixture};

#[track_caller]
fn all_report(fixture: &Fixture, cases: &[(&str, &[Expected<'_>])]) {
    for (source, expected) in cases {
        fixture.reports(source, expected);
    }
}

#[track_caller]
fn all_silent(fixture: &Fixture, sources: &[&str]) {
    for source in sources {
        fixture.silent(source);
    }
}

// Catch clauses

fn catches() -> Fixture {
    Fixture::new(|| Box::new(KotlinTypeParameterInCatchClauseCheck))
}

#[test]
fn a_type_parameter_in_scope_is_not_caught() {
    all_report(
        &catches(),
        &[
            (
                "fun <T : Throwable> f() { try {} catch (e: «T») {} }",
                &[(Caught, &["T"])],
            ),
            (
                "class C<T : Throwable> { fun f() { try {} catch (e: «T») {} } }",
                &[(Caught, &["T"])],
            ),
            (
                "class C<T : Throwable> { inner class I { fun f() { try {} catch (e: «T») {} } } }",
                &[(Caught, &["T"])],
            ),
            (
                "class C<T : Throwable> { class T\n fun f() { try {} catch (e: «T») {} } }",
                &[(Caught, &["T"])],
            ),
            (
                "val <X : Exception> X.p: Int get() { try {} catch (e: «X») {}; return 1 }",
                &[(Caught, &["X"])],
            ),
            (
                "fun <T : Throwable> f() { try {} catch (e: Exception) {} catch (e: «T») {} }",
                &[(Caught, &["T"])],
            ),
        ],
    );
}

#[test]
fn the_way_a_caught_type_parameter_is_written_does_not_matter() {
    for written in ["«`T`»", "«(T)»", "«T?»", "«T & Any»", "@Suppress(\"\") «T»"] {
        catches().reports(
            &format!("fun <T : Throwable?> f() {{ try {{}} catch (e: {written}) {{}} }}"),
            &[(Caught, &["T"])],
        );
    }
}

#[test]
fn a_class_is_caught_and_so_is_a_name_out_of_scope() {
    all_silent(
        &catches(),
        &[
            "fun <T> f() { try {} catch (e: RuntimeException) {} }",
            "fun f() { try {} catch (e: T) {} }",
            "fun <T> f() { try {} catch (e: List<T>) {} }",
            "fun <T> f() { try {} catch (e: p.T) {} }",
            "class C<T> { class N { fun f() { try {} catch (e: T) {} } } }",
            "class C<T> { object O { fun f() { try {} catch (e: T) {} } } }",
            "class C<T> { companion object { fun f() { try {} catch (e: T) {} } } }",
            "fun <T> f() { try {} finally {} }",
        ],
    );
}

/// kotlinc's `AllowReifiedTypeInCatchClause` comes with Kotlin 2.4.
#[test]
fn a_reified_type_parameter_is_caught_since_kotlin_2_4() {
    let reified = "inline fun <reified T : Throwable> f() { try {} catch (e: «T») {} }";
    let plain = "fun <T : Throwable> f() { try {} catch (e: «T») {} }";
    for version in ["2.2", "2.3"] {
        let catches = catches().flag("-language-version").flag(version);
        catches.reports(reified, &[(Caught, &["T"])]);
        catches.reports(plain, &[(Caught, &["T"])]);
    }
    for version in ["2.4", "2.5"] {
        let catches = catches().flag("-language-version").flag(version);
        catches.silent(&reified.replace(['«', '»'], ""));
        catches.reports(plain, &[(Caught, &["T"])]);
    }
}

/// The switch of the feature counts on either side of its version, and
/// `-progressive`, which turns on no language feature, doesn't.
#[test]
fn the_reified_catch_follows_the_switch_of_its_feature() {
    let reified = "inline fun <reified T : Throwable> f() { try {} catch (e: «T») {} }";
    let plain = "fun <T : Throwable> f() { try {} catch (e: «T») {} }";
    for version in ["2.3", "2.4", "2.5"] {
        let at = |flag| catches().flag("-language-version").flag(version).flag(flag);
        let on = at("-XXLanguage:+AllowReifiedTypeInCatchClause");
        on.silent(&reified.replace(['«', '»'], ""));
        on.reports(plain, &[(Caught, &["T"])]);
        let off = at("-XXLanguage:-AllowReifiedTypeInCatchClause");
        off.reports(reified, &[(Caught, &["T"])]);
        off.reports(plain, &[(Caught, &["T"])]);
    }
    catches()
        .flag("-language-version")
        .flag("2.3")
        .flag("-progressive")
        .reports(reified, &[(Caught, &["T"])]);
}

#[test]
fn the_nearest_declaration_of_the_name_says_whether_it_is_reified() {
    all_report(
        &catches(),
        &[(
            "class C<T : Throwable> {
    inline fun <reified T : Throwable> f() { try {} catch (e: T) {} }
    fun g() { try {} catch (e: «T») {} }
}",
            &[(Caught, &["T"])],
        )],
    );
}

#[test]
fn a_catch_clause_without_a_type_is_left_to_the_parser() {
    for source in [
        "fun <T> f() { try {} catch {} }",
        "fun <T> f() { try {} catch () {} }",
        "fun <T> f() { try {} catch (T) {} }",
        "fun <T> f() { try {} catch (e: ) {} }",
    ] {
        catches().malformed().silent(source);
    }
}

// Receivers of companion extensions

fn companions() -> Fixture {
    Fixture::new(|| Box::new(KotlinCompanionExtensionReceiverCheck))
}

#[test]
fn a_companion_extends_no_type_parameter_of_its_class() {
    all_report(
        &companions(),
        &[
            (
                "class C<T> { companion object { fun «T».f() {} } }",
                &[(Receiver, &["T"])],
            ),
            (
                "class C<T> { companion object { fun «T?».f() {} } }",
                &[(Receiver, &["T"])],
            ),
            (
                "class C<T> { companion object { fun «(T)».f() {} } }",
                &[(Receiver, &["T"])],
            ),
            (
                "interface C<T> { companion object { fun «T».f() {} } }",
                &[(Receiver, &["T"])],
            ),
            (
                "class C<T> { companion object { val «T».p get() = 1 } }",
                &[(Receiver, &["T"])],
            ),
            (
                "class C<A, B> { companion object Named { fun «B».f() {}\n fun <U> «A».g() {} } }",
                &[(Receiver, &["B"]), (Receiver, &["A"])],
            ),
        ],
    );
}

#[test]
fn a_nearer_declaration_of_the_name_is_a_receiver() {
    all_silent(
        &companions(),
        &[
            "class C<T> { companion object { fun <T> T.f() {} } }",
            "class C<T> { companion object { class T\n fun T.f() {} } }",
            "class C<T> { companion object { object T\n fun T.f() {} } }",
            "class C<T> { companion object { typealias T = Int\n fun T.f() {} } }",
            "class T\nclass C<T> { companion object { fun T.f() {} } }",
            "typealias T = Int\nclass C<T> { companion object { fun T.f() {} } }",
        ],
    );
}

#[test]
fn only_a_direct_member_of_a_companion_is_held_to_it() {
    all_silent(
        &companions(),
        &[
            "class C<T> { fun T.f() {} }",
            "class C<T> { object O { fun T.f() {} } }",
            "class C<T> { inner class I { fun T.f() {} } }",
            "class C<T> { companion object { object O { fun T.f() {} } } }",
            "class C<T> { companion object { fun f() { fun T.g() {} } } }",
            "class C<T> { companion object { val x = object { fun T.f() {} } } }",
            "class C { companion object { fun T.f() {} } }",
            "fun T.f() {}",
        ],
    );
}

#[test]
fn a_receiver_that_only_contains_the_parameter_or_none_is_not_reported() {
    all_silent(
        &companions(),
        &[
            "class C<T> { companion object { fun List<T>.f() {} } }",
            "class C<T> { companion object { fun (() -> T).f() {} } }",
            "class C<T> { companion object { fun p.T.f() {} } }",
            "class C<T> { companion object { fun Int.f() {} } }",
            "class C<T> { companion object { fun f(x: Int) {} } }",
            "class C<T> { companion object { fun U.f() {} } }",
        ],
    );
    // A companion of a script or of an object has no class around it.
    companions()
        .malformed()
        .silent("companion object { fun T.f() {} }");
    companions()
        .malformed()
        .silent("object O { companion object { fun T.f() {} } }");
}

/// kotlinc reports each as `UNRESOLVED_REFERENCE`. The companion's own report
/// takes the place of the general one and never stands beside it.
#[test]
fn a_receiver_is_reported_as_unresolved_or_as_a_companions_and_not_as_both() {
    let unresolved = Fixture::new(|| Box::new(KotlinUnresolvedTypeRefCheck));
    for companions_own in [
        "class C<T> { companion object { fun T.f() {} } }",
        "class C<T> { companion object { fun T?.f() {} } }",
        "class C<T> { companion object { val (T).p get() = 1 } }",
    ] {
        unresolved.silent(companions_own);
    }
    for general in [
        "class C<T> { object O { fun «T».f() {} } }",
        "class C<T> { companion object { object O { fun «T».f() {} } } }",
        "class C<T> { companion object { fun f() { fun «T».g() {} } } }",
        "class C<T> { companion object { val x = object { fun «T».f() {} } } }",
        "class C<T> { companion object { fun List<«T»>.f() {} } }",
        "class C<T> { companion object { fun f(x: «T») {} } }",
        "class C { companion object { fun «T».f() {} } }",
    ] {
        unresolved.reports(general, &[(Unresolved, &["T"])]);
        companions().silent(&general.replace(['«', '»'], ""));
    }
}

// `KClass`

fn classes() -> Fixture {
    Fixture::new(|| Box::new(KotlinNullableKClassTypeArgCheck))
        .with(
            "KClass.kt",
            "package kotlin.reflect\ninterface KClass<T : Any>",
        )
        .with(
            "Classes.kt",
            "class Box<T>\ntypealias OfList<T> = kotlin.reflect.KClass<List<T>>",
        )
}

#[test]
fn a_nullable_argument_of_kclass_is_reported_however_it_is_written() {
    for (written, name) in [
        ("«String?»", "String"),
        ("«(String?)»", "String"),
        ("«(String)?»", "String"),
        ("«List<Int>?»", "List"),
        ("out «String?»", "String"),
        ("«(() -> Unit)?»", "(()->Unit)?"),
        ("«Nothing?»", "Nothing"),
    ] {
        let import = "import kotlin.reflect.KClass\n";
        classes().reports(
            &format!("{import}fun f(x: KClass<{written}>) {{}}"),
            &[(NullableClass, &[name])],
        );
        classes().reports(
            &format!("val x: List<kotlin.reflect.KClass<{written}>> = emptyList()"),
            &[(NullableClass, &[name])],
        );
    }
}

#[test]
fn another_argument_or_another_class_is_silent() {
    for written in [
        "KClass<String>",
        "KClass<*>",
        "KClass<List<String?>>",
        "KClass<() -> Unit>",
        "KClass<() -> String?>",
        "KClass<T & Any>",
        "KClass<String, Int?>",
        "KClass<Int?, String>",
        "KClass",
        "Box<String?>",
        "Missing<String?>",
        // `String?` is the element of the list.
        "OfList<String?>",
    ] {
        classes().silent(&format!(
            "import kotlin.reflect.KClass\nfun <T> f(x: {written}) {{}}"
        ));
    }
    classes()
        .malformed()
        .silent("fun f(x: kotlin.reflect.KClass<>) {}");
}

/// A file without the import names some other `KClass`.
#[test]
fn the_class_is_found_by_its_import_and_not_by_its_name() {
    classes().silent("class KClass<T>\nfun f(x: KClass<String?>) {}");
    classes().silent("fun f(x: KClass<String?>) {}");
    classes().reports(
        "import kotlin.reflect.KClass as K\nfun f(x: K<«String?»>) {}",
        &[(NullableClass, &["String"])],
    );
}

// The names of a declaration's own type parameters

#[test]
fn own_type_parameters_are_named_in_order_without_those_around_or_inside() {
    for (source, expected) in [
        ("class C", &[][..]),
        ("class C<A, B : List<A>>", &["A", "B"]),
        ("class C<`A`, in B, @Suppress(\"\") D>", &["A", "B", "D"]),
        ("class C<A> { fun <B> f() {} }", &["A"]),
        ("class C<, A>", &["A"]),
    ] {
        let (mut db, file) = TestDb::single_kotlin(source);
        db.seal_workspace();
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let class = root
            .children()
            .find(|node| node.kind() == SyntaxKind::KT_CLASS_DECL)
            .expect("a class");
        let names: Vec<_> = own_type_param_names(&class).collect();
        assert_eq!(names, expected, "parameters of: {source}");
    }
}
