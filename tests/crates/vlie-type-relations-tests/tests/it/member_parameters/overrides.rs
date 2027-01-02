// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ============================================================================
// declared_return, returns_compatible, inherited_returns_compatible,
// implementation_return_substitutable
// ============================================================================

#[test]
fn declared_return_covers_concrete_void_substituted_raw_and_generic_exclusion() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_STD_STUBS);
    let (_, java_file) = tdb.add_java(
        "package p;\n\
         class Base<T extends Number> {\n\
             int field;\n\
             void unit() {}\n\
             T value() { return null; }\n\
             <M extends CharSequence> M genericMethod() { return null; }\n\
             Missing broken() { return null; }\n\
         }\n\
         class Sub extends Base<Integer> {}\n\
         class RawSub extends Base {}\n\
         class Unrelated {}\n",
    );
    let (_, kt_file) = tdb.add_kotlin(
        "package k\n\
         class KUnit {\n\
             fun noReturn() {}\n\
         }\n",
    );
    tdb.seal_workspace();
    let db = tdb.db();
    let jfim = fim_of(db, java_file);
    let kfim = fim_of(db, kt_file);
    let jview = view_of(db, java_file);
    let kview = view_of(db, kt_file);

    let base = class_id(db, jview, "p", "Base");
    let sub = class_id(db, jview, "p", "Sub");
    let raw_sub = class_id(db, jview, "p", "RawSub");
    let unrelated = class_id(db, jview, "p", "Unrelated");

    let field_idx = member_index(db, jview, base, "field");
    let unit_idx = member_index(db, jview, base, "unit");
    let value_idx = member_index(db, jview, base, "value");
    let gen_idx = member_index(db, jview, base, "genericMethod");
    let broken_idx = member_index(db, jview, base, "broken");

    assert_eq!(
        declared_return(db, &jfim, base, base, unit_idx),
        Some(Type::new_unit(db))
    );
    assert_eq!(
        declared_return(db, &jfim, sub, base, value_idx),
        Some(unknown_bare(
            db,
            class_id(db, jview, "java.lang", "Integer")
        ))
    );
    assert_eq!(
        declared_return(db, &jfim, raw_sub, base, value_idx),
        Some(unknown_bare(db, class_id(db, jview, "java.lang", "Number")))
    );

    // Non-raw generic method returns None; raw subclass erases method type params so returns CharSequence!
    assert_eq!(declared_return(db, &jfim, sub, base, gen_idx), None);
    assert_eq!(
        declared_return(db, &jfim, raw_sub, base, gen_idx),
        Some(unknown_bare(
            db,
            class_id(db, jview, "java.lang", "CharSequence")
        ))
    );

    // Field, broken return, unrelated class -> None.
    assert_eq!(declared_return(db, &jfim, base, base, field_idx), None);
    assert_eq!(declared_return(db, &jfim, base, base, broken_idx), None);
    assert_eq!(declared_return(db, &jfim, unrelated, base, value_idx), None);

    // Kotlin void method returns kotlin.Unit (unit_type in Kotlin view).
    let kunit = class_id(db, kview, "k", "KUnit");
    let no_ret_idx = member_index(db, kview, kunit, "noReturn");
    assert_eq!(
        declared_return(db, &kfim, kunit, kunit, no_ret_idx),
        Some(unit_type(db, kview))
    );
}

#[test]
fn returns_compatible_covers_all_type_pair_categories() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.List;\n\
         class Base {}\n\
         class Sub extends Base {}\n\
         class Other {}\n\
         class Host<T> {}\n",
    );
    let db = tdb.db();
    let view = view_of(db, file);

    let base = unknown_bare(db, class_id(db, view, "p", "Base"));
    let sub = unknown_bare(db, class_id(db, view, "p", "Sub"));
    let other = unknown_bare(db, class_id(db, view, "p", "Other"));
    let host = class_id(db, view, "p", "Host");
    let list_id = class_id(db, view, "java.util", "List");
    let list_base = applied(
        db,
        list_id,
        &[TypeArg::Invariant(base)],
        None,
        Nullability::Unknown,
    );
    let list_sub = applied(
        db,
        list_id,
        &[TypeArg::Invariant(sub)],
        None,
        Nullability::Unknown,
    );
    let unit = Type::new_unit(db);
    let prim_int = Type::new_primitive(db, PrimitiveType::Int);
    let prim_long = Type::new_primitive(db, PrimitiveType::Long);
    let boxed_int = unknown_bare(db, class_id(db, view, "java.lang", "Integer"));
    let err = Type::new_error(db);
    let arr_base = arr(db, base, Nullability::Unknown);
    let arr_sub = arr(db, sub, Nullability::Unknown);
    let t_var = tp(db, host, 0, Nullability::Unknown);

    // Identical types are always compatible (except Error).
    assert_eq!(returns_compatible(db, view, unit, unit), Some(true));
    assert_eq!(returns_compatible(db, view, prim_int, prim_int), Some(true));
    assert_eq!(returns_compatible(db, view, base, base), Some(true));
    assert_eq!(returns_compatible(db, view, arr_base, arr_base), Some(true));
    assert_eq!(returns_compatible(db, view, t_var, t_var), Some(true));

    // Error on either side -> None.
    assert_eq!(returns_compatible(db, view, err, base), None);
    assert_eq!(returns_compatible(db, view, base, err), None);
    assert_eq!(returns_compatible(db, view, err, err), None);

    // Unit vs value, distinct primitives, primitive vs reference -> Some(false).
    assert_eq!(returns_compatible(db, view, unit, prim_int), Some(false));
    assert_eq!(returns_compatible(db, view, base, unit), Some(false));
    assert_eq!(
        returns_compatible(db, view, prim_int, prim_long),
        Some(false)
    );
    assert_eq!(
        returns_compatible(db, view, prim_int, boxed_int),
        Some(false)
    );
    assert_eq!(returns_compatible(db, view, base, prim_int), Some(false));

    // Covariant Applied types in either order -> Some(true); unrelated Applied -> Some(false).
    assert_eq!(returns_compatible(db, view, sub, base), Some(true));
    assert_eq!(returns_compatible(db, view, base, sub), Some(true));
    assert_eq!(returns_compatible(db, view, base, other), Some(false));
    assert_eq!(
        returns_compatible(db, view, list_base, list_sub),
        Some(false)
    );

    // Distinct non-Applied reference types (arrays, type variables) -> None.
    assert_eq!(returns_compatible(db, view, arr_sub, arr_base), None);
    assert_eq!(returns_compatible(db, view, t_var, base), None);
}

#[test]
fn inherited_returns_compatible_checks_multiple_inherited_interface_methods() {
    let (tdb, file) = java_workspace(
        "package p;\n\
         interface I1<T> { T get(); }\n\
         interface I2<U> { U get(); }\n\
         interface IVoid { void get(); }\n\
         interface IGen { <X> X get(); }\n\
         class Compat implements I1<Number>, I2<Integer> {}\n\
         class Incompat implements I1<String>, I2<Integer> {}\n\
         class VoidMismatch implements I1<String>, IVoid {}\n\
         class WithGeneric implements I1<String>, IGen {}\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);

    let i1 = class_id(db, view, "p", "I1");
    let i2 = class_id(db, view, "p", "I2");
    let ivoid = class_id(db, view, "p", "IVoid");
    let igen = class_id(db, view, "p", "IGen");
    let compat = class_id(db, view, "p", "Compat");
    let incompat = class_id(db, view, "p", "Incompat");
    let void_mismatch = class_id(db, view, "p", "VoidMismatch");
    let with_gen = class_id(db, view, "p", "WithGeneric");

    let i1_get = (i1, member_index(db, view, i1, "get"));
    let i2_get = (i2, member_index(db, view, i2, "get"));
    let ivoid_get = (ivoid, member_index(db, view, ivoid, "get"));
    let igen_get = (igen, member_index(db, view, igen, "get"));

    assert_eq!(
        inherited_returns_compatible(db, &fim, compat, i1_get, i2_get),
        Some(true)
    );
    assert_eq!(
        inherited_returns_compatible(db, &fim, incompat, i1_get, i2_get),
        Some(false)
    );
    assert_eq!(
        inherited_returns_compatible(db, &fim, void_mismatch, i1_get, ivoid_get),
        Some(false)
    );
    assert_eq!(
        inherited_returns_compatible(db, &fim, with_gen, i1_get, igen_get),
        None
    );
}

#[test]
fn implementation_return_substitutable_covers_substitutable_unchecked_incompatible_and_under_super()
{
    let (tdb, file) = java_workspace(
        "package p;\n\
         import java.util.Collection;\n\
         import java.util.List;\n\
         import java.util.Set;\n\
         interface Consumer<T> {}\n\
         class Base<E> {\n\
             void mVoid() {}\n\
             int mInt() { return 0; }\n\
             Number mNum() { return null; }\n\
             Object[] mArr() { return null; }\n\
             Collection<String> mColl() { return null; }\n\
             List<String> mListStr() { return null; }\n\
             List<?> mListWild() { return null; }\n\
             E mClassParam() { return null; }\n\
             <T> T mGenUnbounded() { return null; }\n\
             <T extends Number> T mGenNum() { return null; }\n\
             <T> Collection<T> mGenColl() { return null; }\n\
             <T> List<T> mGenList() { return null; }\n\
             <T> Consumer<? super T> mGenSuper() { return null; }\n\
         }\n\
         class Impl extends Base<Number> {\n\
             void rVoid() {}\n\
             int rInt() { return 0; }\n\
             long rLong() { return 0; }\n\
             Integer rInteger() { return null; }\n\
             String rString() { return null; }\n\
             Object rObject() { return null; }\n\
             String[] rStrArr() { return null; }\n\
             List<String> rListStr() { return null; }\n\
             List rListRaw() { return null; }\n\
             Set<String> rSetStr() { return null; }\n\
             List<Integer> rListInt() { return null; }\n\
             <U> U rGenUnbounded() { return null; }\n\
             <U extends Number> U rGenNum() { return null; }\n\
             <U extends CharSequence> U rGenCharSeq() { return null; }\n\
             <U> List<U> rGenList() { return null; }\n\
             <U> Set<U> rGenSet() { return null; }\n\
             Consumer rConsumerRaw() { return null; }\n\
         }\n",
    );
    let db = tdb.db();
    let fim = fim_of(db, file);
    let view = view_of(db, file);

    let base = class_id(db, view, "p", "Base");
    let imp = class_id(db, view, "p", "Impl");

    let check = |impl_name: &str, base_name: &str| {
        implementation_return_substitutable(
            db,
            &fim,
            imp,
            (imp, member_index(db, view, imp, impl_name)),
            (base, member_index(db, view, base, base_name)),
        )
    };

    // Identical void, primitive, and reference returns -> Substitutable.
    assert_eq!(
        check("rVoid", "mVoid"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rInt", "mInt"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rListStr", "mListStr"),
        Some(ReturnSubstitution::Substitutable)
    );

    // Primitive/void mismatches -> Incompatible.
    assert_eq!(
        check("rLong", "mInt"),
        Some(ReturnSubstitution::Incompatible)
    );
    assert_eq!(
        check("rInteger", "mInt"),
        Some(ReturnSubstitution::Incompatible)
    );
    assert_eq!(
        check("rVoid", "mNum"),
        Some(ReturnSubstitution::Incompatible)
    );
    assert_eq!(
        check("rObject", "mVoid"),
        Some(ReturnSubstitution::Incompatible)
    );

    // Covariant reference & array returns -> Substitutable.
    assert_eq!(
        check("rInteger", "mNum"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rInteger", "mClassParam"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rStrArr", "mArr"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rListStr", "mColl"),
        Some(ReturnSubstitution::Substitutable)
    );

    // Incompatible reference returns -> Incompatible.
    assert_eq!(
        check("rString", "mNum"),
        Some(ReturnSubstitution::Incompatible)
    );
    assert_eq!(
        check("rObject", "mNum"),
        Some(ReturnSubstitution::Incompatible)
    );
    assert_eq!(
        check("rListInt", "mListStr"),
        Some(ReturnSubstitution::Incompatible)
    );
    assert_eq!(
        check("rSetStr", "mListStr"),
        Some(ReturnSubstitution::Incompatible)
    );

    // Unchecked raw return -> Unchecked; raw return to reifiable wildcard List<?> -> Substitutable!
    assert_eq!(
        check("rListRaw", "mListStr"),
        Some(ReturnSubstitution::Unchecked)
    );
    assert_eq!(
        check("rListRaw", "mColl"),
        Some(ReturnSubstitution::Unchecked)
    );
    assert_eq!(
        check("rListRaw", "mListWild"),
        Some(ReturnSubstitution::Substitutable)
    );

    // Generic overriding generic: matching bounds alpha-renamed.
    assert_eq!(
        check("rGenUnbounded", "mGenUnbounded"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rGenNum", "mGenNum"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rGenList", "mGenColl"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rGenSet", "mGenColl"),
        Some(ReturnSubstitution::Substitutable)
    );
    assert_eq!(
        check("rGenSet", "mGenList"),
        Some(ReturnSubstitution::Incompatible)
    );
    // Mismatched bounds between two generic methods -> None (unjudged).
    assert_eq!(check("rGenCharSeq", "mGenNum"), None);

    // Non-generic overriding generic whose return names a method type variable:
    // erases super return; subtype passes Unchecked, non-subtype fails Incompatible.
    assert_eq!(
        check("rObject", "mGenUnbounded"),
        Some(ReturnSubstitution::Unchecked)
    );
    assert_eq!(
        check("rInteger", "mGenNum"),
        Some(ReturnSubstitution::Unchecked)
    );
    assert_eq!(
        check("rString", "mGenNum"),
        Some(ReturnSubstitution::Incompatible)
    );
    assert_eq!(
        check("rListRaw", "mGenColl"),
        Some(ReturnSubstitution::Unchecked)
    );

    // Method type variable under `? super T` leaves non-generic override unjudged (`None`).
    assert_eq!(check("rConsumerRaw", "mGenSuper"), None);
}

#[test]
fn kotlin_builtin_any_methods_and_overloaded_member_lookup() {
    let (tdb, kt_file) = kotlin_workspace(
        "package k\n\
         class Overloaded {\n\
             fun f(x: Int) {}\n\
             fun f(x: String) {}\n\
         }\n",
    );
    let db = tdb.db();
    let view = view_of(db, kt_file);

    // kotlin.Any is a modeled DeclOrigin::Error builtin with equals/hashCode/toString.
    let k_any = kotlin_builtin_type_id_in_view(db, view, "Any").expect("kotlin.Any");
    let equals_idx = member_index(db, view, k_any, "equals");
    let equals_sig = declared_signature(db, view, k_any, equals_idx).expect("Any.equals");
    assert_eq!(equals_sig.name, "equals");
    assert_eq!(equals_sig.params.len(), 1);
    assert_eq!(
        method_type_param_names(db, view, k_any, equals_idx),
        Some(vec![])
    );

    // Overloaded methods have distinct member indices and distinct erased parameter names.
    let overloaded = class_id(db, view, "k", "Overloaded");
    let indices = member_indices(db, view, overloaded, "f");
    assert_eq!(indices.len(), 2);
    let e0 = erased_parameter_names(db, view, overloaded, overloaded, indices[0]).expect("f(Int)");
    let e1 =
        erased_parameter_names(db, view, overloaded, overloaded, indices[1]).expect("f(String)");
    assert_eq!(e0.as_ref(), &["Int"]);
    assert_eq!(e1.as_ref(), &["java.lang.String"]);
}
