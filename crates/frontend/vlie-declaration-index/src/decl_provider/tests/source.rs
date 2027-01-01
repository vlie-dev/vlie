// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source, facade, and builtin declaration tests for [`super::super::TypeDecl`].

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use smol_str::SmolStr;
use vlie_salsa::{
    Compilation, CompilationId, DeclOrigin, FileCompilations, FqName, TestDb, TypeId,
};

use crate::decl_queries::{ClassViewKey, type_decl, type_decl_in};
use vlie_item_tree::item_tree::{Item, Name, Nullability, TypeRef};
use vlie_item_tree::queries::{file_header, item_tree};

use super::super::kotlin_api;
use super::super::{
    InlineParamKind, ItemLoc, SinceKotlinVersion, SupertypeTypeArg, TypeDecl,
    kotlin_builtin_type_id, source_property_api_availability,
};
use super::{decl_for, decl_for_in};

#[test]
fn supertypes_are_the_references_a_declaration_writes() {
    // Neither an import nor an implicit root takes part, and the first
    // supertype of a Kotlin class stands in the superclass's place.
    let mut db = TestDb::new();
    db.add_java("import p.Base; class J extends Base<String> implements q.I, Missing {}");
    db.add_java("class Bare {}");
    db.add_kotlin("class K : I, Base<String>()");
    db.seal_workspace();
    let db = db.db();
    let name = |ty: &TypeRef| match ty {
        TypeRef::Named {
            qualifier, name, ..
        } => qualifier
            .iter()
            .chain([name])
            .map(Name::as_str)
            .collect::<Vec<_>>()
            .join("."),
        other => panic!("{other:?}"),
    };
    let written = |class: &str| {
        let decl = decl_for(db, class);
        assert!(decl.binary_supertypes(db).is_none(), "{class}");
        (
            decl.superclass().as_ref().map(name),
            decl.interfaces().iter().map(name).collect::<Vec<_>>(),
        )
    };
    let some = |name: &str| Some(name.to_owned());
    assert_eq!(
        written("J"),
        (some("Base"), vec!["q.I".to_owned(), "Missing".to_owned()])
    );
    assert_eq!(written("Bare"), (None, vec![]));
    assert_eq!(written("K"), (some("I"), vec!["Base".to_owned()]));
}

#[test]
fn kotlin_builtin_supertype_type_args_requires_kotlin_package() {
    let db = TestDb::new();
    let db = db.db();

    let mutable_list = kotlin_builtin_type_id(db, "MutableList").expect("MutableList builtin");
    let decl = type_decl(db, mutable_list);

    let foreign_list = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("com.example", &["List"]),
    );
    let nested_list = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("kotlin.collections", &["Outer", "List"]),
    );
    let real_list = kotlin_builtin_type_id(db, "List").expect("List builtin");

    assert!(decl.supertype_type_args(db, foreign_list).is_empty());
    assert!(decl.supertype_type_args(db, nested_list).is_empty());
    assert_eq!(
        *decl.supertype_type_args(db, real_list),
        [SupertypeTypeArg::OwnTypeParam(0)]
    );
}

#[test]
fn source_enum_supertype_type_args_canonicalizes_own_type_id() {
    let mut fixture = TestDb::new();
    let (_, common_file) = fixture.add_kotlin("package p\nexpect enum class Color { RED }\n");
    let (_, jvm_file) = fixture.add_kotlin("package p\nactual enum class Color { RED }\n");
    fixture.seal_workspace();

    let common_id = CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new_static("commonMain"),
    };
    let jvm_id = CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new_static("jvmMain"),
    };
    let table = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(common_file, common_id.clone()), (jvm_file, jvm_id.clone())]),
        BTreeMap::from([
            (common_id.clone(), Compilation::default()),
            (
                jvm_id.clone(),
                Compilation {
                    kmp_depends_on: vec![common_id],
                    ..Compilation::default()
                },
            ),
        ]),
    );
    fixture.db_mut().set_file_compilations(table);

    let db = fixture.db();
    let jvm_view = ClassViewKey::of_compilation(db, jvm_id);
    let expect_tid = TypeId::new(
        db,
        DeclOrigin::Source(common_file),
        FqName::from_segments("p", &["Color"]),
    );
    let actual_tid = TypeId::new(
        db,
        DeclOrigin::Source(jvm_file),
        FqName::from_segments("p", &["Color"]),
    );
    let enum_super = kotlin_builtin_type_id(db, "Enum").expect("kotlin.Enum builtin");

    let decl = type_decl_in(db, jvm_view, expect_tid);
    assert_eq!(
        *decl.supertype_type_args(db, enum_super),
        [SupertypeTypeArg::Concrete(actual_tid, Arc::from([]), None)]
    );
}

#[test]
fn value_class_representation_preserves_nullable_bound() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin(
        r#"
        package p
        import other.Token
        @JvmInline value class NullableImported<T : Token>(val value: T?)
        @JvmInline value class NullableChain<T : U, U : Token>(val value: T?)
        @JvmInline value class NullableUnbounded<T : U, U>(val value: T?)
        @JvmInline value class NullableUnresolved<T : Local>(val value: T?)
        @JvmInline value class NonNullImported<T : Token>(val value: T)
        "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();

    let rep = |name: &str| {
        decl_for_in(db, "p", name)
            .value_class_representation(db)
            .expect("value class has representation")
    };
    assert!(matches!(
        rep("NullableImported"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Token"
    ));
    assert!(matches!(
        rep("NullableChain"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Token"
    ));
    assert!(matches!(
        rep("NullableUnbounded"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Object"
    ));
    assert!(matches!(
        rep("NullableUnresolved"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Local"
    ));
    assert!(matches!(
        rep("NonNullImported"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::NotNull,
            ..
        } if name.as_str() == "Token"
    ));
}

#[test]
fn kotlin_api_availability_reads_header_once_for_many_annotations() {
    let header_executions = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&header_executions);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && format!("{:?}", event.kind).contains("file_header")
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    });

    let mut src = String::from("package p\n");
    for i in 0..40 {
        let _ = writeln!(src, "import dep.pkg{i}.Type{i}");
    }
    src.push_str("import kotlin.SinceKotlin as Since\n");
    for i in 0..32 {
        let _ = writeln!(src, "@Ann{i}");
    }
    src.push_str("@Since(\"2.1\")\n@get:Since(\"2.2\")\nval value: Int = 1\n");

    let (source, file) = fixture.add_kotlin(&src);
    fixture.seal_workspace();
    let db = fixture.db();
    let Some(Item::Property(prop)) = item_tree(db, source).items.first() else {
        panic!("expected top-level property");
    };
    let expected_imports = file_header(db, source).imports.len();

    header_executions.store(0, Ordering::Relaxed);
    kotlin_api::reset_import_visits();
    let avail = source_property_api_availability(db, file, &prop.annotations, &prop.accessors);
    assert_eq!(avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(avail.getter, Some(SinceKotlinVersion::new(2, 2, 0)));
    assert_eq!(
        header_executions.load(Ordering::Relaxed),
        0,
        "file_header is already memoized; availability must not force re-execution"
    );
    assert_eq!(
        kotlin_api::import_visits(),
        expected_imports,
        "availability must inspect each import item exactly once across all annotations"
    );

    // Qualified-only annotations never even load file_header or scan imports.
    let qualified_executions = Arc::new(AtomicUsize::new(0));
    let q_counter = Arc::clone(&qualified_executions);
    let mut q_fixture = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && format!("{:?}", event.kind).contains("file_header")
        {
            q_counter.fetch_add(1, Ordering::Relaxed);
        }
    });
    let (q_source, q_file) =
        q_fixture.add_kotlin("@kotlin.SinceKotlin(\"2.1\")\nval qualified: Int = 1\n");
    q_fixture.seal_workspace();
    let q_db = q_fixture.db();
    let Some(Item::Property(q_prop)) = item_tree(q_db, q_source).items.first() else {
        panic!("expected qualified property");
    };
    qualified_executions.store(0, Ordering::Relaxed);
    kotlin_api::reset_import_visits();
    let q_avail =
        source_property_api_availability(q_db, q_file, &q_prop.annotations, &q_prop.accessors);
    assert_eq!(q_avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(qualified_executions.load(Ordering::Relaxed), 0);
    assert_eq!(kotlin_api::import_visits(), 0);
}

#[test]
fn source_type_param_bound_vars_handles_large_param_lists_and_empty_bounds() {
    let mut fixture = TestDb::new();
    let (source, file) = fixture.add_kotlin(
        r#"
        package p
        class Wide<T0, T1, T2, T3, T4, T5, T6, T7, T8, T9>
            where T9 : T0, T9 : T4, T9 : T8 {
            fun <M0, M1, M2, M3, M4, M5, M6, M7, M8, M9> work()
                where M9 : M1, M9 : M7 {}
        }
        "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();

    let class_decl = decl_for_in(db, "p", "Wide");
    assert!(class_decl.type_param_bounds(db, 0).is_empty());
    assert!(class_decl.type_param_bound_vars(db, 0).is_empty());
    assert_eq!(&*class_decl.type_param_bound_vars(db, 9), &[0, 4, 8]);

    let tree = item_tree(db, source);
    let header = file_header(db, source);
    let work_idx = class_decl
        .members_by_name(db, &Name::new("work"))
        .first()
        .expect("work method")
        .member_index;
    let method_decl = TypeDecl::method_type_params(
        header,
        tree,
        &ItemLoc::top_level(0),
        work_idx,
        DeclOrigin::MethodTypeParams {
            file,
            top_level: 0,
            nesting: Box::new([]),
            member_index: work_idx,
        },
    );
    assert!(method_decl.type_param_bounds(db, 0).is_empty());
    assert!(method_decl.type_param_bound_vars(db, 0).is_empty());
    assert_eq!(&*method_decl.type_param_bound_vars(db, 9), &[1, 7]);
}

#[test]
fn source_type_param_bound_vars_is_linear_and_cached() {
    const P: usize = 64;
    let mut src = String::from("package p\nclass Chain<");
    for i in 0..P {
        if i > 0 {
            src.push_str(", ");
        }
        let _ = write!(src, "T{i}");
        if i > 0 {
            let _ = write!(src, " : T{}", i - 1);
        }
    }
    src.push_str(">\n");

    let mut fixture = TestDb::new();
    fixture.add_kotlin(&src);
    fixture.seal_workspace();
    let db = fixture.db();
    let decl = decl_for_in(db, "p", "Chain");

    super::super::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db, i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    let first_pass = super::super::bound_var_work();
    assert!(
        first_pass > 0 && first_pass <= 4 * P,
        "expected linear O(P + B) work <= {}, got {first_pass}",
        4 * P
    );

    super::super::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db, i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    assert_eq!(
        super::super::bound_var_work(),
        0,
        "second pass must hit the cached table with zero work"
    );
}

#[test]
fn source_and_facade_generic_member_predicates_and_inline_kinds() {
    let mut fixture = TestDb::new();
    fixture.add_java(
        r#"
        package j;
        public class Box {
            public Box() {}
            public <C> Box(C c) {}
            public void plain() {}
            public <T> T generic(T t) { return t; }
            public int field;
        }
        "#,
    );
    let (kt_src, kt_file) = fixture.add_kotlin(
        r#"
        package k
        class Holder {
            fun plain(x: Int) {}
            fun <T> genericFn(x: T): T = x
            val plainProp: Int = 1
            val <T> T.extProp: T get() = this
        }
        fun topPlain(a: Int, b: Int) {}
        fun <T> String.topExt(x: T): T = x
        val topPlainProp: Int = 1
        val <T> T.topGenericProp: T get() = this
        inline fun <T> topInline(
            a: () -> Unit,
            noinline b: () -> Unit,
            crossinline c: () -> Unit,
            d: (() -> Unit)?,
            e: T,
        ) {}
        fun topNonInline(a: () -> Unit) {}
        "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();

    // Java SourceTypeDecl: constructors, methods, fields.
    let java_box = decl_for_in(db, "j", "Box");
    let ctors: Vec<_> = java_box
        .members_by_name(db, &Name::new(vlie_item_tree::CONSTRUCTOR_NAME))
        .iter()
        .map(|m| m.member_index)
        .collect();
    assert_eq!(ctors.len(), 2);
    assert!(!java_box.member_declares_type_params(db, ctors[0]));
    assert!(java_box.member_declares_type_params(db, ctors[1]));
    let j_plain = java_box
        .members_by_name(db, &Name::new("plain"))
        .first()
        .unwrap()
        .member_index;
    let j_generic = java_box
        .members_by_name(db, &Name::new("generic"))
        .first()
        .unwrap()
        .member_index;
    let j_field = java_box
        .members_by_name(db, &Name::new("field"))
        .first()
        .unwrap()
        .member_index;
    assert!(!java_box.member_declares_type_params(db, j_plain));
    assert!(java_box.member_declares_type_params(db, j_generic));
    assert!(!java_box.member_declares_type_params(db, j_field));
    assert!(!java_box.member_declares_type_params(db, 999));

    // Kotlin SourceTypeDecl: methods and properties.
    let holder = decl_for_in(db, "k", "Holder");
    let h_idx = |name: &str| {
        holder
            .members_by_name(db, &Name::new(name))
            .first()
            .unwrap()
            .member_index
    };
    assert!(!holder.member_declares_type_params(db, h_idx("plain")));
    assert!(holder.member_declares_type_params(db, h_idx("genericFn")));
    assert!(!holder.member_declares_type_params(db, h_idx("plainProp")));
    assert!(holder.member_declares_type_params(db, h_idx("extProp")));

    // Kotlin SourceFacadeDecl: generic predicates, param counts, and inline param kinds.
    let tree = item_tree(db, kt_src);
    let facade = TypeDecl::source_facade(kt_file, tree, FqName::from_segments("k", &["TestKt"]));
    let f_idx = |name: &str| {
        facade
            .members_by_name(db, &Name::new(name))
            .first()
            .unwrap()
            .member_index
    };
    let top_plain = f_idx("topPlain");
    let top_ext = f_idx("topExt");
    let top_plain_prop = f_idx("topPlainProp");
    let top_generic_prop = f_idx("topGenericProp");
    let top_inline = f_idx("topInline");
    let top_non_inline = f_idx("topNonInline");

    assert!(!facade.member_declares_type_params(db, top_plain));
    assert!(facade.member_declares_type_params(db, top_ext));
    assert!(!facade.member_declares_type_params(db, top_plain_prop));
    assert!(facade.member_declares_type_params(db, top_generic_prop));
    assert!(!facade.member_declares_type_params(db, 999));

    assert_eq!(facade.member_param_count(db, top_plain), Some(2));
    // Extension function counts its receiver as the first JVM parameter.
    assert_eq!(facade.member_param_count(db, top_ext), Some(2));
    assert_eq!(facade.member_param_count(db, top_plain_prop), None);
    assert_eq!(facade.member_param_count(db, 999), None);

    assert_eq!(
        facade.member_inline_param_kind(db, top_inline, 0),
        Some(InlineParamKind::Inline)
    );
    assert_eq!(
        facade.member_inline_param_kind(db, top_inline, 1),
        Some(InlineParamKind::Noinline)
    );
    assert_eq!(
        facade.member_inline_param_kind(db, top_inline, 2),
        Some(InlineParamKind::Crossinline)
    );
    assert_eq!(
        facade.member_inline_param_kind(db, top_inline, 3),
        Some(InlineParamKind::NonInline)
    );
    assert_eq!(
        facade.member_inline_param_kind(db, top_inline, 4),
        Some(InlineParamKind::NonInline)
    );
    assert_eq!(facade.member_inline_param_kind(db, top_inline, 5), None);
    assert_eq!(
        facade.member_inline_param_kind(db, top_non_inline, 0),
        Some(InlineParamKind::NonInline)
    );
    assert_eq!(facade.member_inline_param_kind(db, top_plain_prop, 0), None);
}
