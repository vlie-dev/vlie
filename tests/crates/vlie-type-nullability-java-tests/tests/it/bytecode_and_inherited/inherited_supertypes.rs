// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inherited nullability across Kotlin supertypes, varargs, type variables, and nested args.

use super::*;

// ============================================================================
// Part 2: Inherited nullability (`inherited.rs`)
// ============================================================================

#[test]
fn inherited_single_and_multiple_kotlin_supertypes_invariant_params_covariant_return() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    tdb.add_java(JSPECIFY_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "\
package p
interface A {
    fun bothNonNull(x: String): String
    fun bothNullable(x: String?): String?
    fun conflictParam(x: String): String
    fun conflictReturnAB(x: String): String
    fun conflictReturnBA(x: String): String?
    fun mixedFlex(x: String): String
}
interface B {
    fun bothNonNull(x: String): String
    fun bothNullable(x: String?): String?
    fun conflictParam(x: String?): String
    fun conflictReturnAB(x: String): String?
    fun conflictReturnBA(x: String): String
}
",
    );
    tdb.add_java(
        "\
package p;
import org.jspecify.annotations.NonNull;
import org.jspecify.annotations.Nullable;
public interface JavaFlex { String mixedFlex(String x); }
public class Impl implements A, B, JavaFlex {
    public String bothNonNull(String x) { return x; }
    public String bothNullable(String x) { return x; }
    public String conflictParam(String x) { return \"\"; }
    public String conflictReturnAB(String x) { return \"\"; }
    public String conflictReturnBA(String x) { return \"\"; }
    public String mixedFlex(String x) { return x; }
    public @Nullable String alreadyRigid(@NonNull String x) { return x; }
}
",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = class_id(db, ctx.view, "p", "Impl");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);

    let run = |name: &str| {
        let idx = member_index(db, ctx.view, owner, name);
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
        let mut params = [str_flex];
        let mut ret = Some(str_flex);
        enhance_java_member_signature(
            ctx,
            owner,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        (params[0].nullability(db), ret.expect("ret").nullability(db))
    };

    assert_eq!(
        run("bothNonNull"),
        (Nullability::NotNull, Nullability::NotNull)
    );
    assert_eq!(
        run("bothNullable"),
        (Nullability::Nullable, Nullability::Nullable)
    );
    assert_eq!(
        run("conflictParam"),
        (Nullability::Unknown, Nullability::NotNull)
    );
    assert_eq!(
        run("conflictReturnAB"),
        (Nullability::NotNull, Nullability::NotNull)
    );
    assert_eq!(
        run("conflictReturnBA"),
        (Nullability::NotNull, Nullability::NotNull)
    );
    assert_eq!(
        run("mixedFlex"),
        (Nullability::NotNull, Nullability::NotNull)
    );
    assert_eq!(
        run("alreadyRigid"),
        (Nullability::NotNull, Nullability::Nullable)
    );
}

#[test]
fn inherited_kotlin_vararg_parameter_wraps_as_non_null_array() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "\
package p
interface Variadic {
    fun takeNonNull(vararg items: String)
    fun takeNullable(vararg items: String?)
}
",
    );
    tdb.add_java(
        "\
package p;
public class JavaVariadic implements Variadic {
    public void takeNonNull(String... items) {}
    public void takeNullable(String... items) {}
}
",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = class_id(db, ctx.view, "p", "JavaVariadic");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let str_nn = kt_string(db, ctx.view, Nullability::NotNull);
    let str_null = kt_string(db, ctx.view, Nullability::Nullable);

    for (name, expected_elem) in [("takeNonNull", str_nn), ("takeNullable", str_null)] {
        let idx = member_index(db, ctx.view, owner, name);
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
        let mut params = [flex_java_array(db, ctx.view, str_flex)];
        let mut ret = None;
        enhance_java_member_signature(
            ctx,
            owner,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0].nullability(db), Nullability::NotNull, "{name}");
        assert_eq!(
            array_element(db, ctx.view, params[0]),
            Some(expected_elem),
            "{name}"
        );

        let mut raw_params = [Type::new(
            db,
            TypeKind::Array(str_flex),
            Nullability::Unknown,
        )];
        enhance_java_member_signature(
            ctx,
            owner,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut raw_params,
            &mut ret,
        );
        assert_eq!(
            raw_params[0],
            Type::new(db, TypeKind::Array(expected_elem), Nullability::NotNull),
            "{name} raw"
        );
    }
}

#[test]
fn inherited_type_variable_kotlin_declaration_vs_mapped_java_api_view() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "\
package p
interface KRepo<T> {
    fun bare(x: T): T
    fun nullable(x: T?): T?
    fun definitelyNonNull(x: T & Any): T & Any
}
",
    );
    tdb.add_kotlin(
        "\
package kotlin.collections
interface MutableList<E> {
    fun add(element: E): Boolean
    fun get(index: Int): E
}
",
    );
    tdb.add_java(
        "\
package p;
public class JRepo<T> implements KRepo<T> {
    public T bare(T x) { return x; }
    public T nullable(T x) { return x; }
    public T definitelyNonNull(T x) { return x; }
}
public class CustomMutableList<E> implements kotlin.collections.MutableList<E> {
    public boolean add(E element) { return true; }
    public E get(int index) { return null; }
}
",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);

    // Ordinary KotlinDeclaration: bare T stays flexible, T? -> Nullable, T & Any -> T & Any.
    let jrepo = class_id(db, ctx.view, "p", "JRepo");
    let tp_flex = Type::new(
        db,
        TypeKind::TypeParam {
            owner: jrepo,
            index: 0,
        },
        Nullability::Unknown,
    );

    for (name, exp_null) in [
        ("bare", Nullability::Unknown),
        ("nullable", Nullability::Nullable),
    ] {
        let idx = member_index(db, ctx.view, jrepo, name);
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, jrepo, idx);
        let mut params = [tp_flex];
        let mut ret = Some(tp_flex);
        enhance_java_member_signature(
            ctx,
            jrepo,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0].nullability(db), exp_null, "{name}");
        assert_eq!(ret.expect("ret").nullability(db), exp_null, "{name}");
    }

    let dnn_idx = member_index(db, ctx.view, jrepo, "definitelyNonNull");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, jrepo, dnn_idx);
    let mut params = [tp_flex];
    let mut ret = Some(tp_flex);
    enhance_java_member_signature(
        ctx,
        jrepo,
        dnn_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert!(is_dnn_of(db, params[0], jrepo, 0));
    assert!(is_dnn_of(db, ret.expect("ret"), jrepo, 0));

    // Mapped Kotlin API (QualifierOrigin::JavaApiView): unadorned E IS enhanced to NotNull.
    let custom_list = class_id(db, ctx.view, "p", "CustomMutableList");
    let elem_flex = Type::new(
        db,
        TypeKind::TypeParam {
            owner: custom_list,
            index: 0,
        },
        Nullability::Unknown,
    );
    let add_idx = member_index(db, ctx.view, custom_list, "add");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, custom_list, add_idx);
    let mut params = [elem_flex];
    let mut ret = Some(builtin(db, ctx.view, "Boolean"));
    enhance_java_member_signature(
        ctx,
        custom_list,
        add_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);

    let get_idx = member_index(db, ctx.view, custom_list, "get");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, custom_list, get_idx);
    let mut params = [kt_int(db, ctx.view, Nullability::NotNull)];
    let mut ret = Some(elem_flex);
    enhance_java_member_signature(
        ctx,
        custom_list,
        get_idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(ret.expect("ret").nullability(db), Nullability::NotNull);
}

#[test]
fn inherited_nested_type_args_wildcards_outer_and_arrays() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    tdb.add_java(JAVA_UTIL_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "\
package p
class Box<T>
class Outer<A> { inner class Inner<B> }
interface NestedA {
    fun listOfStrings(): List<String>
    fun conflictingNestedRet(): Box<String>
    fun wildcards(a: Box<out String>, b: Box<in String?>, c: Box<*>)
    fun enclosing(): Outer<String>.Inner<Int?>
    fun arr(a: Array<String>): Array<String?>
}
interface NestedB {
    fun conflictingNestedRet(): Box<String?>
}
",
    );
    tdb.add_java(
        "\
package p;
import java.util.List;
public class JavaNested implements NestedA, NestedB {
    public List<String> listOfStrings() { return null; }
    public Box<String> conflictingNestedRet() { return null; }
    public void wildcards(Box<? extends String> a, Box<? super String> b, Box<?> c) {}
    public Outer<String>.Inner<Integer> enclosing() { return null; }
    public String[] arr(String[] a) { return a; }
}
",
    );
    tdb.seal_workspace();

    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let owner = class_id(db, ctx.view, "p", "JavaNested");
    let box_id = class_id(db, ctx.view, "p", "Box");
    let outer_id = class_id(db, ctx.view, "p", "Outer");
    let inner_id = declared_nested_type_id_in(db, ctx.view, outer_id, "Inner").expect("Inner");
    let j_list_id = class_id(db, ctx.view, "java.util", "List");

    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let str_nn = kt_string(db, ctx.view, Nullability::NotNull);
    let str_null = kt_string(db, ctx.view, Nullability::Nullable);
    let int_flex = kt_int(db, ctx.view, Nullability::Unknown);
    let int_null = kt_int(db, ctx.view, Nullability::Nullable);

    // Mapped collection matching (java.util.List <-> kotlin.collections.List).
    let idx = member_index(db, ctx.view, owner, "listOfStrings");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
    let mut ret = Some(applied(
        db,
        j_list_id,
        &[TypeArg::Invariant(str_flex)],
        None,
        Nullability::Unknown,
    ));
    enhance_java_member_signature(ctx, owner, idx, &p_refs, r_ref.as_ref(), &mut [], &mut ret);
    assert_eq!(
        ret,
        Some(applied(
            db,
            j_list_id,
            &[TypeArg::Invariant(str_nn)],
            None,
            Nullability::NotNull
        ))
    );

    // Conflicting nested arg in return: outer is covariant (NotNull), inner is invariant (Unknown).
    let idx = member_index(db, ctx.view, owner, "conflictingNestedRet");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
    let mut ret = Some(applied(
        db,
        box_id,
        &[TypeArg::Invariant(str_flex)],
        None,
        Nullability::Unknown,
    ));
    enhance_java_member_signature(ctx, owner, idx, &p_refs, r_ref.as_ref(), &mut [], &mut ret);
    assert_eq!(
        ret,
        Some(applied(
            db,
            box_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::NotNull
        ))
    );

    // Wildcards: Covariant, Contravariant, Star.
    let idx = member_index(db, ctx.view, owner, "wildcards");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
    let mut params = [
        applied(
            db,
            box_id,
            &[TypeArg::Covariant(str_flex)],
            None,
            Nullability::Unknown,
        ),
        applied(
            db,
            box_id,
            &[TypeArg::Contravariant(str_flex)],
            None,
            Nullability::Unknown,
        ),
        applied(db, box_id, &[TypeArg::Star], None, Nullability::Unknown),
    ];
    let mut ret = None;
    enhance_java_member_signature(
        ctx,
        owner,
        idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(
        params[0],
        applied(
            db,
            box_id,
            &[TypeArg::Covariant(str_nn)],
            None,
            Nullability::NotNull
        )
    );
    assert_eq!(
        params[1],
        applied(
            db,
            box_id,
            &[TypeArg::Contravariant(str_null)],
            None,
            Nullability::NotNull
        )
    );
    assert_eq!(
        params[2],
        applied(db, box_id, &[TypeArg::Star], None, Nullability::NotNull)
    );

    // Enclosing outer type inherits alongside inner args.
    let idx = member_index(db, ctx.view, owner, "enclosing");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
    let outer_flex = applied(
        db,
        outer_id,
        &[TypeArg::Invariant(str_flex)],
        None,
        Nullability::Unknown,
    );
    let mut ret = Some(applied(
        db,
        inner_id,
        &[TypeArg::Invariant(int_flex)],
        Some(outer_flex),
        Nullability::Unknown,
    ));
    enhance_java_member_signature(ctx, owner, idx, &p_refs, r_ref.as_ref(), &mut [], &mut ret);
    let outer_nn = applied(
        db,
        outer_id,
        &[TypeArg::Invariant(str_nn)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        ret,
        Some(applied(
            db,
            inner_id,
            &[TypeArg::Invariant(int_null)],
            Some(outer_nn),
            Nullability::NotNull
        ))
    );

    // Arrays inherit outer and element nullability.
    let idx = member_index(db, ctx.view, owner, "arr");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, owner, idx);
    let mut params = [flex_java_array(db, ctx.view, str_flex)];
    let mut ret = Some(flex_java_array(db, ctx.view, str_flex));
    enhance_java_member_signature(
        ctx,
        owner,
        idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(array_element(db, ctx.view, params[0]), Some(str_nn));
    let ret_ty = ret.expect("ret");
    assert_eq!(ret_ty.nullability(db), Nullability::NotNull);
    assert_eq!(array_element(db, ctx.view, ret_ty), Some(str_null));
}

#[test]
fn inherited_nullness_unspecified_null_unmarked_and_warning_block_inheritance() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_CORE_STUBS);
    tdb.add_java(JSPECIFY_STUBS);
    tdb.add_java(ANDROIDX_STUBS);
    let (_, kt_file) = tdb.add_kotlin(
        "\
package p
class Box<T>
interface Base {
    fun topLevel(x: String): String?
    fun nested(x: Box<String>): Box<String>
    fun warnGuard(x: String?): String?
}
",
    );
    tdb.add_java(
        "\
package p;
import org.jspecify.annotations.NullUnmarked;
import org.jspecify.annotations.NullnessUnspecified;
import androidx.annotation.RecentlyNonNull;
public class UnspecImpl implements Base {
    public @NullnessUnspecified String topLevel(@NullnessUnspecified String x) { return x; }
    public Box<@NullnessUnspecified String> nested(Box<@NullnessUnspecified String> x) { return x; }
    public @RecentlyNonNull String warnGuard(@RecentlyNonNull String x) { return x; }
}
@NullUnmarked
public class UnmarkedImpl implements Base {
    public String topLevel(String x) { return x; }
    public Box<String> nested(Box<String> x) { return x; }
    public String warnGuard(String x) { return x; }
}
",
    );
    tdb.seal_workspace();

    // Strict JSpecify mode: @NullnessUnspecified and @NullUnmarked block inheritance.
    {
        let db = tdb.db();
        let fim = fim_of(db, kt_file);
        let ctx = scope(db, kt_file, &fim);
        let unspec = class_id(db, ctx.view, "p", "UnspecImpl");
        let unmarked = class_id(db, ctx.view, "p", "UnmarkedImpl");
        let box_id = class_id(db, ctx.view, "p", "Box");
        let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
        let str_nn = kt_string(db, ctx.view, Nullability::NotNull);
        let box_flex = applied(
            db,
            box_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::Unknown,
        );

        let idx = member_index(db, ctx.view, unspec, "topLevel");
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, unspec, idx);
        let mut params = [str_flex];
        let mut ret = Some(str_flex);
        enhance_java_member_signature(
            ctx,
            unspec,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0].nullability(db), Nullability::Unknown);
        assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);

        // Nested @NullnessUnspecified keeps inner arg flexible while outer Box inherits NotNull.
        let idx = member_index(db, ctx.view, unspec, "nested");
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, unspec, idx);
        let mut params = [box_flex];
        let mut ret = Some(box_flex);
        enhance_java_member_signature(
            ctx,
            unspec,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        let expected_box = applied(
            db,
            box_id,
            &[TypeArg::Invariant(str_flex)],
            None,
            Nullability::NotNull,
        );
        assert_eq!(params[0], expected_box);
        assert_eq!(ret, Some(expected_box));

        // Existing WarningEnhancement (@RecentlyNonNull) is not overwritten by Kotlin String?.
        let idx = member_index(db, ctx.view, unspec, "warnGuard");
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, unspec, idx);
        let mut params = [str_flex];
        let mut ret = Some(str_flex);
        enhance_java_member_signature(
            ctx,
            unspec,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        let expected_warn = Some(WarningEnhancement {
            ty: str_nn,
            origin: WarningEnhancementOrigin::JavaAnnotation,
        });
        assert_eq!(params[0].nullability(db), Nullability::Unknown);
        assert_eq!(params[0].warning_enhancement(db), expected_warn);
        assert_eq!(ret.expect("ret").warning_enhancement(db), expected_warn);

        // @NullUnmarked blocks both top-level and nested positions.
        let idx = member_index(db, ctx.view, unmarked, "topLevel");
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, unmarked, idx);
        let mut params = [str_flex];
        let mut ret = Some(str_flex);
        enhance_java_member_signature(
            ctx,
            unmarked,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0].nullability(db), Nullability::Unknown);
        assert_eq!(ret.expect("ret").nullability(db), Nullability::Unknown);

        let idx = member_index(db, ctx.view, unmarked, "nested");
        let (p_refs, r_ref) = source_member_refs(db, ctx.view, unmarked, idx);
        let mut params = [box_flex];
        let mut ret = Some(box_flex);
        enhance_java_member_signature(
            ctx,
            unmarked,
            idx,
            &p_refs,
            r_ref.as_ref(),
            &mut params,
            &mut ret,
        );
        assert_eq!(params[0], box_flex);
        assert_eq!(ret, Some(box_flex));
    }

    // Warn JSpecify mode: @NullnessUnspecified is not strict, so inheritance applies.
    set_kotlinc(&mut tdb, &["-Xjspecify-annotations=warn"], None);
    let db = tdb.db();
    let fim = fim_of(db, kt_file);
    let ctx = scope(db, kt_file, &fim);
    let unspec = class_id(db, ctx.view, "p", "UnspecImpl");
    let str_flex = kt_string(db, ctx.view, Nullability::Unknown);
    let idx = member_index(db, ctx.view, unspec, "topLevel");
    let (p_refs, r_ref) = source_member_refs(db, ctx.view, unspec, idx);
    let mut params = [str_flex];
    let mut ret = Some(str_flex);
    enhance_java_member_signature(
        ctx,
        unspec,
        idx,
        &p_refs,
        r_ref.as_ref(),
        &mut params,
        &mut ret,
    );
    assert_eq!(params[0].nullability(db), Nullability::NotNull);
    assert_eq!(ret.expect("ret").nullability(db), Nullability::Nullable);
}
