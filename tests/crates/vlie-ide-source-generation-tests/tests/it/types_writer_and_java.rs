// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests of `vlie_ide_source_generation::types` (`TypeWriter`, `import_edit`,
//! `Unrepresentable`) and `types/java.rs` edge cases.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_ide_source_generation::formatting::FormatOptions;
use vlie_ide_source_generation::types::{
    Scope, Slot, TypeWriter, Unrepresentable, import_edit, type_node,
};
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TestDb, TypeId};
use vlie_type_model::{
    CaptureSite, InferVarFlavour, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind,
};

const JAVA_STUBS: &[&str] = &[
    "package java.lang; public class Object {}",
    "package java.lang; public final class String {}",
    "package java.lang; public class Number {}",
    "package java.lang; public final class Integer extends Number {}",
    "package java.util; public interface List<E> {}",
    "package java.util; public interface Map<K, V> {}",
];

struct JavaCase {
    db: TestDb,
    file: SourceFile,
}

impl JavaCase {
    fn new(others: &[&str], main: &str) -> Self {
        let mut db = TestDb::new();
        for stub in JAVA_STUBS.iter().chain(others) {
            db.add_java(stub);
        }
        let file = db.add_java(main).0;
        db.seal_workspace();
        Self { db, file }
    }

    fn at(&self) -> TextSize {
        let offset = self
            .file
            .content(self.db.db())
            .find("/*^*/")
            .expect("/*^*/");
        TextSize::try_from(offset).expect("offset")
    }

    fn expr_ty(&self) -> Type<'_> {
        let text = self.file.content(self.db.db());
        let start = text.find("/*<*/").expect("start") + "/*<*/".len();
        let end = text.find("/*>*/").expect("end");
        let range = TextRange::new(
            TextSize::try_from(start).expect("start"),
            TextSize::try_from(end).expect("end"),
        );
        vlie_ide_symbol_queries::expression_types::expression_type(self.db.db(), self.file, range)
            .expect("expression type")
    }

    fn set_release(&mut self, release: u8) {
        let id = self.file.file_id(self.db.db());
        let target = TargetVersions {
            java: JavaVersion(release),
            ..Default::default()
        };
        let versions = vlie_salsa::LanguageVersions::new(
            self.db.db(),
            std::iter::once((id, target)).collect(),
            Default::default(),
        );
        self.db.db_mut().set_language_versions(versions);
    }

    fn write_ty(&self, ty: Type<'_>, slot: Slot) -> Result<(String, Vec<String>), Unrepresentable> {
        let scope = Scope {
            at: self.at(),
            slot,
        };
        type_node(self.db.db(), self.file, scope, ty).map(|n| {
            (
                n.syntax.syntax().text().to_string(),
                n.imports.iter().map(ToString::to_string).collect(),
            )
        })
    }
}

fn applied<'db>(
    db: &'db dyn Db,
    base: TypeId<'db>,
    args: Vec<TypeArg<'db>>,
    outer: Option<Type<'db>>,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: args.into(),
            outer,
        },
        Nullability::NotNull,
    )
}

#[test]
fn type_writer_rolls_back_imports_when_a_nested_argument_fails() {
    let case = JavaCase::new(
        &["package lib; public class Foo {}"],
        "package p; class C { void f() { /*^*/ } }",
    );
    let db = case.db.db();
    let map = vlie_declaration_index::resolve_type_id(db, "java.util", "Map").expect("Map");
    let foo = vlie_declaration_index::resolve_type_id(db, "lib", "Foo").expect("Foo");
    let list = vlie_declaration_index::resolve_type_id(db, "java.util", "List").expect("List");
    let anon_id = TypeId::new(
        db,
        DeclOrigin::Anonymous {
            file: case.file.file_id(db),
            top_level: Some(0),
            nesting: Box::default(),
            owner: vlie_salsa::BodyOwner::Member(0),
            inner: Box::default(),
            anon_index: 0,
        },
        FqName::from_segments("p", &["$anon"]),
    );
    let bad = applied(
        db,
        map,
        vec![
            TypeArg::Invariant(applied(db, foo, Vec::new(), None)),
            TypeArg::Invariant(applied(db, anon_id, Vec::new(), None)),
        ],
        None,
    );

    let mut writer = TypeWriter::new(db, case.file, case.at());
    assert_eq!(
        writer.write(bad, Slot::Other).map(|_| ()),
        Err(Unrepresentable::Anonymous)
    );
    // Neither `java.util.Map` nor `lib.Foo` leaked into `writer.imports()`.
    assert!(writer.imports().is_empty(), "{:?}", writer.imports());

    // Subsequent valid write still works and records only its own import.
    let good = applied(
        db,
        list,
        vec![TypeArg::Invariant(applied(db, foo, Vec::new(), None))],
        None,
    );
    let written = writer.write(good, Slot::Other).expect("valid write");
    assert_eq!(written.syntax().text().to_string(), "List<Foo>");
    assert_eq!(writer.imports(), ["java.util.List", "lib.Foo"]);
}

#[test]
fn type_writer_returns_not_denotable_for_unsupported_languages() {
    for lang in [Language::Groovy, Language::Scala, Language::Unknown] {
        let mut db = TestDb::new();
        for stub in JAVA_STUBS {
            db.add_java(stub);
        }
        let file = db.add_file_lang("class C {}", lang).0;
        db.seal_workspace();
        let str_id = vlie_declaration_index::resolve_type_id(db.db(), "java.lang", "String")
            .expect("String");
        let str_ty = applied(db.db(), str_id, Vec::new(), None);
        let mut writer = TypeWriter::new(db.db(), file, TextSize::from(0));
        assert_eq!(
            writer.write(str_ty, Slot::Other).map(|_| ()),
            Err(Unrepresentable::NotDenotable),
            "{lang:?}"
        );
    }
}

#[test]
fn import_edit_returns_none_for_empty_or_already_imported_and_formats_new_imports() {
    let case = JavaCase::new(
        &[],
        "package p;\n\nimport java.util.List;\n\nclass C { /*^*/ }\n",
    );
    let opts = FormatOptions::default();
    assert_eq!(import_edit(case.db.db(), case.file, &[], &opts), None);
    assert_eq!(
        import_edit(
            case.db.db(),
            case.file,
            &[SmolStr::new("java.util.List")],
            &opts
        ),
        None
    );

    let (range, text) = import_edit(
        case.db.db(),
        case.file,
        &[SmolStr::new("java.util.Map")],
        &opts,
    )
    .expect("import edit");
    let mut out = case.file.content(case.db.db()).to_string();
    out.replace_range(std::ops::Range::<usize>::from(range), &text);
    assert!(
        out.contains("import java.util.List;\nimport java.util.Map;\n"),
        "{out}"
    );
}

#[test]
fn java_slot_local_uses_explicit_type_on_java_9_and_var_on_java_10() {
    let mut case = JavaCase::new(
        &[
            "package lib; public class S { public static java.util.List<String> get() { return null; } }",
        ],
        "package p; class C { void f() { /*^*/ Object o = /*<*/lib.S.get()/*>*/; } }",
    );
    case.set_release(9);
    assert_eq!(
        case.write_ty(case.expr_ty(), Slot::Local),
        Ok(("List<String>".to_owned(), vec!["java.util.List".to_owned()]))
    );

    case.set_release(10);
    assert_eq!(
        case.write_ty(case.expr_ty(), Slot::Local),
        Ok(("var".to_owned(), Vec::new()))
    );
}

#[test]
fn java_writes_all_eight_primitives_and_multidimensional_arrays() {
    let case = JavaCase::new(&[], "package p; class C { void f() { /*^*/ } }");
    let db = case.db.db();
    for (prim, expected) in [
        (PrimitiveType::Boolean, "boolean"),
        (PrimitiveType::Byte, "byte"),
        (PrimitiveType::Short, "short"),
        (PrimitiveType::Char, "char"),
        (PrimitiveType::Int, "int"),
        (PrimitiveType::Long, "long"),
        (PrimitiveType::Float, "float"),
        (PrimitiveType::Double, "double"),
    ] {
        let ty = Type::new(db, TypeKind::Primitive(prim), Nullability::NotNull);
        assert_eq!(
            case.write_ty(ty, Slot::Other),
            Ok((expected.to_owned(), Vec::new()))
        );
    }

    // 3D primitive array: int[][][]
    let int_ty = Type::new(
        db,
        TypeKind::Primitive(PrimitiveType::Int),
        Nullability::NotNull,
    );
    let arr1 = Type::new(db, TypeKind::Array(int_ty), Nullability::NotNull);
    let arr2 = Type::new(db, TypeKind::Array(arr1), Nullability::NotNull);
    let arr3 = Type::new(db, TypeKind::Array(arr2), Nullability::NotNull);
    assert_eq!(
        case.write_ty(arr3, Slot::Other),
        Ok(("int[][][]".to_owned(), Vec::new()))
    );

    // Array nested past MAX_DEPTH (64) -> NotDenotable.
    let mut deep_arr = int_ty;
    for _ in 0..70 {
        deep_arr = Type::new(db, TypeKind::Array(deep_arr), Nullability::NotNull);
    }
    assert_eq!(
        case.write_ty(deep_arr, Slot::Other),
        Err(Unrepresentable::NotDenotable)
    );
}

#[test]
fn java_covariant_object_wildcard_writes_unbounded_question_mark() {
    let case = JavaCase::new(&[], "package p; class C { void f() { /*^*/ } }");
    let db = case.db.db();
    let list = vlie_declaration_index::resolve_type_id(db, "java.util", "List").expect("List");
    let obj = vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").expect("Object");
    let obj_ty = applied(db, obj, Vec::new(), None);
    let list_cov_obj = applied(db, list, vec![TypeArg::Covariant(obj_ty)], None);
    assert_eq!(
        case.write_ty(list_cov_obj, Slot::Other),
        Ok(("List<?>".to_owned(), vec!["java.util.List".to_owned()]))
    );
}

#[test]
fn java_captured_lower_bound_and_intersection_upper_bound() {
    let case = JavaCase::new(
        &[
            "package lib; public interface A {}",
            "package lib; public interface B {}",
        ],
        "package p; import java.util.List; import lib.A; import lib.B; class C { void f() { /*^*/ } }",
    );
    let db = case.db.db();
    let list = vlie_declaration_index::resolve_type_id(db, "java.util", "List").expect("List");
    let obj = vlie_declaration_index::resolve_type_id(db, "java.lang", "Object").expect("Object");
    let int_id =
        vlie_declaration_index::resolve_type_id(db, "java.lang", "Integer").expect("Integer");
    let a_id = vlie_declaration_index::resolve_type_id(db, "lib", "A").expect("A");
    let b_id = vlie_declaration_index::resolve_type_id(db, "lib", "B").expect("B");

    let obj_ty = applied(db, obj, Vec::new(), None);
    let int_ty = applied(db, int_id, Vec::new(), None);
    let a_ty = applied(db, a_id, Vec::new(), None);
    let b_ty = applied(db, b_id, Vec::new(), None);

    // Capture with lower bound Integer as type arg -> `List<? super Integer>`.
    let cap_lower = Type::new(
        db,
        TypeKind::Captured {
            owner: list,
            index: 0,
            upper: obj_ty,
            lower: Some(int_ty),
            site: CaptureSite::Expression(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let list_cap_lower = applied(db, list, vec![TypeArg::Invariant(cap_lower)], None);
    assert_eq!(
        case.write_ty(list_cap_lower, Slot::Other),
        Ok(("List<? super Integer>".to_owned(), Vec::new()))
    );

    // Capture with intersection upper bound (A & B):
    // - top-level takes leftmost bound `A`
    // - as type argument writes `?`
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([a_ty, b_ty])),
        Nullability::NotNull,
    );
    let cap_inter = Type::new(
        db,
        TypeKind::Captured {
            owner: list,
            index: 0,
            upper: inter,
            lower: None,
            site: CaptureSite::Expression(2),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        case.write_ty(cap_inter, Slot::Other),
        Ok(("A".to_owned(), Vec::new()))
    );
    let list_cap_inter = applied(db, list, vec![TypeArg::Invariant(cap_inter)], None);
    assert_eq!(
        case.write_ty(list_cap_inter, Slot::Other),
        Ok(("List<?>".to_owned(), Vec::new()))
    );
}

#[test]
fn java_invalid_type_names_respect_java_release_level() {
    for (name, allowed_release, refused_release) in [
        ("yield", 13_u8, 14_u8),
        ("record", 15, 16),
        ("sealed", 16, 17),
        ("permits", 16, 17),
        ("_", 8, 9),
    ] {
        let mut case = JavaCase::new(
            &[&format!("package p; public class {name} {{}}")],
            "package p; class C { void f() { /*^*/ } }",
        );
        case.set_release(allowed_release);
        let fake_id = vlie_declaration_index::resolve_type_id(case.db.db(), "p", name)
            .unwrap_or_else(|| {
                TypeId::new(
                    case.db.db(),
                    DeclOrigin::Bytecode,
                    FqName::from_segments("p", &[name]),
                )
            });
        let ty = applied(case.db.db(), fake_id, Vec::new(), None);
        assert!(
            case.write_ty(ty, Slot::Other).is_ok(),
            "{name} should be allowed on Java {allowed_release}: {:?}",
            case.write_ty(ty, Slot::Other)
        );

        case.set_release(refused_release);
        let fake_id = vlie_declaration_index::resolve_type_id(case.db.db(), "p", name)
            .unwrap_or_else(|| {
                TypeId::new(
                    case.db.db(),
                    DeclOrigin::Bytecode,
                    FqName::from_segments("p", &[name]),
                )
            });
        let ty = applied(case.db.db(), fake_id, Vec::new(), None);
        assert_eq!(
            case.write_ty(ty, Slot::Other),
            Err(Unrepresentable::InvalidName),
            "{name} should be InvalidName on Java {refused_release}"
        );
    }
}

#[test]
fn java_outer_class_segment_uses_type_name_context_while_package_uses_ordinary() {
    // Shadow both `Inner` and `Foo` in package `p` so neither can be imported
    // by simple name and both must fall back to qualified spelling with `outer: None`.
    let mut case = JavaCase::new(
        &[
            "package p; public class Inner {}",
            "package p; public class Foo {}",
        ],
        "package p; class C { void f() { /*^*/ } }",
    );
    case.set_release(17);
    let db = case.db.db();

    // `lib.var.Inner` with `outer: None`: `var` is an outer class segment ->
    // `NameContext::Type` -> InvalidName on Java 17.
    let outer_var = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("lib", &["var", "Inner"]),
    );
    let inner_ty = applied(db, outer_var, Vec::new(), None);
    assert_eq!(
        case.write_ty(inner_ty, Slot::Other),
        Err(Unrepresentable::InvalidName)
    );

    // `lib.var.Foo` with shadowed simple name `Foo`: qualified fallback writes
    // package segment `var` in `NameContext::Ordinary`, which is allowed on Java 17.
    let pkg_var = TypeId::new(
        db,
        DeclOrigin::Bytecode,
        FqName::from_segments("lib.var", &["Foo"]),
    );
    let pkg_var_ty = applied(db, pkg_var, Vec::new(), None);
    assert_eq!(
        case.write_ty(pkg_var_ty, Slot::Other),
        Ok(("lib.var.Foo".to_owned(), Vec::new()))
    );
}

#[test]
fn java_var_check_denotable_refuses_error_never_infer_var_function_and_bad_capture_bounds() {
    let mut case = JavaCase::new(&[], "package p; class C { void f() { /*^*/ } }");
    case.set_release(17);
    let db = case.db.db();
    let list = vlie_declaration_index::resolve_type_id(db, "java.util", "List").expect("List");
    let str_id = vlie_declaration_index::resolve_type_id(db, "java.lang", "String").expect("Str");
    let str_ty = applied(db, str_id, Vec::new(), None);

    let err_ty = Type::new(db, TypeKind::Error, Nullability::NotNull);
    let never_ty = Type::new(db, TypeKind::Never, Nullability::Nullable);
    let infer_ty = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(7),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::default(),
            ret: str_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let arr_err = Type::new(db, TypeKind::Array(err_ty), Nullability::NotNull);
    let cap_bad_lower = Type::new(
        db,
        TypeKind::Captured {
            owner: list,
            index: 0,
            upper: str_ty,
            lower: Some(err_ty),
            site: CaptureSite::Expression(9),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );

    for (ty, expected) in [
        (err_ty, Unrepresentable::NotDenotable),
        (never_ty, Unrepresentable::NotDenotable),
        (infer_ty, Unrepresentable::NotDenotable),
        (fn_ty, Unrepresentable::NotDenotable),
        (arr_err, Unrepresentable::NotDenotable),
        (cap_bad_lower, Unrepresentable::NotDenotable),
    ] {
        assert_eq!(case.write_ty(ty, Slot::Local), Err(expected), "{ty:?}");
    }
}

#[test]
fn unrepresentable_display_messages_are_non_empty() {
    for err in [
        Unrepresentable::Intersection,
        Unrepresentable::Anonymous,
        Unrepresentable::NotDenotable,
        Unrepresentable::Void,
        Unrepresentable::OutOfScope,
        Unrepresentable::Shadowed,
        Unrepresentable::Inaccessible,
        Unrepresentable::InvalidName,
    ] {
        assert!(!err.to_string().is_empty(), "{err:?}");
    }
}
