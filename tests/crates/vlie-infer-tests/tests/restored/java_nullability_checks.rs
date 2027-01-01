// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/java_nullability/checks.rs`.

    use rustc_hash::FxHashMap;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{
        InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind, WarningEnhancementOrigin,
    };

    use crate::infer_compat::walk::substitute_solved_infer_vars;

    /// Regression test: solver finalization traverses the full type DAG and
    /// `warning_enhancement`, solving inference variables that occur only
    /// inside an enhancement and preserving top-level enhancements across
    /// rebuilt `Applied`, `Array`, `Function`, and `Intersection` nodes.
    #[test]
    fn solver_finalization_substitutes_inside_and_preserves_warning_enhancements() {
        let db = TestDb::default();
        let string_id = TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin", &["String"]),
        );
        let list_id = TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            FqName::from_segments("java.util", &["List"]),
        );
        let ro_list_id = TypeId::new(
            db.db(),
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin.collections", &["List"]),
        );
        let string_ty = Type::new(
            db.db(),
            TypeKind::Applied {
                base: string_id,
                args: Box::default(),
                outer: None,
            },
            Nullability::NotNull,
        );
        let var_id = InferVarId::new(7);
        let var_ty = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: var_id,
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        );
        let var_nullable = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: var_id,
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::Nullable,
        );
        let base_list = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(var_ty)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let ro_list = Type::new(
            db.db(),
            TypeKind::Applied {
                base: ro_list_id,
                args: Box::new([TypeArg::Invariant(var_nullable)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let enhanced_list = base_list.with_warning_enhancement(
            db.db(),
            ro_list,
            WarningEnhancementOrigin::JavaAnnotation,
        );
        let mut solved = FxHashMap::default();
        solved.insert(var_id, string_ty);

        let finalized = substitute_solved_infer_vars(db.db(), enhanced_list, &solved);
        assert!(!finalized.has_infer_var(db.db()));
        assert!(finalized.has_enhanced_for_warning(db.db()));
        let expected_base = Type::new(
            db.db(),
            TypeKind::Applied {
                base: list_id,
                args: Box::new([TypeArg::Invariant(string_ty)]),
                outer: None,
            },
            Nullability::Unknown,
        );
        let expected_enhanced = Type::new(
            db.db(),
            TypeKind::Applied {
                base: ro_list_id,
                args: Box::new([TypeArg::Invariant(string_ty.or_null(db.db()))]),
                outer: None,
            },
            Nullability::Unknown,
        );
        assert_eq!(
            finalized.without_warning_enhancement(db.db()),
            expected_base
        );
        assert_eq!(finalized.enhanced_for_warning(db.db()), expected_enhanced);

        // Inference variable present ONLY inside the warning enhancement (not in
        // the base kind) must still be solved rather than escaping finalization.
        let enh_only = expected_base.with_warning_enhancement(
            db.db(),
            ro_list,
            WarningEnhancementOrigin::JavaAnnotation,
        );
        let finalized_enh_only = substitute_solved_infer_vars(db.db(), enh_only, &solved);
        assert!(!finalized_enh_only.has_infer_var(db.db()));
        assert_eq!(
            finalized_enh_only.enhanced_for_warning(db.db()),
            expected_enhanced
        );
    }

    #[test]
    fn builtin_operator_on_warn_nullable_integer_reports_receiver_mismatch_when_only_receiver_check_enabled()
     {
        use std::collections::{BTreeMap, BTreeSet};
        use vlie_diagnostics::DiagnosticKind;
        use vlie_hir::FunctionLoc;
        use vlie_salsa::DiagnosticsConfig;

        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class Number extends Object {}");
        db.add_java("package java.lang; public final class Integer extends Number {}");
        db.add_java(
            "package javax.annotation;\n\
             public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }\n\
             public @interface Nonnull { When when() default When.ALWAYS; }\n",
        );
        db.add_java("package javax.annotation.meta; public @interface TypeQualifierNickname {}");
        db.add_java(
            "package kotlin.annotations.jvm;\n\
             public enum MigrationStatus { STRICT, WARN, IGNORE }\n\
             public @interface UnderMigration { MigrationStatus status(); }\n",
        );
        db.add_java(
            "package a;\n\
             import javax.annotation.*;\n\
             import javax.annotation.meta.*;\n\
             import kotlin.annotations.jvm.*;\n\
             @TypeQualifierNickname\n\
             @Nonnull(when = When.MAYBE)\n\
             @UnderMigration(status = MigrationStatus.WARN)\n\
             public @interface MyNullable {}\n",
        );
        db.add_java(
            "package a;\n\
             public class Box {\n\
                 @MyNullable public static Integer get() { return null; }\n\
             }\n",
        );
        let (kt, _) = db.add_kotlin("import a.Box\nfun f(): Int = Box.get() + 1\n");
        db.seal_workspace();

        // Disable K12013 and K12016 while keeping only K12014 enabled.
        let disabled: BTreeSet<String> = [
            DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
            DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
            DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
        ]
        .into_iter()
        .map(|k| k.code().to_owned())
        .collect();
        let config = DiagnosticsConfig::new(
            db.db(),
            disabled,
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);

        let func = FunctionLoc::of_member(
            db.db(),
            kt.file_id(db.db()),
            vlie_def::ItemLoc::top_level(0),
            0,
        );
        let result = crate::infer_compat::inference_cyclic(db.db(), func);
        assert!(
            result.diagnostics.iter().any(|d| {
                d.kind == DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations
            }),
            "expected K12014 when only K12014 is enabled, got: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn java_source_null_marked_reference_array_enhances_element_type() {
        use vlie_diagnostics::DiagnosticKind;
        use vlie_hir::FunctionLoc;

        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String extends Object {}");
        db.add_kotlin("package kotlin\nclass Array<T>\n");
        db.add_java("package a; public class Box {}");
        db.add_java(
            "package org.jspecify.annotations;\n\
             public @interface NullMarked {}\n",
        );
        db.add_java(
            "package org.jspecify.annotations;\n\
             @java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)\n\
             public @interface Nullable {}\n",
        );
        db.add_java("package androidx.annotation; public @interface Nullable {}");
        db.add_java(
            "package a;\n\
             import org.jspecify.annotations.*;\n\
             @NullMarked\n\
             public class Arrays {\n\
                 public static @Nullable Box[] nullableElements() { return null; }\n\
                 public static @androidx.annotation.Nullable Box[] nullableArray() { return null; }\n\
                 public static Box[] nonNullElements() { return null; }\n\
             }\n",
        );
        let (kt, _) = db.add_kotlin(
            "import a.Arrays\n\
             import a.Box\n\
             fun f() {\n\
                 val a = Arrays.nonNullElements()\n\
                 val b = Arrays.nullableElements()\n\
                 Arrays.nullableArray()\n\
                 val ok: Array<Box> = a\n\
                 val bad: Array<Box> = b\n\
             }\n",
        );
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            kt.file_id(db.db()),
            vlie_def::ItemLoc::top_level(0),
            0,
        );
        let bwsm = vlie_hir::function_body(db.db(), func);
        let result = crate::infer_compat::inference_cyclic(db.db(), func);
        let view = vlie_def::ClassViewKey::of_file(db.db(), kt.file_id(db.db()));
        let array_nullability = |method: &str| {
            let call = bwsm
                .body
                .exprs
                .iter()
                .find_map(|(id, e)| match e {
                    vlie_hir::Expr::Call { method_name, .. } if method_name.as_str() == method => {
                        Some(id)
                    }
                    _ => None,
                })
                .expect("call expression");
            let ty = result.expr_types.get(call).expect("inferred call type");
            let elem = crate::infer_compat::kotlin_view::array_element(db.db(), view, ty).expect("array element");
            (ty.nullability(db.db()), elem.nullability(db.db()))
        };
        assert_eq!(
            array_nullability("nonNullElements"),
            (Nullability::NotNull, Nullability::NotNull)
        );
        assert_eq!(
            array_nullability("nullableElements"),
            (Nullability::NotNull, Nullability::Nullable),
            "a type-use annotation before Box[] qualifies the element"
        );
        assert_eq!(
            array_nullability("nullableArray"),
            (Nullability::Nullable, Nullability::NotNull),
            "a declaration annotation qualifies the returned array"
        );
        let mismatch_count = result
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DiagnosticKind::KTypeMismatch
                        | DiagnosticKind::KNullabilityMismatch
                        | DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations
                )
            })
            .count();
        assert_eq!(
            mismatch_count, 1,
            "nonNullElements() should fit Array<Box> while nullableElements() should fail element nullability, got: {:?}",
            result.diagnostics
        );
    }

    #[test]
    fn non_local_return_inside_sam_constructor_lambda_does_not_emit_mismatch() {
        use vlie_diagnostics::DiagnosticKind;
        use vlie_hir::FunctionLoc;

        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String extends Object {}");
        db.add_kotlin("package kotlin\nclass Array<T>\n");
        db.add_java(
            "package java.util.function;\n\
             @FunctionalInterface\n\
             public interface Supplier<T> { T get(); }\n",
        );
        let (kt, _) = db.add_kotlin(
            "import java.util.function.Supplier\n\
             inline fun runBlock(block: () -> String?): String? = block()\n\
             fun f(cond: Boolean): String? {\n\
                 return runBlock outer@ {\n\
                     val s: Supplier<String> = Supplier {\n\
                         if (cond) return@outer null\n\
                         \"ok\"\n\
                     }\n\
                     s.get()\n\
                 }\n\
             }\n\
             fun g(cond: Boolean): Supplier<String> = Supplier {\n\
                 if (cond) return@Supplier null\n\
                 \"ok\"\n\
             }\n",
        );
        let kt_file = kt.file_id(db.db());
        let comp_id = vlie_salsa::CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let compilation = vlie_salsa::Compilation {
            kotlinc: Some(std::sync::Arc::new(vlie_salsa::KotlincOptions {
                language_version: Some(vlie_core::KotlinVersion::V2_1),
                ..vlie_salsa::KotlincOptions::default()
            })),
            ..vlie_salsa::Compilation::default()
        };
        let input = vlie_salsa::FileCompilations::new(
            db.db(),
            std::collections::BTreeMap::from([(kt_file, comp_id.clone())]),
            std::collections::BTreeMap::from([(comp_id, compilation)]),
        );
        db.db_mut().set_file_compilations(input);
        db.seal_workspace();

        let func = FunctionLoc::of_member(
            db.db(),
            kt.file_id(db.db()),
            vlie_def::ItemLoc::top_level(1),
            0,
        );
        let result = crate::infer_compat::inference_cyclic(db.db(), func);
        assert!(
            !result.diagnostics.iter().any(|d| matches!(
                d.kind,
                DiagnosticKind::KNullabilityMismatch
                    | DiagnosticKind::KTypeMismatchWhenFlexibilityChanges
            )),
            "non-local return@outer null must not trigger K12001/K12017 on inner Supplier<String>, got: {:?}",
            result.diagnostics
        );

        let local_ret = FunctionLoc::of_member(
            db.db(),
            kt.file_id(db.db()),
            vlie_def::ItemLoc::top_level(2),
            0,
        );
        let local_result = crate::infer_compat::inference_cyclic(db.db(), local_ret);
        assert!(
            local_result.diagnostics.iter().any(|d| matches!(
                d.kind,
                DiagnosticKind::KNullabilityMismatch
                    | DiagnosticKind::KTypeMismatchWhenFlexibilityChanges
            )),
            "local return@Supplier null should trigger K12001/K12017, got: {:?}",
            local_result.diagnostics
        );
    }
