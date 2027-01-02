// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ── Assignability: widening ───────────────────────────────────────────

#[test]
fn assignable_int_to_long() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(
        int_ty(db.db()),
        Type::new_primitive(db.db(), PrimitiveType::Long)
    ));
}

#[test]
fn assignable_byte_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(byte_ty(db.db()), int_ty(db.db())));
}

#[test]
fn assignable_char_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(char_ty(db.db()), int_ty(db.db())));
}

#[test]
fn not_assignable_int_to_byte() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_assignable(int_ty(db.db()), byte_ty(db.db())));
}

#[test]
fn not_assignable_long_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(!chk.is_assignable(
        Type::new_primitive(db.db(), PrimitiveType::Long),
        int_ty(db.db())
    ));
}

// ── Assignability: boxing ─────────────────────────────────────────────

#[test]
fn assignable_int_to_integer() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_id = make_type_id(db.db(), "java.lang", "Integer");
    let integer_ty = applied_ty(db.db(), integer_id, &[]);
    assert!(chk.is_assignable(int_ty(db.db()), integer_ty));
}

#[test]
fn assignable_integer_to_int() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_id = make_type_id(db.db(), "java.lang", "Integer");
    let integer_ty = applied_ty(db.db(), integer_id, &[]);
    assert!(chk.is_assignable(integer_ty, int_ty(db.db())));
}

#[test]
fn assignable_integer_to_long_via_unboxing_then_widening() {
    // JLS §5.3: method invocation conversion permits an unboxing conversion
    // optionally followed by a widening primitive conversion, so an
    // `Integer` argument satisfies a `long` parameter.
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_ty = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    assert!(
        chk.is_assignable(
            integer_ty,
            Type::new_primitive(db.db(), PrimitiveType::Long)
        ),
        "Integer must be assignable to long by unboxing then widening"
    );
}

#[test]
fn integer_is_not_assignable_to_a_narrower_primitive() {
    // Widening only goes one way: `Integer` unboxes to `int`, which does not
    // widen to `short`.
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let integer_ty = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Integer"), &[]);
    assert!(
        !chk.is_assignable(
            integer_ty,
            Type::new_primitive(db.db(), PrimitiveType::Short)
        ),
        "Integer must not be assignable to short — int does not widen to short"
    );
}

#[test]
fn assignable_int_to_unbounded_type_param_via_boxing() {
    let mut db = new_db();
    db.add_java("class Box<T> {}");
    db.seal_workspace();
    let index = workspace_type_index(db.db());
    let box_id = index.lookup("", "Box").first().copied().unwrap();
    let t_ty = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(chk.is_assignable(int_ty(db.db()), t_ty));
}

#[test]
fn assignable_int_to_object_via_boxing_then_upcast() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let object_ty = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "Object"), &[]);
    assert!(chk.is_assignable(int_ty(db.db()), object_ty));
}

// ── Assignability: platform coercion ──────────────────────────────────

#[test]
fn assignable_unknown_to_not_null() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let s = applied_ty(db.db(), make_type_id(db.db(), "java.lang", "String"), &[]);
    let unknown = unknown_ty(s, db.db());
    assert!(chk.is_assignable(unknown, s));
}

// ── Assignability: SAM conversion ─────────────────────────────────────

#[test]
fn sam_conversion_function_to_fun_interface() {
    let db = new_db();
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([int_ty(db.db())]),
            ret: int_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let runnable_id = make_type_id(db.db(), "java.lang", "Runnable");
    let runnable_ty = applied_ty(db.db(), runnable_id, &[]);
    // `make_type_id` uses `DeclOrigin::Error`, so `type_decl` returns an
    // error decl whose kind is neither Interface nor FunInterface — SAM
    // conversion does not fire for unresolvable synthetic TypeIds.
    assert!(!chk.is_assignable(fn_ty, runnable_ty));
}

#[test]
fn sam_conversion_function_to_plain_java_interface() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let (_sf, file_id) = db.add_java("interface Greeter { String greet(String name); }");
    db.seal_workspace();
    let greeter_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["Greeter"]),
    );
    let greeter_ty = applied_ty(db.db(), greeter_id, &[]);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([error_ty(db.db())]),
            ret: error_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_assignable(fn_ty, greeter_ty),
        "Function type must be SAM-assignable to a plain Java single-abstract-method interface"
    );
}

#[test]
fn sam_conversion_rejected_for_multi_abstract_java_interface() {
    let mut db = TestDb::new();
    let (_sf, file_id) = db.add_java("interface Multi { void a(); void b(); }");
    db.seal_workspace();
    let multi_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["Multi"]),
    );
    let multi_ty = applied_ty(db.db(), multi_id, &[]);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: Type::new_unit(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_assignable(fn_ty, multi_ty),
        "Function type must NOT be SAM-assignable to an interface with two abstract methods"
    );
}

#[test]
fn sam_conversion_rejected_when_the_functional_interfaces_arity_differs() {
    let mut db = TestDb::new();
    let (_sf, file_id) = db.add_java("interface OneArg { String call(String a); }");
    db.seal_workspace();
    let one_arg_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["OneArg"]),
    );
    let one_arg_ty = applied_ty(db.db(), one_arg_id, &[]);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([error_ty(db.db()), error_ty(db.db())]),
            ret: error_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        !chk.is_assignable(fn_ty, one_arg_ty),
        "a 2-param Function type must NOT be SAM-assignable to a 1-param functional interface"
    );
}

#[test]
fn sam_conversion_ignores_a_redeclared_object_public_method() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (_sf, file_id) = db
        .add_java("interface Cmp { int compare(Object a, Object b); boolean equals(Object obj); }");
    db.seal_workspace();
    let cmp_id = TypeId::new(
        db.db(),
        DeclOrigin::Source(file_id),
        FqName::from_segments("", &["Cmp"]),
    );
    let cmp_ty = applied_ty(db.db(), cmp_id, &[]);
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([error_ty(db.db()), error_ty(db.db())]),
            ret: int_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL);
    assert!(
        chk.is_assignable(fn_ty, cmp_ty),
        "a 2-param Function type must SAM-convert to a Comparator-shaped interface \
         despite its re-declared `equals` looking like a second abstract method"
    );
}

#[test]
fn sam_rule_decides_which_interfaces_a_function_value_converts_to() {
    let mut db = TestDb::new();
    let (_sf, kotlin) = db.add_kotlin(
        "interface Plain { fun run() }\n\
         fun interface Task { fun run() }\n\
         interface InheritedPlain : Plain\n\
         fun interface InheritedTask : Plain\n\
         interface PlainJavaBacked : Job\n\
         fun interface JavaBackedTask : Job",
    );
    let (_sf, java) = db.add_java(
        "interface Job { void run(); }\n\
         sealed interface Shape permits Open { void run(); }\n\
         non-sealed interface Open extends Shape {}",
    );
    db.seal_workspace();
    let target = |file, name| {
        let id = TypeId::new(
            db.db(),
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        );
        applied_ty(db.db(), id, &[])
    };
    let lambda = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit_ty(db.db()),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let cases = [
        (kotlin, "Plain", SamRule::Java, true),
        (kotlin, "Plain", SamRule::Kotlin, false),
        (kotlin, "Task", SamRule::Java, true),
        (kotlin, "Task", SamRule::Kotlin, true),
        (kotlin, "InheritedPlain", SamRule::Java, true),
        (kotlin, "InheritedPlain", SamRule::Kotlin, false),
        (kotlin, "InheritedTask", SamRule::Kotlin, true),
        (kotlin, "PlainJavaBacked", SamRule::Java, true),
        (kotlin, "PlainJavaBacked", SamRule::Kotlin, false),
        (kotlin, "JavaBackedTask", SamRule::Kotlin, true),
        (java, "Job", SamRule::Java, true),
        (java, "Job", SamRule::Kotlin, true),
        (java, "Job", SamRule::KotlinUnsealed, true),
        (java, "Shape", SamRule::Java, false),
        (java, "Shape", SamRule::Kotlin, true),
        (java, "Shape", SamRule::KotlinUnsealed, false),
        (java, "Open", SamRule::KotlinUnsealed, true),
        (kotlin, "Plain", SamRule::KotlinUnsealed, false),
        (kotlin, "Task", SamRule::KotlinUnsealed, true),
    ];
    for (file, name, rule, converts) in cases {
        let mut chk = SubtypeChecker::new(db.db(), ClassViewKey::POOL).with_sam_rule(rule);
        let ty = target(file, name);
        let TypeKind::Applied { base, .. } = ty.kind(db.db()) else {
            panic!("expected applied target");
        };
        let decl = type_decl_in(db.db(), ClassViewKey::POOL, *base);
        assert_eq!(
            chk.is_assignable(lambda, ty),
            converts,
            "target: {name}, rule: {rule:?}, kind: {:?}, interfaces: {:?}, superclass: {:?}, shape: {:?}",
            decl.kind(db.db()),
            resolved_interfaces_in(db.db(), ClassViewKey::POOL, *base),
            resolved_superclass_in(db.db(), ClassViewKey::POOL, *base),
            functional_shape(db.db(), ClassViewKey::POOL, *base, rule),
        );
    }
}

#[test]
fn the_compiler_version_selects_the_kotlin_sam_rule() {
    let rule = |language, kotlin, compiler| {
        let versions = TargetVersions {
            kotlin,
            kotlin_compiler: compiler,
            ..TargetVersions::default()
        };
        SamRule::of(language, &versions)
    };
    let v2_2 = KotlinVersion::V2_2;
    let older = Some(KotlinCompilerVersion::new(2, 4, 21));
    let newer = Some(KotlinCompilerVersion::new(2, 5, 0));
    assert_eq!(rule(Language::Kotlin, v2_2, older), SamRule::Kotlin);
    assert_eq!(rule(Language::Kotlin, v2_2, newer), SamRule::KotlinUnsealed);
    assert_eq!(
        rule(Language::KotlinScript, v2_2, None),
        SamRule::KotlinUnsealed
    );
    assert_eq!(
        rule(Language::Kotlin, KotlinVersion::V2_1, None),
        SamRule::Kotlin
    );
    assert_eq!(rule(Language::Java, v2_2, older), SamRule::Java);
}

#[test]
fn sam_shape_counts_mixed_language_primitive_overrides() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Integer {}");
    let (_, java) = db.add_java(
        "interface IntOp { int apply(int x); }\n\
         interface BoxedOp { Integer apply(Integer x); }\n\
         interface ArrayOp { int apply(int[] x); }\n\
         interface Both { int apply(int x); Integer apply(Integer x); }",
    );
    let (_, kotlin) = db.add_kotlin(
        "fun interface KInt : IntOp { override fun apply(x: Int): Int }\n\
         fun interface KBox : BoxedOp { override fun apply(x: Int?): Int? }\n\
         fun interface KNonNullBox : BoxedOp { override fun apply(x: Int): Int }\n\
         fun interface KArray : ArrayOp { override fun apply(x: IntArray): Int }\n\
         fun interface KBoth : Both { override fun apply(x: Int): Int }\n\
         interface KBase { fun apply(x: Int): Int }\n\
         fun interface Mixed : KBase, BoxedOp",
    );
    db.seal_workspace();
    let id = |file, name| {
        TypeId::new(
            db.db(),
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        )
    };
    for (name, expected) in [
        ("KInt", "Int"),
        ("KBox", "java.lang.Integer"),
        ("KNonNullBox", "Int"),
        ("KArray", "Int[]"),
        ("KBoth", "Int"),
    ] {
        let owner = id(kotlin, name);
        assert_eq!(
            erased_parameter_names(db.db(), ClassViewKey::POOL, owner, owner, 0),
            Some(Box::from([expected.to_owned()])),
            "erasure of {name}"
        );
        assert!(
            matches!(
                functional_shape(db.db(), ClassViewKey::POOL, owner, SamRule::Kotlin),
                Some(FunctionalShape::Functional { .. })
            ),
            "{name}"
        );
    }
    for (name, nullable, expected) in [
        ("Int", Nullability::NotNull, "Int"),
        ("Int", Nullability::Nullable, "java.lang.Integer"),
        ("Int", Nullability::Unknown, "java.lang.Integer"),
        ("IntArray", Nullability::NotNull, "Int[]"),
        ("IntArray", Nullability::Nullable, "Int[]"),
    ] {
        let ty = kotlin_class(db.db(), ClassViewKey::POOL, name, Box::default()).unwrap();
        let ty = Type::new(db.db(), ty.kind(db.db()).clone(), nullable);
        assert_eq!(
            parameter_erasure_name(db.db(), ClassViewKey::POOL, ty),
            Some(expected.to_owned())
        );
    }
    for owner in [id(java, "Both"), id(kotlin, "Mixed")] {
        assert_eq!(
            functional_shape(db.db(), ClassViewKey::POOL, owner, SamRule::Kotlin),
            Some(FunctionalShape::SeveralAbstracts)
        );
    }

    // `kotlin_member_type` keeps Java's primitive vs wrapper distinction
    // (including `@NonNull Integer`) for JVM erasure comparisons in a Kotlin view.
    let (_, annotated) = db.add_java(
        "package j;\n\
         public @interface NonNull {}\n\
         public interface AnnotatedBoxedOp {\n    \
         int prim(int value);\n    \
         Integer boxed(Integer value);\n    \
         @NonNull Integer nonNullBoxed(@NonNull Integer value);\n\
         }",
    );
    db.seal_workspace();
    let kotlin_view = ClassViewKey::of_file(db.db(), kotlin);
    let boxed_op = TypeId::new(
        db.db(),
        DeclOrigin::Source(annotated),
        FqName::from_segments("j", &["AnnotatedBoxedOp"]),
    );
    let receiver = Type::new(
        db.db(),
        TypeKind::Applied {
            base: boxed_op,
            args: Box::default(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let tree = declarations_in(
        db.db(),
        kotlin_view,
        db.db().lookup_file(annotated).unwrap(),
    );
    let cls = class_item_for_fqn(tree, &boxed_op.fqn(db.db())).unwrap();
    let erased_param = |method_name: &str| {
        let param_ref = cls
            .members
            .iter()
            .find_map(|m| match m {
                MemberItem::Method(f) if f.name.as_str() == method_name => {
                    Some(&f.params[0].type_ref)
                }
                _ => None,
            })
            .unwrap();
        let ty = kotlin_member_type(db.db(), kotlin_view, receiver, param_ref).unwrap();
        parameter_erasure_name(db.db(), kotlin_view, ty)
    };
    assert_eq!(erased_param("prim").as_deref(), Some("Int"));
    assert_eq!(erased_param("boxed").as_deref(), Some("java.lang.Integer"));
    assert_eq!(
        erased_param("nonNullBoxed").as_deref(),
        Some("java.lang.Integer")
    );
}

#[test]
fn sam_shape_preserves_nullable_and_definitely_non_null_parameter_erasures() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nopen class Any\nclass Int");
    db.add_java("package java.lang; public class Integer {}");
    let (_, file) = db.add_kotlin(
        "interface NullableGen<T> { fun take(x: T?) }\n\
         fun interface NullableSub : NullableGen<Int> { override fun take(x: Int?) }\n\
         interface DnnGen<T> { fun take(x: T & Any) }\n\
         fun interface DnnSub : DnnGen<Int?> { override fun take(x: Int) }\n\
         interface PlainGen<T> { fun take(x: T) }\n\
         fun interface PlainSub : PlainGen<Int?> { override fun take(x: Int?) }\n\
         typealias MaybeInt = Int?\n\
         interface AliasBase { fun take(x: MaybeInt) }\n\
         fun interface AliasSub : AliasBase { override fun take(x: Int?) }\n\
         interface MethodBounds { fun <T : Int> nullable(x: T?); fun <T : Int?> dnn(x: T & Any) }",
    );
    db.seal_workspace();
    let id = |name| {
        TypeId::new(
            db.db(),
            DeclOrigin::Source(file),
            FqName::from_segments("", &[name]),
        )
    };
    for (sub, base, expected) in [
        ("NullableSub", "NullableGen", "java.lang.Integer"),
        ("DnnSub", "DnnGen", "Int"),
        ("PlainSub", "PlainGen", "java.lang.Integer"),
        ("AliasSub", "AliasBase", "java.lang.Integer"),
    ] {
        let sub = id(sub);
        let base = id(base);
        for owner in [sub, base] {
            assert_eq!(
                erased_parameter_names(db.db(), ClassViewKey::POOL, sub, owner, 0),
                Some(Box::from([expected.to_owned()])),
                "erasure of {:?}",
                owner.fqn(db.db())
            );
        }
        assert!(matches!(
            functional_shape(db.db(), ClassViewKey::POOL, sub, SamRule::Kotlin),
            Some(FunctionalShape::Functional { .. })
        ));
    }
    let bounds = id("MethodBounds");
    for (index, expected) in [(0, "java.lang.Integer"), (1, "Int")] {
        assert_eq!(
            erased_parameter_names(db.db(), ClassViewKey::POOL, bounds, bounds, index),
            Some(Box::from([expected.to_owned()]))
        );
    }
}

#[test]
fn sam_classification_propagates_unknown_for_unreadable_override_erasure() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let (_sf, file) = db.add_java(
        "interface Base { void run(String s); }\n\
         interface Known extends Base { void run(String s); }\n\
         interface BrokenOverride extends Base { void run(Missing m); }",
    );
    db.seal_workspace();
    let known = TypeId::new(
        db.db(),
        DeclOrigin::Source(file),
        FqName::from_segments("", &["Known"]),
    );
    let broken = TypeId::new(
        db.db(),
        DeclOrigin::Source(file),
        FqName::from_segments("", &["BrokenOverride"]),
    );
    assert_eq!(
        functional::sam_target(db.db(), ClassViewKey::POOL, known, SamRule::Java),
        functional::SamTarget::Known {
            arity: 1,
            suspend: false,
        }
    );
    assert_eq!(
        is_functional_interface(db.db(), ClassViewKey::POOL, known),
        Some(true)
    );
    assert_eq!(
        functional::sam_target(db.db(), ClassViewKey::POOL, broken, SamRule::Java),
        functional::SamTarget::Unknown
    );
    assert_eq!(
        is_functional_interface(db.db(), ClassViewKey::POOL, broken),
        None
    );
}
