// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_inheritance_java::inheritance::*;
use vlie_diagnostics::DiagnosticKind::*;

use crate::{expect, run, selected_text};

#[test]
fn generic_parameterizations_compare_direct_and_transitive_supertypes() {
    expect(
        InheritsGenericWithDifferentArgsCheck,
        "interface I<T> {} class A {} class B {} class C implements I<A>, I<B> {}",
        &[InheritsGenericWithDifferentArgs],
    );
    expect(
        InheritsGenericWithDifferentArgsCheck,
        "interface I<T> {} class A {} class B {} interface L extends I<A> {} interface R extends I<B> {} class C implements L,R {}",
        &[InheritsGenericWithDifferentArgs],
    );
    expect(
        InheritsGenericWithDifferentArgsCheck,
        "package p; interface I<T> {} class A {} class C implements I<A>, I<p.A> {}",
        &[],
    );
    expect(
        InheritsGenericWithDifferentArgsCheck,
        "interface I<T> {} class A {} interface L extends I<A> {} interface R extends I<A> {} class C implements L,R {}",
        &[],
    );
    expect(
        InheritsGenericWithDifferentArgsCheck,
        "interface I<T> {} class A implements I<Missing>, I<Other> {}",
        &[],
    );
}

#[test]
fn competing_defaults_require_an_explicit_most_specific_implementation() {
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { default void m() {} } interface B { default void m() {} } class C implements A,B {}",
        &[InheritsUnrelatedDefaults],
    );
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { default void m() {} } interface B { default void m() {} } class C implements A,B { public void m() {} }",
        &[],
    );
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { default void m() {} } interface B extends A { default void m() {} } class C implements A,B {}",
        &[],
    );
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { default void m() {} } interface B { void m(); } interface C extends A,B {}",
        &[InheritsDefaultAndAbstract],
    );
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { int m(); } interface B { boolean m(); } interface C extends A,B {}",
        &[InheritsIncompatibleReturns],
    );
}

#[test]
fn intersection_type_parameter_checks_inherited_default_conflicts() {
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { default void m() {} } interface B { default void m() {} } class C<T extends A & B> {}",
        &[InheritsUnrelatedDefaults],
    );
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { default void m() {} } interface B extends A {} class C<T extends A & B> {}",
        &[],
    );
    expect(
        ConcreteInheritanceConflictCheck,
        "interface A { default void m() {} } class C<T extends A & Missing> {}",
        &[],
    );
}

#[test]
fn erased_signatures_do_not_treat_parameter_names_as_type_differences() {
    let source =
        "class Box<T> {} class A {} class B {} class C { void m(Box<A> a) {} void m(Box<B> b) {} }";
    let found = run(NameClashSameErasureCheck, source);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].kind, NameClashSameErasure);
    // The isolated semantic check reports the CST name including its leading
    // trivia. Diagnostic composition trims it before delivery (REQ-3419).
    assert_eq!(selected_text(source, &found[0]), " m");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind(" m(").unwrap()
    );
    expect(
        NameClashSameErasureCheck,
        "class Box<T> {} class A { void m(Box<A> x) {} void m(Box<A> y) {} }",
        &[],
    );
    expect(
        NameClashSameErasureCheck,
        "class A { void m(int x) {} void m(int[] x) {} }",
        &[],
    );
    expect(
        NameClashSameErasureCheck,
        "class A { void m(Missing x) {} void m(Other x) {} }",
        &[],
    );
}

#[test]
fn default_object_members_are_forbidden_with_the_matching_signature() {
    let source = "interface A { default int hashCode() { return 0; } default boolean equals(Object other) { return false; } }";
    let found = run(DefaultOverridesObjectMemberCheck, source);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].kind, DefaultOverridesObjectMember);
    assert_eq!(found[1].kind, DefaultOverridesObjectMember);
    assert_eq!(found[0].args[0], "hashCode");
    assert_eq!(found[1].args[0], "equals");
    expect(
        DefaultOverridesObjectMemberCheck,
        "interface A { int hashCode(); default boolean equals(A other) { return true; } }",
        &[],
    );
    expect(
        DefaultOverridesObjectMemberCheck,
        "interface A { default <T> int hashCode() { return 0; } }",
        &[],
    );
}

#[test]
fn anonymous_diamond_requires_overrides_except_private_methods() {
    expect(
        AnonymousDiamondMethodCheck,
        "class Box<T> {} class A { Box<A> x = new Box<>() { void m() {} }; }",
        &[AnonymousDiamondMethodNotOverride],
    );
    expect(
        AnonymousDiamondMethodCheck,
        "class Box<T> {} class A { Box<A> x = new Box<>() { private void m() {} }; }",
        &[],
    );
    expect(
        AnonymousDiamondMethodCheck,
        "class Box<T> {} class A { Box<A> x = new Box<A>() { void m() {} }; }",
        &[],
    );
    expect(
        AnonymousDiamondMethodCheck,
        "class Box<T> { void m() {} } class A { Box<A> x = new Box<>() { void m() {} }; }",
        &[],
    );
}

#[test]
fn generic_supertype_collision_distinguishes_concrete_and_return_conflicts() {
    let concrete = "class Value {} class Box<T> { void add(T x) {} void add(Value x) {} } class Broken extends Box<Value> {}";
    let found = run(ConcreteInheritanceConflictCheck, concrete);
    crate::assert_kinds(&found, &[ConcreteMethodsCollide], concrete);
    assert_eq!(found[0].args[0], "add");
    assert_eq!(found[0].args[1], "Box");
    expect(
        ConcreteInheritanceConflictCheck,
        "class Value {} class Other {} class Box<T> { void add(T x) {} void add(Value x) {} } class Fine extends Box<Other> {}",
        &[],
    );
    expect(
        ConcreteInheritanceConflictCheck,
        "class Value {} class Box<T> { void add(T x) {} void add(Value x) {} } class Fine extends Box<Value> { void add(Value x) {} }",
        &[],
    );
    let returns = "class Key {} interface Table<T> { int get(T x); boolean get(Key x); } interface Broken extends Table<Key> {}";
    let found = run(ConcreteInheritanceConflictCheck, returns);
    crate::assert_kinds(&found, &[InheritedReturnTypesCollide], returns);
    assert_eq!(found[0].args[0], "get");
    assert_eq!(found[0].args[1], "Table");
    expect(
        ConcreteInheritanceConflictCheck,
        "class Key {} class Other {} interface Table<T> { int get(T x); boolean get(Key x); } interface Fine extends Table<Other> {}",
        &[],
    );
}

#[test]
fn binary_generic_hierarchy_distinguishes_argument_conflicts_from_shared_diamond() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};

    let base = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Base",
        access_flags: 0x0601,
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        ..Default::default()
    });
    let arg1 = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Arg1",
        ..Default::default()
    });
    let arg2 = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Arg2",
        ..Default::default()
    });
    let left = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Left",
        access_flags: 0x0601,
        interfaces: &["p/Base"],
        signature: Some("Ljava/lang/Object;Lp/Base<Lp/Arg1;>;"),
        ..Default::default()
    });
    let right = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Right",
        access_flags: 0x0601,
        interfaces: &["p/Base"],
        signature: Some("Ljava/lang/Object;Lp/Base<Lp/Arg2;>;"),
        ..Default::default()
    });
    let shared = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Shared",
        access_flags: 0x0601,
        interfaces: &["p/Base"],
        signature: Some("Ljava/lang/Object;Lp/Base<Lp/Arg1;>;"),
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "hierarchy",
        &[
            ("p/Base.class", &base),
            ("p/Arg1.class", &arg1),
            ("p/Arg2.class", &arg2),
            ("p/Left.class", &left),
            ("p/Right.class", &right),
            ("p/Shared.class", &shared),
        ],
    );
    let source = "class Bad implements p.Left,p.Right {} class Good implements p.Left,p.Shared {}";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, InheritsGenericWithDifferentArgsCheck, &[]);
    crate::assert_kinds(&found, &[InheritsGenericWithDifferentArgs], source);
    assert_eq!(found[0].args[0], "Base");
    assert!(selected_text(source, &found[0]).contains("class Bad"));
}

#[test]
fn unrelated_interface_defaults_reappear_when_the_overriding_method_is_edited() {
    let mut db = crate::database();
    db.add_java("interface A { default void run() {} } interface B { default void run() {} }");
    let good = "class C implements A,B { public void run() {} }";
    let (file, _) = db.add_java(good);
    assert!(crate::check_file(&mut db, file, ConcreteInheritanceConflictCheck, &[]).is_empty());
    let conflict = "class C implements A,B { public void run(int n) {} }";
    db.set_file_text(file, conflict);
    let found = crate::check_file(&mut db, file, ConcreteInheritanceConflictCheck, &[]);
    crate::assert_kinds(&found, &[InheritsUnrelatedDefaults], conflict);
    db.set_file_text(file, good);
    assert!(crate::check_file(&mut db, file, ConcreteInheritanceConflictCheck, &[]).is_empty());
}

#[test]
fn interface_default_conflict_is_eliminated_by_an_inherited_class_method() {
    let source = "interface A { default void f() {} } interface B { default void f() {} } class Base { public void f() {} } class Good extends Base implements A,B {} class Bad implements A,B {}";
    let found = run(ConcreteInheritanceConflictCheck, source);
    crate::assert_kinds(&found, &[InheritsUnrelatedDefaults], source);
    assert_eq!(found[0].args[0], "f");
    assert!(selected_text(source, &found[0]).starts_with("class Bad"));
}

#[test]
fn same_erasure_does_not_duplicate_redeclaration_for_receiver_or_type_annotations() {
    for source in [
        "class C { void f(C this, int n) {} void f(int n) {} }",
        "@interface A {} class C { void f(int @A [] n) {} void f(int[] n) {} }",
        "interface A {} interface B {} class C { <T extends Object & A & B> void f(T a) {} <U extends Object & B & A> void f(U b) {} }",
        "class C { <T> void f(T a) {} <U extends Object> void f(U b) {} }",
    ] {
        expect(NameClashSameErasureCheck, source, &[]);
    }
}

#[test]
fn explicit_override_annotation_owns_the_anonymous_diamond_error() {
    let source = "class Box<T> {} class C { Object a = new Box<>() { @Override void absent() {} void implicitOverride() {} }; }";
    let explicit = run(NotAnOverrideCheck, source);
    crate::assert_kinds(&explicit, &[NotAnOverride], source);
    assert_eq!(explicit[0].args[0], "absent");
    let implicit = run(AnonymousDiamondMethodCheck, source);
    crate::assert_kinds(&implicit, &[AnonymousDiamondMethodNotOverride], source);
    assert_eq!(implicit[0].args[0], "implicitOverride");
}

#[test]
fn same_erasure_clashes_check_written_methods_in_all_java_class_bodies() {
    let source = "class Box<T> {} class A {} class B {} class C { void use() { class Local { int field; void f(Box<A> a){} void f(Box<B> b){} } Object o = new Object(){ void f(Box<A> a){} void f(Box<B> b){} }; } enum E { ONE; void f(Box<A> a){} void f(Box<B> b){} } record R(int value) { void f(Box<A> a){} void f(Box<B> b){} } }";
    let found = run(NameClashSameErasureCheck, source);
    crate::assert_kinds(&found, &[NameClashSameErasure; 4], source);
    assert!(found.iter().all(|d| d.args[0] == "f"));
    let offsets: Vec<_> = source.match_indices(" f(Box<B>").map(|(i, _)| i).collect();
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.start()))
            .collect::<Vec<_>>(),
        offsets
    );
}

#[test]
fn duplicate_written_signatures_in_body_classes_belong_to_redeclaration() {
    let source = "class Box<T> {} class A {} class C { void use() { class Local { void f(Local this, Box<A> a){} void f(Box<A> b){} } Object o=new Object(){ <T> void f(Box<T> a){} <U> void f(Box<U> b){} }; } enum E { ONE; void f(Box<A> a){} void f(Box<A> b){} } record R(int value) { void f(Box<A> a){} void f(Box<A> b){} } }";
    expect(NameClashSameErasureCheck, source, &[]);
}

#[test]
fn same_erasure_clashes_distinguish_resolved_duplicates_from_distinct_type_arguments() {
    let source = "package p; class Box<T>{} class A{} class B{} class C { void same(A a){} void same(p.A b){} void same(Box<A> a){} void same(Box<p.A> b){} void clash(Box<A> a){} void clash(Box<B> b){} void array(A... a){} void array(p.A[] b){} }";
    let found = run(NameClashSameErasureCheck, source);
    crate::assert_kinds(&found, &[NameClashSameErasure], source);
    assert_eq!(found[0].args[0], "clash");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.rfind("clash(").unwrap() + "clash".len()
    );
}

#[test]
fn body_class_erasure_checks_resolve_equivalent_spelling_of_nested_types() {
    let source = "class C { static class Item{} void m(){ class Local { void f(Item a){} void f(C.Item b){} } Object o=new Object(){ void f(Item a){} void f(C.Item b){} }; } }";
    expect(NameClashSameErasureCheck, source, &[]);
}

#[test]
fn enum_implicit_methods_distinguish_erasure_clashes_from_duplicate_parameters() {
    use vlie_analysis_semantic_context::semantic::run_semantic_checks;
    use vlie_test_mocks::TestDb;
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public final class String {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let source = "enum E { ONE; static <T extends String> E valueOf(T x){return ONE;} static <U> E valueOf(String x){return ONE;} static <V> E[] values(){return null;} } class C {void m(){enum L { ONE; static <T extends java.lang.String> L valueOf(T x){return ONE;} }}}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found = run_semantic_checks(db.db(), file, &[Box::new(NameClashSameErasureCheck)]);
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [NameClashSameErasure; 2],
        "{found:?}"
    );
    assert!(found.iter().all(|d| selected_text(source, d) == "valueOf"));
}

#[test]
fn enum_implicit_erasure_respects_qualified_lexical_shadowing_in_local_classes() {
    use vlie_analysis_semantic_context::semantic::run_semantic_checks;
    use vlie_test_mocks::TestDb;
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let source = "class C { void m(){ enum L { ONE; static class java { static class lang { static class String {} } } static L valueOf(java.lang.String x){return ONE;} } } }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    assert!(run_semantic_checks(db.db(), file, &[Box::new(NameClashSameErasureCheck)]).is_empty());
}

#[test]
fn generic_argument_conflicts_cover_wildcards_arrays_nested_types_and_all_declarations() {
    let wildcards = "package p; interface I<T> {} class Box<T> {} class A {} class B {} class W1 implements I<?>, I<? extends A> {} class W2 implements I<? super A>, I<? extends A> {} class Arr implements I<int[]>, I<A[]> {} class Nested implements I<p.Box<A>>, I<Box<B>> {} class Tv<T> implements I<T>, I<A> {} class TvOk<T> implements I<T>, I<T> {}";
    let found = run(InheritsGenericWithDifferentArgsCheck, wildcards);
    crate::assert_kinds(&found, &[InheritsGenericWithDifferentArgs; 5], wildcards);
    assert_eq!(&*found[0].args, ["I", "<?>", "<? extends A>"]);
    assert_eq!(&*found[1].args, ["I", "<? super A>", "<? extends A>"]);
    assert_eq!(&*found[2].args, ["I", "<int[]>", "<A[]>"]);
    assert_eq!(&*found[3].args, ["I", "<p.Box<A>>", "<Box<B>>"]);
    assert_eq!(&*found[4].args, ["I", "<T>", "<A>"]);

    let all_kinds = "interface I<T> {} class A {} class B {} interface L extends I<A> {} interface R extends I<B> {} enum E implements L, R { X } record Rec() implements L, R {} class Host<P extends L & R, Q extends I<A> & I<B>, V, Malformed extends V & I<A> & I<B>> { void m() { class LocalDirect implements I<A>, I<B> {} class LocalTransitive implements L, R {} } }";
    let found = run(InheritsGenericWithDifferentArgsCheck, all_kinds);
    crate::assert_kinds(&found, &[InheritsGenericWithDifferentArgs; 6], all_kinds);
    assert!(found.iter().all(|d| d.args[0] == "I"));
}

#[test]
fn generic_argument_conflicts_detect_enclosing_instance_arguments_and_raw_supertypes() {
    let source = concat!(
        "package p;\n",
        "interface Box<T> {}\n",
        "class Outer<T> { class Inner {} }\n",
        "class A {}\n",
        "class B {}\n",
        "interface RawSub extends Box {}\n",
        "class DirectEnclosingConflict implements Box<Outer<A>.Inner>, Box<Outer<B>.Inner> {}\n",
        "class EquivalentEnclosingSpelling implements Box<Outer<A>.Inner>, Box<p.Outer<p.A>.Inner> {}\n",
        "interface LeftOuter extends Box<Outer<A>.Inner> {}\n",
        "interface RightOuter extends Box<Outer<B>.Inner> {}\n",
        "class IndirectEnclosingConflict implements LeftOuter, RightOuter {}\n",
        "class DirectRawVsParam implements Box, Box<A> {}\n",
        "class IndirectRawVsParam implements RawSub, Box<A> {}\n",
        "class OnlyRaw implements RawSub {}\n",
        "class HeaderSelfMemberNotInScope implements Box<A>, Box<p.A> { static class A {} }\n",
        "class EnclosingScope {\n",
        "    static class A {}\n",
        "    class MemberHeaderUsesOuter implements Box<A>, Box<p.A> { static class A {} }\n",
        "}\n",
        "interface SubBox<X> extends Box<X> {}\n",
        "class MethodBounds {\n",
        "    <T, U extends Box<T> & Box<A>> void directMethodConflict() {}\n",
        "    <T, U extends SubBox<T> & Box<A>> void indirectMethodConflict() {}\n",
        "    <T, U extends Box<T> & Box<T>> void sameMethodBound() {}\n",
        "}\n",
    );
    let found = run(InheritsGenericWithDifferentArgsCheck, source);
    crate::assert_kinds(&found, &[InheritsGenericWithDifferentArgs; 7], source);
    assert_eq!(
        found
            .iter()
            .map(|d| selected_text(source, d).trim())
            .collect::<Vec<_>>(),
        [
            "class DirectEnclosingConflict",
            "class IndirectEnclosingConflict",
            "class DirectRawVsParam",
            "class IndirectRawVsParam",
            "class MemberHeaderUsesOuter",
            "U",
            "U",
        ]
    );
    assert_eq!(
        &*found[0].args,
        ["Box", "<Outer<A>.Inner>", "<Outer<B>.Inner>"]
    );
    assert_eq!(&*found[2].args, ["Box", "<>", "<A>"]);
    assert_eq!(&*found[5].args, ["Box", "<T>", "<A>"]);
    let repeated = run(RepeatedInterfaceCheck, source);
    assert!(
        repeated.iter().any(|d| d.args[0] == "Box"
            && usize::from(d.range.start()) > source.find("HeaderSelfMemberNotInScope").unwrap()
            && usize::from(d.range.start()) < source.find("EnclosingScope").unwrap()),
        "HeaderSelfMemberNotInScope must report J13003 instead of J13002: {repeated:?}"
    );
}

#[test]
fn concrete_and_default_conflicts_cover_enums_records_local_classes_and_parameterized_bounds() {
    let source = "interface A { default void f() {} } interface B { default void f() {} } enum E implements A, B { X } record Rec() implements A, B {} class Host { void m() { class Local implements A, B {} interface LA { default void g() {} } interface LB { default void g() {} } class LocalBounds<T extends LA & LB> {} } }";
    let found = run(ConcreteInheritanceConflictCheck, source);
    crate::assert_kinds(&found, &[InheritsUnrelatedDefaults; 4], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["f", "f", "f", "g"]
    );

    let generic_bounds = "class Key {} interface Left<T> { int get(T t); } interface Right<U> { boolean get(U u); } class Check<T extends Left<Key> & Right<Key>, W extends Left<?> & Right<?>> {}";
    let found = run(ConcreteInheritanceConflictCheck, generic_bounds);
    crate::assert_kinds(&found, &[InheritsIncompatibleReturns], generic_bounds);
    assert_eq!(found[0].args[0], "get");
    assert_eq!(selected_text(generic_bounds, &found[0]), "T");
}

#[test]
fn three_method_erasure_group_keeps_exact_duplicates_out_of_same_erasure_clashes() {
    let mixed = "class Box<T> {} class A {} class B {} class C {} class Mixed { void m(Box<A> x) {} void m(Box<B> y) {} void m(Box<A> z) {} }";
    let found = run(NameClashSameErasureCheck, mixed);
    crate::assert_kinds(&found, &[NameClashSameErasure], mixed);
    assert_eq!(
        usize::from(found[0].range.start()),
        mixed.find(" m(Box<B>").unwrap()
    );

    let triple = "class Box<T> {} class A {} class B {} class C {} class Triple { void m(Box<A> x) {} void m(Box<B> y) {} void m(Box<C> z) {} }";
    let found = run(NameClashSameErasureCheck, triple);
    crate::assert_kinds(
        &found,
        &[NameClashSameErasure, NameClashSameErasure],
        triple,
    );

    let iface_and_const = "class Box<T> {} class A {} class B {} interface Api { void m(Box<A> x); void m(Box<B> y); } enum E { ONE { void m(Box<A> x) {} void m(Box<B> y) {} }; }";
    let found = run(NameClashSameErasureCheck, iface_and_const);
    crate::assert_kinds(
        &found,
        &[NameClashSameErasure, NameClashSameErasure],
        iface_and_const,
    );
}

#[test]
fn default_object_member_check_covers_to_string_local_interfaces_and_shadowed_object() {
    use vlie_analysis_semantic_context::semantic::run_semantic_checks;
    use vlie_test_mocks::TestDb;

    let mut db = crate::database();
    db.add_java("package java.lang; public final class String {}");
    let source = "interface Top { default String toString() { return null; } static int hashCode() { return 0; } } class Host { void m() { interface Local { default int hashCode() { return 0; } default boolean equals(Object o) { return false; } default boolean equals(Object... o) { return false; } } class Object {} interface Shadowed { default boolean equals(Object o) { return false; } } } }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(&mut db, file, DefaultOverridesObjectMemberCheck, &[]);
    crate::assert_kinds(&found, &[DefaultOverridesObjectMember; 3], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["toString", "hashCode", "equals"],
    );

    let mut bare = TestDb::new();
    let (file, _) = bare
        .add_java("interface NoPlatform { default boolean equals(Missing o) { return false; } }");
    bare.seal_workspace();
    assert!(
        run_semantic_checks(
            bare.db(),
            file,
            &[Box::new(DefaultOverridesObjectMemberCheck)]
        )
        .is_empty()
    );
}

#[test]
fn anonymous_diamond_allows_static_helpers_fields_and_object_overrides_while_flagging_access_levels()
 {
    let source = "class Box<T> {} class Outer<T> { static class Inner {} } class Host { Object a = new Box<>() { int field = 1; private void helper() {} static void util() {} public int hashCode() { return field; } public boolean equals(Object o) { return false; } public void pubExtra() {} protected void protExtra() {} void pkgExtra() {} }; Object b = new Outer.Inner() { void allowed() {} }; }";
    let found = run(AnonymousDiamondMethodCheck, source);
    crate::assert_kinds(&found, &[AnonymousDiamondMethodNotOverride; 3], source);
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["pubExtra", "protExtra", "pkgExtra"],
    );
}

#[test]
fn generic_supertype_argument_conflict_revalidates_after_superinterface_edit() {
    let mut db = crate::database();
    db.add_java("package p; interface I<T> {} class A {} class B {} interface L extends I<A> {}");
    let (right, _) = db.add_java("package p; interface R extends I<B> {}");
    let source = "package p; class C implements L, R {}";
    let (child, _) = db.add_java(source);
    crate::assert_kinds(
        &crate::check_file(&mut db, child, InheritsGenericWithDifferentArgsCheck, &[]),
        &[InheritsGenericWithDifferentArgs],
        source,
    );
    db.set_file_text(right, "package p; interface R extends I<A> {}");
    assert!(
        crate::check_file(&mut db, child, InheritsGenericWithDifferentArgsCheck, &[]).is_empty()
    );
    db.set_file_text(right, "package p; interface R extends I<B> {}");
    crate::assert_kinds(
        &crate::check_file(&mut db, child, InheritsGenericWithDifferentArgsCheck, &[]),
        &[InheritsGenericWithDifferentArgs],
        source,
    );
}
