// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declarations, the compiler and the configuration a body is read with.

use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashSet;
use vlie_core::{KotlinCompilerVersion, KotlincChange, TargetVersions};
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_hir_queries::{FunctionLoc, file_functions, inner_class_type_id};
use vlie_item_tree::Modifiers;
use vlie_salsa::{DiagnosticsConfig, LanguageVersions, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type};
use vlie_type_relations::functional::SamRule;
use vlie_type_views::kotlin_view::builtin;

use crate::support::{class_id, class_of, context, java, kotlin};

#[test]
fn a_class_is_read_with_its_declared_members_and_supertypes() {
    let (db, file) = java("class A extends B { void f() {} int x; } class B {}");
    let ctx = context(&*db, file, 0);
    let (a, b) = (class_id(&*db, file, "A"), class_id(&*db, file, "B"));
    let declared = ctx.type_decl(a);
    assert_eq!(
        declared
            .member(&*db, 0)
            .map(|member| member.name.to_string()),
        Some("f".into())
    );
    assert_eq!(
        declared
            .member(&*db, 1)
            .map(|member| member.name.to_string()),
        Some("x".into())
    );
    let bases: Vec<_> = ctx.supertypes_of(a).iter().collect();
    assert_eq!(bases, [b]);
}

/// The members a body's class lists are its own declarations. The class index
/// has no entry for it.
#[test]
fn a_method_has_its_modifiers_wherever_its_class_is_declared() {
    let source = "class A {
        static void s() { class L { int x; final void m() {} } }
        void p() { new A() { int y; synchronized void n() {} }; }
        int z;
    }";
    let (db, file) = java(source);
    let ctx = context(&*db, file, 0);
    let class = class_id(&*db, file, "A");
    assert_eq!(ctx.method_modifiers(class, 0), Some(Modifiers::STATIC));
    assert_eq!(ctx.method_modifiers(class, 1), Some(Modifiers::default()));
    assert_eq!(ctx.method_modifiers(class, 2), None, "a field is no method");
    assert_eq!(ctx.method_modifiers(class, 9), None, "no such member");

    let inner: FxHashSet<_> = file_functions(&*db, file)
        .into_iter()
        .filter_map(|function| inner_class_type_id(&*db, function))
        .collect();
    assert_eq!(inner.len(), 2);
    for modifiers in [Modifiers::FINAL, Modifiers::SYNCHRONIZED] {
        let declared = inner
            .iter()
            .filter(|&&class| ctx.method_modifiers(class, 1) == Some(modifiers))
            .count();
        assert_eq!(declared, 1, "{modifiers:?}");
    }
    for class in inner {
        assert_eq!(ctx.method_modifiers(class, 0), None, "a field is no method");
        assert_eq!(ctx.method_modifiers(class, 2), None, "no such member");
    }
}

/// Only a lookup through a delegate's type leaves members out.
#[test]
fn a_member_is_hidden_by_its_class_and_index() {
    let (db, file) = java("class A { void f() {} void g() {} } class B { void f() {} }");
    let mut ctx = context(&*db, file, 0);
    let (a, b) = (class_id(&*db, file, "A"), class_id(&*db, file, "B"));
    assert!(!ctx.is_hidden(a, 0));
    ctx.hidden_members.insert((a, 0));
    assert!(ctx.is_hidden(a, 0));
    assert!(!ctx.is_hidden(a, 1));
    assert!(!ctx.is_hidden(b, 0));
}

/// A Java body sees what kotlinc compiles a property to, its accessors. A
/// Kotlin body sees the property.
#[test]
fn the_reader_decides_how_a_kotlin_file_is_declared() {
    let (mut db, kotlin_file) = TestDb::single_kotlin("fun f() {}\nclass A { val x = 1 }");
    let (java_file, _) = db.add_java("class J { void g() {} }");
    db.seal_workspace();
    let from_kotlin = context(&*db, kotlin_file, 0);
    let from_java = context(&*db, java_file, 0);
    let written = from_kotlin.declarations(kotlin_file);
    let compiled = from_java.declarations(kotlin_file);
    assert_ne!(written, compiled);
    assert_eq!(
        from_java.declarations(java_file),
        from_kotlin.declarations(java_file)
    );
}

#[test]
fn a_member_is_declared_as_the_function_at_its_index() {
    let (db, file) = java("class A { void f() {} } class B { int x; void g() {} void h() {} }");
    let ctx = context(&*db, file, 0);
    let class = ItemLoc::top_level(1);
    for index in [1, 2] {
        let declared = FunctionLoc::of_member(&*db, file.file_id(&*db), class.clone(), index);
        assert_eq!(
            ctx.declared_member_function(file, &class, index),
            declared,
            "{index}"
        );
        assert!(file_functions(&*db, file).contains(&declared), "{index}");
    }
}

fn compiled_by(db: &mut TestDb, compiler: Option<KotlinCompilerVersion>) {
    let versions = TargetVersions {
        kotlin_compiler: compiler,
        ..TargetVersions::default()
    };
    let versions = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(versions);
}

/// JLS 9.8 for Java. kotlinc converts a lambda to a sealed Java interface
/// until 2.5.0 only.
#[test]
fn the_language_and_its_compiler_decide_the_functional_interfaces() {
    let (db, file) = java("class A { void f() {} }");
    assert_eq!(context(&*db, file, 0).sam_rule(), SamRule::Java);
    let (mut db, file) = kotlin("fun f() {}");
    for (version, rule) in [
        ((2, 4, 20), SamRule::Kotlin),
        ((2, 5, 0), SamRule::KotlinUnsealed),
        ((2, 6, 0), SamRule::KotlinUnsealed),
    ] {
        let (major, minor, patch) = version;
        compiled_by(
            &mut db,
            Some(KotlinCompilerVersion::new(major, minor, patch)),
        );
        assert_eq!(context(&*db, file, 0).sam_rule(), rule, "{version:?}");
    }
}

#[test]
fn a_change_of_kotlinc_applies_from_its_release_on() {
    let (mut db, file) = kotlin("fun f() {}");
    for (version, has) in [((2, 1, 21), false), ((2, 2, 0), true), ((2, 2, 1), true)] {
        let (major, minor, patch) = version;
        compiled_by(
            &mut db,
            Some(KotlinCompilerVersion::new(major, minor, patch)),
        );
        let ctx = context(&*db, file, 0);
        assert_eq!(
            ctx.kotlinc_has(KotlincChange::RepeatedSuspendInType),
            has,
            "{version:?}"
        );
    }
}

fn configured(db: &mut TestDb, disabled: &[&str]) {
    let inner = db.db_mut();
    let disabled: BTreeSet<String> = disabled.iter().map(|code| (*code).to_string()).collect();
    let config = DiagnosticsConfig::builder(
        disabled,
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None::<Severity>,
    )
    .new(inner);
    inner.set_diagnostics_config(config);
}

/// A check whose every report the configuration drops doesn't run. An error
/// of the language is no such check.
#[test]
fn a_check_runs_unless_the_configuration_turns_it_off() {
    let (mut db, file) = java("class A { void f() {} }");
    let warning = DiagnosticKind::RedundantCast;
    let error = DiagnosticKind::JIllegalParenthesizedExpression;
    configured(&mut db, &[]);
    let before = context(&*db, file, 0).check_enabled(error);
    configured(&mut db, &[warning.code()]);
    let ctx = context(&*db, file, 0);
    assert!(!ctx.check_enabled(warning));
    assert!(before && ctx.check_enabled(error));
}

/// Java's `int` is a primitive type, Kotlin's `Int` a class.
#[test]
fn a_value_has_the_type_its_language_gives_it() {
    let (db, file) = java("class A { void f() {} }");
    let ctx = context(&*db, file, 0);
    for primitive in [PrimitiveType::Int, PrimitiveType::Boolean] {
        assert_eq!(
            ctx.value_type(primitive),
            Type::new_primitive(&*db, primitive)
        );
    }
    assert_eq!(ctx.unit_type(), Type::new_unit(&*db));

    let (db, file) = kotlin("fun f() {}");
    let ctx = context(&*db, file, 0);
    assert_eq!(
        ctx.value_type(PrimitiveType::Int),
        builtin(&*db, ctx.view, "Int")
    );
    assert_eq!(
        ctx.value_type(PrimitiveType::Boolean),
        builtin(&*db, ctx.view, "Boolean")
    );
    assert_eq!(ctx.unit_type(), builtin(&*db, ctx.view, "Unit"));
    assert_ne!(
        ctx.value_type(PrimitiveType::Int),
        Type::new_primitive(&*db, PrimitiveType::Int)
    );
}

#[test]
fn an_unknown_type_is_the_error_type() {
    let (db, file) = java("class A { void f() {} }");
    let ctx = context(&*db, file, 0);
    assert!(matches!(ctx.error_ty(), InferTy::Resolved(ty) if ty == Type::new_error(&*db)));
}

/// A message shows a type as the language of the file writes it.
#[test]
fn a_type_is_shown_in_the_language_of_the_file() {
    for (shown, is_kotlin) in [("int", false), ("Int", true)] {
        let (db, file) = if is_kotlin {
            kotlin("fun f() {}\nclass A")
        } else {
            java("class A { void f() {} }")
        };
        let ctx = context(&*db, file, 0);
        let int = Type::new_primitive(&*db, PrimitiveType::Int);
        assert_eq!(ctx.type_printer().display_type(int), shown);
        let nullable = class_of(&ctx, "A", &[]).with_top_nullability(&*db, Nullability::Nullable);
        let shown = if is_kotlin { "A?" } else { "A" };
        assert_eq!(ctx.type_printer().display_type(nullable), shown);
    }
}

#[test]
fn a_nullability_query_reads_the_file_of_the_body() {
    let (db, file) = java("class A { void f() {} }");
    let ctx = context(&*db, file, 0);
    let scope = ctx.nullability_scope();
    assert_eq!(scope.file, file.file_id(&*db));
    assert_eq!(scope.view, ctx.view);
    assert!(std::ptr::eq(scope.fim, ctx.fim()));
}
