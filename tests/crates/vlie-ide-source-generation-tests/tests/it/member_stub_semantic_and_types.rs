// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests of `member_stub::semantic::Semantic`, `member_stub::inherited_type`,
//! `member_stub/types.rs`, and `member_stub/types/names.rs`.

use rowan::TextSize;
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::MemberId;
use vlie_ide_source_generation::member_stub::semantic::Semantic;
use vlie_ide_source_generation::member_stub::{Inherited, Written, inherited_type, render};
use vlie_ide_symbol_queries::access::Access;
use vlie_item_tree::{Name, PrimitiveType as ItemPrimitive, TypeRef, WildcardBound};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind,
};

const BASE_STUBS: &[(Language, &str)] = &[
    (Language::Java, "package java.lang; public class Object {}"),
    (
        Language::Java,
        "package java.lang; public final class String {}",
    ),
    (
        Language::Java,
        "package java.lang; public final class Integer {}",
    ),
    (
        Language::Java,
        "package java.lang; public @interface Override {}",
    ),
    (
        Language::Java,
        "package java.util; public interface List<E> {}",
    ),
    (
        Language::Java,
        "package org.jspecify.annotations; public @interface NullMarked {}",
    ),
    (
        Language::Kotlin,
        "package kotlin\nclass Any\nclass String\nclass Int",
    ),
    (
        Language::Kotlin,
        "package kotlin.collections\ninterface List<out E>\ninterface MutableList<E> : List<E>",
    ),
];

fn setup(others: &[(Language, &str)], lang: Language, main: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    for &(l, text) in BASE_STUBS.iter().chain(others) {
        db.add_file_lang(text, l);
    }
    let file = db.add_file_lang(main, lang).0;
    db.seal_workspace();
    (db, file)
}

fn access_at<'db>(db: &'db dyn Db, file: SourceFile, needle: &str) -> Access<'db> {
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let text = file.content(db);
    let offset = TextSize::try_from(text.find(needle).expect("needle")).expect("offset");
    Access::at(db, file, &root, offset)
}

fn find_member<'db>(access: &Access<'db>, owner: TypeId<'db>, name: &str) -> MemberId<'db> {
    let decl = vlie_declaration_index::type_decl_in(access.db, access.view, owner);
    let member = decl
        .members(access.db)
        .iter()
        .find(|m| m.name.as_str() == name)
        .cloned()
        .unwrap_or_else(|| panic!("member {name} not found"));
    MemberId {
        owner,
        index: member.member_index,
    }
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer,
        },
        nullability,
    )
}

#[test]
fn semantic_type_ref_maps_primitives_unit_never_array_and_flexible() {
    let (db, file) = setup(&[], Language::Java, "package p; class C {}");
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let java_sem = Semantic {
        db: db.db(),
        view,
        kotlin: false,
    };
    let kt_sem = Semantic {
        db: db.db(),
        view,
        kotlin: true,
    };

    // Primitives
    let int_ty = Type::new(
        db.db(),
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    assert_eq!(
        java_sem.type_ref(int_ty),
        Some(TypeRef::Primitive(ItemPrimitive::Int))
    );
    let bool_ty = Type::new(
        db.db(),
        TypeKind::Primitive(PrimitiveType::Boolean),
        Nullability::NotNull,
    );
    assert_eq!(
        kt_sem.type_ref(bool_ty),
        Some(TypeRef::Primitive(ItemPrimitive::Boolean))
    );

    // Unit
    let unit_ty = Type::new(db.db(), TypeKind::Unit, Nullability::NotNull);
    assert_eq!(
        kt_sem.type_ref(unit_ty),
        Some(TypeRef::Named {
            qualifier: Box::new([Name::new("kotlin")]),
            name: Name::new("Unit"),
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: Nullability::NotNull,
        })
    );

    // Never -> kotlin.Nothing in Kotlin, java.lang.Void in Java.
    let never_ty = Type::new(db.db(), TypeKind::Never, Nullability::NotNull);
    assert_eq!(
        kt_sem.type_ref(never_ty),
        Some(TypeRef::Named {
            qualifier: Box::new([Name::new("kotlin")]),
            name: Name::new("Nothing"),
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: Nullability::NotNull,
        })
    );
    assert_eq!(
        java_sem.type_ref(never_ty),
        Some(TypeRef::Named {
            qualifier: Box::new([Name::new("java"), Name::new("lang")]),
            name: Name::new("Void"),
            type_args: Box::default(),
            qualifier_args: Box::default(),
            nullable: Nullability::NotNull,
        })
    );

    // Array
    let arr_ty = Type::new(db.db(), TypeKind::Array(int_ty), Nullability::Nullable);
    assert_eq!(
        java_sem.type_ref(arr_ty),
        Some(TypeRef::Array {
            element: Box::new(TypeRef::Primitive(ItemPrimitive::Int)),
            nullable: Nullability::Nullable,
        })
    );

    // Flexible reads lower bound.
    let string_id =
        vlie_declaration_index::resolve_type_id(db.db(), "java.lang", "String").expect("String");
    let non_null_str = applied(db.db(), string_id, Vec::new(), None, Nullability::NotNull);
    let nullable_str = applied(db.db(), string_id, Vec::new(), None, Nullability::Nullable);
    let flex = Type::new(
        db.db(),
        TypeKind::Flexible {
            lower: non_null_str,
            upper: nullable_str,
        },
        Nullability::Unknown,
    );
    assert_eq!(java_sem.type_ref(flex), java_sem.type_ref(non_null_str));
}

#[test]
fn semantic_type_ref_handles_function_types_in_kotlin_and_java() {
    let (db, file) = setup(&[], Language::Java, "package p; class C {}");
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let java_sem = Semantic {
        db: db.db(),
        view,
        kotlin: false,
    };
    let kt_sem = Semantic {
        db: db.db(),
        view,
        kotlin: true,
    };

    let int_ty = Type::new(
        db.db(),
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    let string_id =
        vlie_declaration_index::resolve_type_id(db.db(), "java.lang", "String").expect("String");
    let str_ty = applied(db.db(), string_id, Vec::new(), None, Nullability::NotNull);

    // Function with receiver + param + ret, non-suspend.
    let fn_ty = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: Some(str_ty),
            params: Box::new([int_ty]),
            ret: int_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    // Kotlin -> TypeRef::Function
    let kt_ref = kt_sem.type_ref(fn_ty).expect("kotlin fn");
    assert!(matches!(
        kt_ref,
        TypeRef::Function {
            receiver: Some(_),
            suspend: false,
            ..
        }
    ));
    // Java -> kotlin.jvm.functions.Function2<java.lang.String, java.lang.Integer, java.lang.Integer>
    let java_ref = java_sem.type_ref(fn_ty).expect("java Function2");
    match java_ref {
        TypeRef::Named {
            name, type_args, ..
        } => {
            assert_eq!(name.as_str(), "Function2");
            assert_eq!(type_args.len(), 3);
            assert_eq!(
                type_args[1],
                TypeRef::Named {
                    qualifier: Box::new([Name::new("java"), Name::new("lang")]),
                    name: Name::new("Integer"),
                    type_args: Box::default(),
                    qualifier_args: Box::default(),
                    nullable: Nullability::NotNull,
                }
            );
        }
        other => panic!("expected Function2, got {other:?}"),
    }

    // Suspend function: supported in Kotlin, None in Java.
    let suspend_fn = Type::new(
        db.db(),
        TypeKind::Function {
            receiver: None,
            params: Box::default(),
            ret: str_ty,
            suspend: true,
        },
        Nullability::NotNull,
    );
    assert!(matches!(
        kt_sem.type_ref(suspend_fn),
        Some(TypeRef::Function { suspend: true, .. })
    ));
    assert!(java_sem.type_ref(suspend_fn).is_none());
}

#[test]
fn semantic_type_ref_handles_definitely_non_null_intersection_and_rejects_general_intersections() {
    let (db, file) = setup(
        &[(Language::Kotlin, "package p\nclass Box<T>")],
        Language::Kotlin,
        "package p\nclass Use",
    );
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let java_sem = Semantic {
        db: db.db(),
        view,
        kotlin: false,
    };
    let kt_sem = Semantic {
        db: db.db(),
        view,
        kotlin: true,
    };

    let box_id = vlie_declaration_index::resolve_type_id(db.db(), "p", "Box").expect("Box");
    let any_id = vlie_declaration_index::resolve_type_id(db.db(), "kotlin", "Any").expect("Any");
    let str_id = vlie_declaration_index::resolve_type_id(db.db(), "kotlin", "String").expect("Str");
    let t_var = Type::new(
        db.db(),
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let any_ty = applied(db.db(), any_id, Vec::new(), None, Nullability::NotNull);
    let str_ty = applied(db.db(), str_id, Vec::new(), None, Nullability::NotNull);

    let dnn = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([t_var, any_ty])),
        Nullability::NotNull,
    );
    assert!(matches!(
        kt_sem.type_ref(dnn),
        Some(TypeRef::DefinitelyNonNull(_))
    ));
    assert!(matches!(
        java_sem.type_ref(dnn),
        Some(TypeRef::TypeVariable { .. })
    ));

    // General intersection [T, String] -> None in both languages.
    let general = Type::new(
        db.db(),
        TypeKind::Intersection(Box::new([t_var, str_ty])),
        Nullability::NotNull,
    );
    assert!(kt_sem.type_ref(general).is_none());
    assert!(java_sem.type_ref(general).is_none());
}

#[test]
fn semantic_type_ref_handles_nested_outer_applied_wildcards_depth_and_unrepresentable() {
    let nested = "package lib; public class A<X> { public class B<Y> { public class C<Z> {} } }";
    let (db, file) = setup(
        &[(Language::Java, nested)],
        Language::Java,
        "package p; class U {}",
    );
    let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
    let sem = Semantic {
        db: db.db(),
        view,
        kotlin: false,
    };

    let int_ty = Type::new(
        db.db(),
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    let a_id = vlie_declaration_index::resolve_type_id(db.db(), "lib", "A").expect("A");
    let b_id =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, a_id, "B").expect("B");
    let c_id =
        vlie_declaration_index::declared_nested_type_id_in(db.db(), view, b_id, "C").expect("C");

    let a_ty = applied(
        db.db(),
        a_id,
        vec![TypeArg::Covariant(int_ty)],
        None,
        Nullability::NotNull,
    );
    let b_ty = applied(
        db.db(),
        b_id,
        vec![TypeArg::Contravariant(int_ty)],
        Some(a_ty),
        Nullability::NotNull,
    );
    let c_ty = applied(
        db.db(),
        c_id,
        vec![TypeArg::Star],
        Some(b_ty),
        Nullability::NotNull,
    );
    let c_ref = sem.type_ref(c_ty).expect("A.B.C");
    match c_ref {
        TypeRef::Named {
            name,
            type_args,
            qualifier_args,
            ..
        } => {
            assert_eq!(name.as_str(), "C");
            assert_eq!(type_args.as_ref(), &[TypeRef::Wildcard { bound: None }]);
            assert_eq!(qualifier_args.len(), 3); // lib, A, B
            assert!(qualifier_args[0].is_empty());
            assert!(matches!(
                qualifier_args[1].as_ref(),
                [TypeRef::Wildcard {
                    bound: Some((WildcardBound::Extends, _))
                }]
            ));
            assert!(matches!(
                qualifier_args[2].as_ref(),
                [TypeRef::Wildcard {
                    bound: Some((WildcardBound::Super, _))
                }]
            ));
        }
        other => panic!("expected Named, got {other:?}"),
    }

    // MAX_DEPTH (32) guard returns None.
    let list_id = vlie_declaration_index::resolve_type_id(db.db(), "java.util", "List").expect("L");
    let mut deep = int_ty;
    for _ in 0..40 {
        deep = applied(
            db.db(),
            list_id,
            vec![TypeArg::Invariant(deep)],
            None,
            Nullability::NotNull,
        );
    }
    assert!(sem.type_ref(deep).is_none());

    // Error, IntegerLiteral, InferVar, Anonymous -> None.
    let err_ty = Type::new(db.db(), TypeKind::Error, Nullability::NotNull);
    let lit_ty = Type::new(
        db.db(),
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let infer_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let anon_id = TypeId::new(
        db.db(),
        DeclOrigin::Anonymous {
            file: file.file_id(db.db()),
            top_level: Some(0),
            nesting: Box::default(),
            owner: vlie_salsa::BodyOwner::Member(0),
            inner: Box::default(),
            anon_index: 0,
        },
        FqName::from_segments("p", &["$anon"]),
    );
    let anon_ty = applied(db.db(), anon_id, Vec::new(), None, Nullability::NotNull);
    for bad in [err_ty, lit_ty, infer_ty, anon_ty] {
        assert!(sem.type_ref(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn inherited_type_resolves_multi_level_generic_chain_and_unrelated_none() {
    let others = [
        (Language::Java, "package p; public interface Root<A> {}"),
        (
            Language::Java,
            "package p; public class Mid<B> implements Root<java.util.List<B>> {}",
        ),
        (Language::Java, "package p; public class Unrelated {}"),
    ];
    let main = "package p; class Leaf extends Mid<String> { /*^*/ }";
    let (db, file) = setup(&others, Language::Java, main);
    let access = access_at(db.db(), file, "/*^*/");
    let leaf = vlie_declaration_index::resolve_type_id(db.db(), "p", "Leaf").expect("Leaf");
    let root = vlie_declaration_index::resolve_type_id(db.db(), "p", "Root").expect("Root");
    let unrelated =
        vlie_declaration_index::resolve_type_id(db.db(), "p", "Unrelated").expect("Unrelated");

    let inh = inherited_type(&access, leaf, root).expect("inherited Root");
    match inh.kind(db.db()) {
        TypeKind::Applied { base, args, .. } => {
            assert_eq!(*base, root);
            assert_eq!(args.len(), 1);
        }
        other => panic!("expected Applied Root, got {other:?}"),
    }
    assert!(inherited_type(&access, leaf, unrelated).is_none());
}

#[test]
fn raw_supertype_erases_method_type_params_and_type_variable_bounds() {
    let base = "package p;\n\
                public class Base<T extends String> {\n\
                    public <U> T transform(T input, U extra) { return input; }\n\
                }\n";
    let main = "package p; class Sub extends Base { /*^*/ }";
    let (db, file) = setup(&[(Language::Java, base)], Language::Java, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");
    let member = find_member(&access, owner, "transform");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member,
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("erased");
    assert_eq!(
        rendered.signature,
        "public String transform(String input, Object extra)"
    );
}

#[test]
fn method_type_parameter_shadowing_and_t2_t3_collision_renaming() {
    let base = "package p;\n\
                public class Base<E> {\n\
                    public <E> E shadow(E x) { return x; }\n\
                    public <T, T2> void clash(E first, T second, T2 third) {}\n\
                }\n";
    let main = "package p; class Sub<T> extends Base<T> { /*^*/ }";
    let (db, file) = setup(&[(Language::Java, base)], Language::Java, main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");

    // Method's own `<E>` shadows class's `E`, so `E` is NOT replaced by `T`.
    let shadow = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "shadow"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("shadow");
    assert_eq!(shadow.signature, "public <E> E shadow(E x)");

    // Substituting `E -> T` would capture method's `<T>`, and `T2` is already
    // taken, so method's `<T>` is renamed to `T3`!
    let clash = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "clash"),
            is_abstract: false,
            from_interface: false,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("clash");
    assert_eq!(
        clash.signature,
        "public <T3, T2> void clash(T first, T3 second, T2 third)"
    );
}

#[test]
fn kotlin_overriding_java_wildcard_projection_collapsing_and_null_marked_bounds() {
    let java_base = "package p;\n\
                     import java.util.List;\n\
                     import org.jspecify.annotations.NullMarked;\n\
                     @NullMarked\n\
                     public interface Base {\n\
                         <T> void marked(T item, List<? super String> consumer, List raw);\n\
                     }\n";
    let kt_main = "package p\nclass Sub : Base { /*^*/ }\n";
    let (db, file) = setup(&[(Language::Java, java_base)], Language::Kotlin, kt_main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "p", "Base").expect("Base");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "marked"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("marked");
    // `@NullMarked` adds `: Any` bound to `<T>`, `List<? super String>` maps
    // to `MutableList<in String>`, and raw `List` becomes `List<*>`.
    assert_eq!(
        rendered.signature,
        "override fun <T : Any> marked(item: T, consumer: MutableList<in String>, raw: List<*>)"
    );

    // Wildcard against parameter's own variance collapses to `*`:
    // `Consumer<in T>` with `? extends String` -> `Consumer<*>`,
    // `Producer<out T>` with `? super String` -> `Producer<*>`.
    let variance_kt = "package p\ninterface Producer<out E>\ninterface Consumer<in E>";
    let variance_java = "package p;\n\
                         public interface VarBase {\n\
                             void check(Producer<? super String> p, Consumer<? extends String> c);\n\
                         }\n";
    let kt_sub = "package p\nclass VarSub : VarBase { /*^*/ }\n";
    let (db2, file2) = setup(
        &[
            (Language::Kotlin, variance_kt),
            (Language::Java, variance_java),
        ],
        Language::Kotlin,
        kt_sub,
    );
    let access2 = access_at(db2.db(), file2, "/*^*/");
    let sub2 = vlie_declaration_index::resolve_type_id(db2.db(), "p", "VarSub").expect("VarSub");
    let owner2 =
        vlie_declaration_index::resolve_type_id(db2.db(), "p", "VarBase").expect("VarBase");
    let rendered2 = render(
        &access2,
        sub2,
        Inherited {
            member: find_member(&access2, owner2, "check"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("var check");
    assert_eq!(
        rendered2.signature,
        "override fun check(p: Producer<*>, c: Consumer<*>)"
    );
}

#[test]
fn nested_generic_outer_classes_keep_outer_type_arguments_in_override() {
    let outer = "package lib;\n\
                 public class A<X> {\n\
                     public class B<Y> {\n\
                         public class C<Z> {}\n\
                     }\n\
                 }\n";
    let base = "package lib;\n\
                public interface Base {\n\
                    A<String>.B<Integer>.C<String> make();\n\
                }\n";
    let main = "package p; class Sub implements lib.Base { /*^*/ }";
    let (db, file) = setup(
        &[(Language::Java, outer), (Language::Java, base)],
        Language::Java,
        main,
    );
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "lib", "Base").expect("Base");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "make"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("nested outer");
    assert_eq!(
        rendered.signature,
        "public lib.A<String>.B<Integer>.C<String> make()"
    );
}

#[test]
fn kotlin_override_qualifies_shadowed_builtin_and_maps_boxed_java_integer_to_nullable_int() {
    let java_base = "package lib; public interface Base { Integer count(String s); }";
    let kt_main = "package p\nimport lib.Base\nclass String\nclass Sub : Base { /*^*/ }\n";
    let (db, file) = setup(&[(Language::Java, java_base)], Language::Kotlin, kt_main);
    let access = access_at(db.db(), file, "/*^*/");
    let sub = vlie_declaration_index::resolve_type_id(db.db(), "p", "Sub").expect("Sub");
    let owner = vlie_declaration_index::resolve_type_id(db.db(), "lib", "Base").expect("Base");
    let rendered = render(
        &access,
        sub,
        Inherited {
            member: find_member(&access, owner, "count"),
            is_abstract: true,
            from_interface: true,
            mapped: None,
        },
        &Written::default(),
    )
    .expect("shadowed builtin");
    assert_eq!(
        rendered.signature,
        "override fun count(s: kotlin.String): Int?"
    );
}
