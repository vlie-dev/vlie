// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::checks::{OBJECT, STRING, enable, file_check, fixture, slices, versions};
use vlie_diagnostics::DiagnosticKind as K;

#[test]
fn local_annotation_values_use_inferred_local_types_and_folded_constants() {
    let source = "@interface Rank { int value(); } class C { void f(int n) { var local = n; final int fixed = 3; @Rank(local) int a; @Rank(fixed) int b; @Rank(n) int c; } }";
    let (db, file) = fixture(source, &[]);
    let found = file_check(&db, file, "LocalAnnotationValueCheck");
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(slices(source, &found), ["local", "n"]);
    assert!(
        found
            .iter()
            .all(|d| d.kind == K::NonConstantAnnotationValue)
    );
}

#[test]
fn initializer_forward_reads_exclude_qualified_references_and_assignments() {
    let source = "class C { int first = later; int same = same; int qualified = this.later; { later = 1; } int later = 2; int after = later; }";
    let (db, file) = fixture(source, &[]);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(slices(source, &found), [" later", " same"]);
    assert!(found.iter().all(|d| d.kind == K::IllegalFieldReference));
}

#[test]
fn a_pattern_cannot_redeclare_an_enclosing_local_but_sibling_patterns_can_share_a_name() {
    let source = "class C { void f(Object o) { int n = 0; if (o instanceof String n) {} if (o instanceof String x) {} if (o instanceof String x) {} } }";
    let (db, file) = fixture(source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "PatternRedeclarationCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::VariableAlreadyDefined);
    assert_eq!(slices(source, &found), ["n"]);
}

#[test]
fn enclosing_instance_field_is_pruned_only_when_it_is_unused_in_newer_releases() {
    let source = "class Host { int x; static class Parent { Host this$0; } class Reads extends Parent { int f() { return x; } } class Quiet extends Parent {} }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 17, 27, false);
    let old = file_check(&db, file, "SyntheticNameConflictCheck");
    assert_eq!(old.len(), 2, "{old:?}");
    versions(&mut db, 18, 27, false);
    let new = file_check(&db, file, "SyntheticNameConflictCheck");
    assert_eq!(new.len(), 1, "{new:?}");
    assert_eq!(new[0], old[0]);
    assert_eq!(new[0].kind, K::SyntheticNameConflict);
}

#[test]
fn anonymous_construction_inherits_only_the_selected_constructor_deprecation() {
    let source = "class Base { @Deprecated Base(int n) {} Base() {} Base own() { return new Base(0) {}; } } class Other { Base a = new Base(1) {}; Base b = new Base() {}; Base c = new Base(2); }";
    let deprecated =
        "package java.lang; public @interface Deprecated { boolean forRemoval() default false; }";
    let (mut db, file) = fixture(source, &[OBJECT, deprecated]);
    enable(&mut db, &[K::DeprecatedApiUse]);
    let found = file_check(&db, file, "AnonymousConstructorDeprecationCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::DeprecatedApiUse);
    assert_eq!(slices(source, &found), ["{"]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("Base(1) {").unwrap() + "Base(1) ".len()
    );
}

#[test]
fn anonymous_constructor_varargs_are_class_substituted_and_checked_for_reifiability() {
    let source = "class Bag<T> {} class Base<T> { Base(T... values) {} } class C { Object bad = new Base<Bag<String>>() {}; Object good = new Base<String>() {}; Object plain = new Base<Bag<String>>(); }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    enable(&mut db, &[K::PossibleHeapPollutionVarargs]);
    let found = file_check(&db, file, "AnonymousConstructorVarargsCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::PossibleHeapPollutionVarargs);
    assert_eq!(slices(source, &found), ["{"]);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("Bag<String>>() {").unwrap() + "Bag<String>>() ".len()
    );
}

#[test]
fn early_constructor_calls_resolve_fields_and_inherited_instance_methods() {
    let source = "class Parent { Parent(int n) {} int seed() { return 0; } } class Child extends Parent { int field; static int shared; Child() { super(field); } Child(int n) { super(shared); } Child(long n) { super(seed()); } Child(short field) { super(field); } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    versions(&mut db, 27, 27, false);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(slices(source, &found), ["field", "seed"]);
    assert!(
        found
            .iter()
            .all(|d| d.kind == K::ReferenceBeforeConstructorCalled)
    );
}

#[test]
fn initialized_field_assignment_before_constructor_uses_resolved_target_including_arguments() {
    let source = "class Base { Base(int n) {} } class C extends Base { int initialized = 1; int blank; static int shared = 1; C() { initialized = 2; super(0); } C(int n) { this.initialized = 3; super(0); } C(long n) { super(initialized = 4); } C(short n) { super(this.initialized = 5); } C(byte n) { blank = 2; this.blank = 3; shared = 4; super(0); } C(boolean n) { super(0); initialized = 2; } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(
        found
            .iter()
            .all(|d| d.kind == K::AssignInitializedFieldBeforeConstructor)
    );
    assert_eq!(
        slices(source, &found),
        ["initialized", ".initialized", "initialized", ".initialized"]
    );
}

#[test]
fn shadowed_locals_parameters_other_receivers_and_nested_fields_are_not_early_field_writes() {
    let source = "class Base { Base() {} } class C extends Base { int x = 1; C() { int x = 0; x = 2; super(); } C(int x) { x = 2; super(); } C(C other) { other.x = 2; super(); } C(boolean b) { class Nested { int x = 0; void f() { x = 2; this.x = 3; } } super(); } C(long n) { super(); this.x = 3; } }";
    let (db, file) = fixture(source, &[OBJECT]);
    assert!(file_check(&db, file, "EarlyInstanceMemberUseCheck").is_empty());
}

#[test]
fn inherited_field_writes_and_bare_compound_writes_are_early_reads() {
    let source = "class Base { int inherited = 1; int uninitialized; Base() {} } class C extends Base { int own = 1; C() { inherited = 2; super(); } C(int n) { this.uninitialized = 2; super(); } C(long n) { own += 1; super(); } C(short n) { own++; super(); } C(byte n) { this.own += 1; super(); } C(boolean n) { this.own++; super(); } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            K::ReferenceBeforeConstructorCalled,
            K::ReferenceBeforeConstructorCalled,
            K::ReferenceBeforeConstructorCalled,
            K::ReferenceBeforeConstructorCalled,
            K::AssignInitializedFieldBeforeConstructor,
            K::AssignInitializedFieldBeforeConstructor
        ]
    );
    assert_eq!(
        slices(source, &found),
        ["inherited", ".uninitialized", "own", "own", ".own", ".own"]
    );
}

#[test]
fn qualified_outer_instance_assignment_is_legal_while_qualified_current_instance_is_not() {
    let source = "class Outer { int value = 1; class Child { int value = 2; Child() { Outer.this.value = 3; super(); } Child(int n) { Child.this.value = 4; super(); } } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::AssignInitializedFieldBeforeConstructor);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("Child.this.value").unwrap() + "Child.this".len()
    );
}

#[test]
fn annotation_local_kind_dispatch_distinguishes_compatible_nonconstant_and_wrong_types() {
    let source = r#"
        @interface A { boolean flag(); char letter(); double number(); int count(); String text(); }
        class Bag<T> {}
        class C {
            static int field;
            void f(boolean b, char c, float f, byte n, String s, Object o, Bag<String> list) {
                @A(flag=b, letter=c, number=f, count=n, text=s) int matching;
                @A(flag=c, letter=b, number=b, count=f, text=n) int wrong;
                @A(flag=true, letter='x', number=c, count=c, text=s+n) int widening;
                @A(flag=true, letter='x', number=0, count=field, text="") int noLocal;
                @A(flag=true, letter='x', number=0, count=o, text=""+list) int unknown;
            }
        }
    "#;
    let (db, file) = fixture(source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "LocalAnnotationValueCheck");
    assert_eq!(found.len(), 8, "{found:?}");
    assert_eq!(
        slices(source, &found),
        ["b", "c", "f", "n", "s", "c", "c", "s+n"]
    );
}

#[test]
fn annotation_values_find_locals_in_foreach_patterns_lambda_and_anonymous_method_bodies() {
    let source = "record R(int x) {} @interface A { int value(); } interface Task { void run(int n); } class C { void f(int[] values, R r) { for (var n : values) { @A(n) int a; } if (r instanceof R(int x)) { @A(x) int b; } Task t = (int p) -> { @A(p) int c; }; Task q = new Task() { public void run(int k) { @A(k) int d; } }; } }";
    let record = "package java.lang; public abstract class Record {}";
    let (db, file) = fixture(source, &[OBJECT, record]);
    let found = file_check(&db, file, "LocalAnnotationValueCheck");
    assert_eq!(slices(source, &found), ["n", "x", "p", "k"]);
    assert!(
        found
            .iter()
            .all(|d| d.kind == K::NonConstantAnnotationValue)
    );
}

#[test]
fn anonymous_constructor_deprecation_keeps_ordinary_and_removal_lints_independent() {
    let deprecated =
        "package java.lang; public @interface Deprecated { boolean forRemoval() default false; }";
    let source = "class Base { @Deprecated Base(int n) {} @Deprecated(forRemoval=true) Base(boolean b) {} static class Own { Base value = new Base(true) {}; } } class Use { Base a = new Base(1) {}; Base b = new Base(true) {}; Base c = new Base(false); }";
    let (mut db, file) = fixture(source, &[OBJECT, deprecated]);
    let found = file_check(&db, file, "AnonymousConstructorDeprecationCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::ForRemovalApiUse);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("true) {").unwrap() + "true) ".len()
    );
    enable(&mut db, &[K::DeprecatedApiUse]);
    let found = file_check(&db, file, "AnonymousConstructorDeprecationCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::DeprecatedApiUse, K::ForRemovalApiUse]
    );
    assert!(
        found
            .iter()
            .all(|d| d.args.iter().map(|a| a.as_str()).eq(["Base()", "Base"]))
    );
}

#[test]
fn anonymous_varargs_reifiability_distinguishes_wildcards_overloads_and_safevarargs() {
    let source = "class Bag<T> {} class Base<T> { @SafeVarargs Base(T... values) {} Base(int n) {} } class C { Base<Bag<String>> bad = new Base<Bag<String>>() {}; Base<Bag<?>> good = new Base<Bag<?>>() {}; Base<Bag<String>> overload = new Base<Bag<String>>(1) {}; Base<Bag<String>> plain = new Base<Bag<String>>(); }";
    let safe = "package java.lang; public @interface SafeVarargs {}";
    let (mut db, file) = fixture(source, &[OBJECT, STRING, safe]);
    assert!(file_check(&db, file, "AnonymousConstructorVarargsCheck").is_empty());
    enable(&mut db, &[K::PossibleHeapPollutionVarargs]);
    let found = file_check(&db, file, "AnonymousConstructorVarargsCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, K::PossibleHeapPollutionVarargs);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("new Base<Bag<String>>() {").unwrap() + "new Base<Bag<String>>() ".len()
    );
}

#[test]
fn field_forward_references_distinguish_static_and_instance_initialization_and_compound_writes() {
    let source = "class C { static int a = s; int b = x; static { s = 1; s += 1; } { x = 1; x++; } int c = s; static int s = 2; int x = 3; int after = x; }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(found.len(), 4, "{found:?}");
    assert_eq!(
        found.iter().map(|d| d.args[0].as_str()).collect::<Vec<_>>(),
        ["s", "x", "s", "x"]
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["s", "x", "s", "x"]
    );
}

#[test]
fn forward_read_uses_local_and_anonymous_member_declaration_order() {
    let source = "class C { void f() { class Local { int a = v; void m() {} { v++; } int v = 1; } Object o = new Object() { int a = v; void m() {} { v++; } int v = 2; }; } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(found.iter().all(|d| d.args[0] == "v"));
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["v", "v", "v", "v"]
    );
}

#[test]
fn anonymous_constructor_deprecation_and_varargs_use_classfile_members_and_classpath_edits() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let source = "package p; class C { Base a = new Base() {}; Base b = new Base(1) {}; }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(
        &mut db,
        &[K::DeprecatedApiUse, K::PossibleHeapPollutionVarargs],
    );
    let ordinary = || ClassMemberSpec {
        name: "<init>",
        descriptor: "([Ljava/util/List;)V",
        signature: Some("([Ljava/util/List<Ljava/lang/String;>;)V"),
        access_flags: 0x0081,
        deprecated: Some(false),
        ..Default::default()
    };
    let removal = || ClassMemberSpec {
        name: "<init>",
        descriptor: "(I)V",
        access_flags: 0x0001,
        deprecated: Some(true),
        ..Default::default()
    };
    let list = class_file_bytes(&ClassFileSpec {
        internal_name: "java/util/List",
        access_flags: 0x0601,
        signature: Some("<E:Ljava/lang/Object;>Ljava/lang/Object;"),
        ..Default::default()
    });
    let string = class_file_bytes(&ClassFileSpec {
        internal_name: "java/lang/String",
        access_flags: 0x0031,
        ..Default::default()
    });
    let install = |db: &mut vlie_test_mocks::TestDb, ordinary, removal| {
        let base = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Base",
            methods: &[ordinary, removal],
            ..Default::default()
        });
        install_class_archive(
            db,
            "base",
            &[
                ("p/Base.class", &base),
                ("java/util/List.class", &list),
                ("java/lang/String.class", &string),
            ],
        );
    };
    install(&mut db, ordinary(), removal());
    let found = file_check(&db, file, "AnonymousConstructorDeprecationCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::DeprecatedApiUse, K::ForRemovalApiUse]
    );
    assert_eq!(slices(source, &found), ["{", "{"]);
    let found = file_check(&db, file, "AnonymousConstructorVarargsCheck");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("Base() {").unwrap() + "Base() ".len()
    );

    install(
        &mut db,
        ClassMemberSpec {
            deprecated: None,
            signature: None,
            ..ordinary()
        },
        ClassMemberSpec {
            deprecated: None,
            ..removal()
        },
    );
    assert!(file_check(&db, file, "AnonymousConstructorDeprecationCheck").is_empty());
    assert!(file_check(&db, file, "AnonymousConstructorVarargsCheck").is_empty());
}

#[test]
fn recursive_constructor_reports_only_cycles() {
    let cases: &[(&str, &[K])] = &[
        (
            "class A { A() { this(); } }",
            &[K::RecursiveConstructorInvocation],
        ),
        (
            "class A { A() { this(1); } A(int x) { this(); } }",
            &[K::RecursiveConstructorInvocation],
        ),
        ("class A { A() { this(1); } A(int x) {} }", &[]),
        ("class A { A() { this(1, 2); } A(int... x) {} }", &[]),
        ("class A { A() { super(); } }", &[]),
    ];
    for (source, expected) in cases {
        let (db, file) = fixture(source, &[]);
        let found = file_check(&db, file, "RecursiveConstructorCheck");
        assert_eq!(
            found.iter().map(|d| d.kind).collect::<Vec<_>>(),
            *expected,
            "{source}: {found:?}"
        );
    }
}

#[test]
fn recursive_constructor_edges_use_selected_overloads_instead_of_arity() {
    let cases: &[(&str, &[K])] = &[
        (
            "class A { A(int x) { this(1L); } A(long x) { this(1); } }",
            &[K::RecursiveConstructorInvocation],
        ),
        ("class A { A(int x) { this(1L); } A(long x) {} }", &[]),
        ("class A { A(int x) { this(true); } }", &[]),
        (
            "class A { A() { this(1); } A(int x) { this(); } A(int... args) {} }",
            &[K::RecursiveConstructorInvocation],
        ),
        (
            "class A { A() { this(1); } A(int x) {} A(int... args) { this(); } }",
            &[],
        ),
        (
            "class A { void f() { class Local { Local(int x) { this(1L); } Local(long x) { this(1); } } } }",
            &[K::RecursiveConstructorInvocation],
        ),
        (
            "record R(int value) { R(long x) { this(true); } R(boolean x) { this(1L); } }",
            &[K::RecursiveConstructorInvocation],
        ),
    ];
    for (source, expected) in cases {
        let (db, file) = fixture(source, &[]);
        let found = file_check(&db, file, "RecursiveConstructorCheck");
        assert_eq!(
            found.iter().map(|d| d.kind).collect::<Vec<_>>(),
            *expected,
            "{source}: {found:?}"
        );
    }
}

#[test]
fn enum_instance_initialization_cannot_read_nonconstant_static_fields() {
    for (source, expected) in [
        (
            "enum E { A; static int value = 1; E() { int x = value; } }",
            &["value"][..],
        ),
        (
            "enum E { A; static int value = 1; E() { int x = E.value; } }",
            &[".value"][..],
        ),
        (
            "enum E { A; static final int value = 1; E() { int x = value; } }",
            &[][..],
        ),
        (
            "enum E { A; static int value = 1; int f() { return value; } }",
            &[][..],
        ),
    ] {
        let (db, file) = fixture(source, &[OBJECT]);
        let found = file_check(&db, file, "IllegalEnumStaticReferenceCheck");
        assert_eq!(
            found.iter().map(|d| d.kind).collect::<Vec<_>>(),
            vec![K::IllegalEnumStaticReference; expected.len()],
            "{source}: {found:?}"
        );
        assert_eq!(
            slices(source, &found)
                .iter()
                .map(|s| s.trim())
                .collect::<Vec<_>>(),
            expected,
            "{source}"
        );
    }
}

#[test]
fn enum_static_reference_respects_each_lexical_scope_and_resolved_receiver() {
    let source = "enum E { A; static int value; static E other; static final int C = 1; E() { int before = value; { int value = 0; int local = value; } int after = value; value = 2; int x = this.value; int y = E.value; int z = other.value; int c = C; } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "IllegalEnumStaticReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::IllegalEnumStaticReference; 7]
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        [
            "value", "value", "value", ".value", ".value", "other", ".value"
        ]
    );
}

#[test]
fn enum_constant_class_and_local_enum_use_their_own_initialization_contexts() {
    let source = "enum E { A { int read = count; void later() { int n = count; } }, B; static int count; static { int n = count; } int read = count; { int n = count; } Object nested = new Object() { int n = count; }; void method() { enum Local { A; static int count; Local() { int n = count; } } } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "IllegalEnumStaticReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::IllegalEnumStaticReference; 4]
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["count"; 4]
    );
    let starts = [
        "read = count",
        "} int read = count",
        "{ int n = count; } Object",
        "Local() { int n = count",
    ]
    .map(|marker| {
        let start = source.find(marker).unwrap();
        start + source[start..].find("count").unwrap()
    });
    assert_eq!(
        found
            .iter()
            .map(|d| usize::from(d.range.end()) - "count".len())
            .collect::<Vec<_>>(),
        starts
    );
}

#[test]
fn qualified_initializer_warning_is_opt_in_and_respects_declaration_order() {
    use std::sync::Arc;
    use vlie_salsa::{CompilerOptions, JavacOptions};

    for (fields, expected) in [
        (
            "int a = this.b; int b;",
            &[K::QualifiedForwardReference][..],
        ),
        ("int a = this.a;", &[K::QualifiedSelfReference][..]),
        ("int b; int a = this.b;", &[][..]),
        ("int a = (this.b = 1); int b;", &[][..]),
        (
            "static int a = A.b; static int b;",
            &[K::QualifiedForwardReference][..],
        ),
    ] {
        let source = format!("class A {{ {fields} }}");
        let (mut db, file) = fixture(&source, &[OBJECT]);
        assert!(file_check(&db, file, "IllegalFieldReferenceCheck").is_empty());
        let options = CompilerOptions::new(
            db.db(),
            Default::default(),
            Default::default(),
            Arc::new(JavacOptions::parse(&[
                "-XDuseBeforeDeclarationWarning".into()
            ])),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(options);
        let found = file_check(&db, file, "IllegalFieldReferenceCheck");
        assert_eq!(
            found.iter().map(|d| d.kind).collect::<Vec<_>>(),
            expected,
            "{source}: {found:?}"
        );
    }
}

#[test]
fn qualified_initializer_warning_resolves_receiver_and_unwraps_simple_assignment() {
    let source = "package p; class A { A other = null; int a = ((this.later) = 2); int b = (this.later += 1); int c = other.later; int later; static int d = p.A.next; static int next; int same = (this.same); }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(
        &mut db,
        &[K::QualifiedForwardReference, K::QualifiedSelfReference],
    );
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            K::QualifiedForwardReference,
            K::QualifiedForwardReference,
            K::QualifiedForwardReference,
            K::QualifiedSelfReference
        ],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found),
        [".later", ".later", ".next", ".same"]
    );
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find(".later +=").unwrap()
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        source.find("other.later").unwrap() + "other".len()
    );
    enable(&mut db, &[K::QualifiedSelfReference]);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::QualifiedSelfReference]
    );
    enable(&mut db, &[K::QualifiedForwardReference]);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::QualifiedForwardReference; 3]
    );
}

#[test]
fn qualified_forward_warning_uses_each_inner_initializer_and_preserves_enum_error_precedence() {
    let source = "class C { Object anon = new Object() { int x = this.y; int y; }; void m() { class Local { int x = this.y; int y; } } } enum E { ; static int a = E.b; static int b; static final int c = E.d; static final int d = 1; }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(
        &mut db,
        &[K::QualifiedForwardReference, K::QualifiedSelfReference],
    );
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            K::QualifiedForwardReference,
            K::QualifiedForwardReference,
            K::IllegalFieldReference,
            K::QualifiedForwardReference
        ],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        [".y", ".y", "E.b", ".d"]
    );
}

#[test]
fn qualified_forward_reference_revalidates_when_a_field_moves_before_its_use() {
    let source = "class C { int first = this.later; int later = 1; }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    enable(&mut db, &[K::QualifiedForwardReference]);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::QualifiedForwardReference]
    );
    assert_eq!(slices(source, &found), [".later"]);
    db.set_file_text(file, "class C { int later = 1; int first = this.later; }");
    assert!(file_check(&db, file, "IllegalFieldReferenceCheck").is_empty());
    db.set_file_text(file, source);
    let found = file_check(&db, file, "IllegalFieldReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::QualifiedForwardReference]
    );
}

#[test]
fn early_instance_members_in_qualified_superclass_invocations_are_resolved() {
    let source = "class Outer { class Parent { <T> Parent(int n) {} } } class C extends Outer.Parent { Outer outer; Outer enclosing(){return null;} static Outer safe(){return null;} int value; C() { outer.super(0); } C(long n) { enclosing().super(value); } C(int n) { safe().super(0); } C(Outer outer) { outer.super(0); } C(short n) { enclosing().<Object>super(value); } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ReferenceBeforeConstructorCalled; 5],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found),
        ["outer", "enclosing", "value", "enclosing", "value"]
    );
}

#[test]
fn record_constructor_delegation_checks_unqualified_instance_members() {
    let source = "record R(int value) { R(long n) { this(value); } R(boolean b) { this(compute()); } R(short value) { this((int)value); } int compute() {return 1;} }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "EarlyInstanceMemberUseCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::ReferenceBeforeConstructorCalled; 2],
        "{found:?}"
    );
    assert_eq!(slices(source, &found), ["value", "compute"]);
}

#[test]
fn local_record_constructor_delegation_cycle_revalidates_when_target_changes() {
    let source = "class C { void m() { record R(int value) { R(long n) { this(true); } R(boolean b) { this(1L); } } } }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "RecursiveConstructorCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::RecursiveConstructorInvocation]
    );
    db.set_file_text(file, &source.replace("this(1L)", "this(1)"));
    assert!(file_check(&db, file, "RecursiveConstructorCheck").is_empty());
    db.set_file_text(file, source);
    assert_eq!(file_check(&db, file, "RecursiveConstructorCheck").len(), 1);
}

#[test]
fn enum_constructor_delegation_cycles_ignore_implicit_enum_methods() {
    let source = "enum E { A; E(){this(1);} E(int n){this();} static E valueOf(int n){return A;} }";
    let (mut db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "RecursiveConstructorCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::RecursiveConstructorInvocation]
    );
    db.set_file_text(file, &source.replace("E(int n){this();}", "E(int n){}"));
    assert!(file_check(&db, file, "RecursiveConstructorCheck").is_empty());
}

#[test]
fn local_enum_constants_are_static_values_during_instance_initialization_only() {
    let source =
        "class C { void m() { enum E { ONE; E(){ E entry=ONE; } static E get(){return ONE;} } } }";
    let (db, file) = fixture(source, &[OBJECT]);
    let found = file_check(&db, file, "IllegalEnumStaticReferenceCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::IllegalEnumStaticReference]
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        ["ONE"]
    );
}

fn denotability_cases(cases: &[(&str, &[K])]) {
    for (source, expected) in cases {
        let (db, file) = fixture(source, &[OBJECT, STRING]);
        let found = file_check(&db, file, "NonDenotableEnclosingTypeCheck");
        assert_eq!(
            found.iter().map(|d| d.kind).collect::<Vec<_>>(),
            *expected,
            "{source}: {found:?}"
        );
    }
}
#[test]
fn anonymous_inner_creation_cannot_capture_wildcard_owner() {
    denotability_cases(&[
        (
            "class Outer<T> { class Inner {} } class A { void f(Outer<?> o) { o.new Inner() {}; } }",
            &[K::NonDenotableEnclosingType],
        ),
        (
            "class Outer<T> { class Inner {} } class A { void f(Outer<A> o) { o.new Inner() {}; } }",
            &[],
        ),
        (
            "class Outer<T> { class Inner {} } class A { void f(Outer<?> o) { o.new Inner(); } }",
            &[],
        ),
        ("class A { void f() { new A() {}; } }", &[]),
    ]);
}

#[test]
fn only_the_outermost_wildcard_argument_makes_an_anonymous_inner_qualifier_nondenotable() {
    denotability_cases(&[
        (
            "class List<T> {} class Box<T> { class Cell {} void f(Box<List<?>> nested) { nested.new Cell() {}; } }",
            &[],
        ),
        (
            "class Box<T> { class Cell {} void f(Box<? extends Box<T>> other) { (other).new Cell() {}; } }",
            &[K::NonDenotableEnclosingType],
        ),
        (
            "class Box<T> { class Cell {} void f(Box<? super Box<T>> other) { other.new Cell() {}; } }",
            &[K::NonDenotableEnclosingType],
        ),
        (
            "class Box<T> { class Cell {} void f() { Box<?> local = null; local.new Cell() {}; } }",
            &[K::NonDenotableEnclosingType],
        ),
        (
            "class Box<T> { class Cell {} void f(Box<?> other) { (other).new Cell(); } }",
            &[],
        ),
    ]);
}

#[test]
fn enclosing_instance_denotability_uses_the_captured_declaring_supertype() {
    let source = "class Box<T>{ class Cell{} } class Sub<T> extends Box<String>{} class Sub2<T> extends Box<T>{} class Test { Box<?> field; Box<?> get(){return null;} void m(Box<?> param,Sub<?> sub,Sub2<?> sub2,Box<?>[] boxes,Box<Box<?>> nested) { param.new Cell() {}; this.field.new Cell() {}; get().new Cell() {}; ((Box<?>) null).new Cell() {}; sub.new Cell() {}; sub2.new Cell() {}; boxes[0].new Cell() {}; nested.new Cell() {}; } class Nested { void n(){ field.new Cell() {}; } } }";
    let (db, file) = fixture(source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "NonDenotableEnclosingTypeCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::NonDenotableEnclosingType; 6],
        "{found:?}"
    );
    assert_eq!(
        slices(source, &found)
            .iter()
            .map(|s| s.trim())
            .collect::<Vec<_>>(),
        [
            "param",
            "this.field",
            "get()",
            "((Box<?>) null)",
            "sub2",
            "field"
        ]
    );
}

#[test]
fn anonymous_enclosing_denotability_revalidates_qualifier_result_after_edit() {
    let source = "class C { void m(){ Factory.box().new Cell() {}; } }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    db.add_java("class Box<T> { class Cell {} }");
    let (factory, _) = db.add_java("class Factory { static Box<?> box(){return null;} }");
    db.seal_workspace();
    let found = file_check(&db, file, "NonDenotableEnclosingTypeCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::NonDenotableEnclosingType]
    );
    db.set_file_text(
        factory,
        "class Factory { static Box<String> box(){return null;} }",
    );
    assert!(file_check(&db, file, "NonDenotableEnclosingTypeCheck").is_empty());
    db.set_file_text(
        factory,
        "class Factory { static Box<?> box(){return null;} }",
    );
    assert_eq!(
        file_check(&db, file, "NonDenotableEnclosingTypeCheck"),
        found
    );
}

#[test]
fn annotation_body_locals_distinguish_reference_concatenation_and_header_parameters() {
    let source = " @interface A { java.lang.String value(); } class C { static class String {} @A(n) void f(java.lang.String n, String other) { @A(n) int a; @A(other) int b; @A(\"\" + other) int c; } }";
    let (db, file) = fixture(source, &[OBJECT, STRING]);
    let found = file_check(&db, file, "LocalAnnotationValueCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::NonConstantAnnotationValue; 2]
    );
    assert_eq!(slices(source, &found), ["n", "\"\" + other"]);
}

#[test]
fn anonymous_varargs_revalidates_when_a_generic_superclass_constructor_becomes_reifiable() {
    let source = "class Bag<T> {} class Base<T> { Base(T... values) {} } class C { Object a = new Base<Bag<String>>() {}; }";
    let (mut db, file) = fixture(source, &[OBJECT, STRING]);
    enable(&mut db, &[K::PossibleHeapPollutionVarargs]);
    let initial = file_check(&db, file, "AnonymousConstructorVarargsCheck");
    assert_eq!(
        initial.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::PossibleHeapPollutionVarargs]
    );
    db.set_file_text(file, &source.replace("Bag<String>", "Bag<?>"));
    assert!(file_check(&db, file, "AnonymousConstructorVarargsCheck").is_empty());
    db.set_file_text(file, source);
    assert_eq!(
        file_check(&db, file, "AnonymousConstructorVarargsCheck"),
        initial
    );
}

#[test]
fn local_annotation_value_check_reports_inferred_and_var_expression_lambda_parameters_in_anonymous_bodies()
 {
    let source = concat!(
        "@interface IntVal { int value(); } ",
        "class C { ",
        "interface IntFn { Object apply(int n); } ",
        "static final int n = 99; ",
        "IntFn inferredBad = (n) -> new Object() { @IntVal(n) int a; }; ",
        "IntFn varBad = (var n) -> new Object() { @IntVal(n) int b; }; ",
        "IntFn inferredShadowed = (n) -> new Object() { static final int n = 1; @IntVal(n) int ok; }; ",
        "IntFn varShadowed = (var n) -> new Object() { static final int n = 2; @IntVal(n) int ok; }; ",
        "}",
    );
    let (mut db, file) = fixture(source, &[OBJECT]);
    crate::checks::versions(&mut db, 17, 27, false);
    let found = file_check(&db, file, "LocalAnnotationValueCheck");
    assert_eq!(
        found.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [K::NonConstantAnnotationValue; 2],
        "{found:?}"
    );
    assert_eq!(slices(source, &found), ["n", "n"]);
}
