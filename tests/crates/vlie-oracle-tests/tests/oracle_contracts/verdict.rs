// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::ffi::OsString;
    use std::fs;
    use vlie_core::Language;
    use vlie_fixtures::{declared_module, split_multi_file_fixture};
    use vlie_oracle::oracle::workspace_root;
    use vlie_oracle::verdict::*;

    #[test]
    fn persistent_javac_worker_isolates_each_compilation() {
        let root = workspace_root().unwrap();
        let pins = vlie_oracle::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let version = java_version(&java).unwrap_or_default();
        if !pins.javac.pins(&version) {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        }
        let scratch = tempfile::tempdir().unwrap();
        let helper = root.join(HELPER);
        let workers = java::Compilers::new(&java, &helper, scratch.path());
        for (index, value) in ["1", "\"text\""].into_iter().enumerate() {
            let dir = scratch.path().join(index.to_string());
            fs::create_dir(&dir).unwrap();
            let source = dir.join("Same.java");
            fs::write(
                &source,
                format!("class Same {{ void f() {{ var value = {value}; }} }}"),
            )
            .unwrap();
            let options = vec![
                "-proc:none".into(),
                "-classpath".into(),
                dir.as_os_str().to_os_string(),
            ];
            let (diagnostics, types) = workers
                .capture(&options, std::slice::from_ref(&source))
                .unwrap();
            assert!(diagnostics.contains("vlie.verdict.parsed\t1"));
            let worker_rows = parse_javac_types(&types).unwrap().rows;
            let separate = capture_javac_types(&java, &helper, &options, &[source]).unwrap();
            assert_eq!(worker_rows, separate);
            assert!(!worker_rows.is_empty());
        }
    }

    #[test]
    fn javac_attribution_retains_written_value_contexts() {
        use vlie_fixtures::inferred_types::{CompilerTypeRow, SemanticShape, TypeRole};

        let root = workspace_root().unwrap();
        let pins = vlie_oracle::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let version = java_version(&java).unwrap_or_default();
        if !pins.javac.pins(&version) {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Annotations.java");
        let text = r#"@interface A { String[] value(); int number() default 0; }
@A("single") class One {}
@A(value={"first", "second"}, number=1) class Two {
    String joined = "left" + "right";
    int target(int x) { return switch(x) { case 0 -> 2; default -> { yield 3; } }; }
    void standalone(int x) { var n = switch(x) { case 0 -> 4; default -> 5; }; }
    String conditional(boolean b) { return b ? "yes" : "no"; }
    int contexts(boolean check, int index, int[] values) {
        if (check) throw new IllegalStateException();
        int[] array = new int[index];
        return values[index];
    }
}
"#;
        fs::write(&source, text).unwrap();
        let rows =
            capture_javac_types(&java, &root.join(HELPER), &["-proc:none".into()], &[source])
                .unwrap();
        let at = |row: &CompilerTypeRow, written: &str| &text[row.start..row.end] == written;
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && at(row, "\"single\"")
            && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String")));
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && at(row, "{\"first\", \"second\"}")
            && matches!(&row.ty.shape, SemanticShape::Array { .. })));
        assert!(!rows.iter().any(|row| row.role == TypeRole::Expression
            && text[row.start..row.end].starts_with("value=")));
        assert!(!rows.iter().any(|row| row.role == TypeRole::Expected
            && matches!(&row.ty.shape, SemanticShape::Function { .. })));
        for written in ["\"left\"", "\"right\"", "\"left\" + \"right\""] {
            assert!(
                rows.iter()
                    .any(|row| row.role == TypeRole::Expression && at(row, written))
            );
        }
        for written in ["2", "3"] {
            assert!(rows.iter().any(|row| row.role == TypeRole::Expected
                && at(row, written)
                && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "int")));
        }
        assert!(
            !rows
                .iter()
                .any(|row| row.role == TypeRole::Expected && (at(row, "4") || at(row, "5")))
        );
        for written in ["\"yes\"", "\"no\""] {
            assert!(rows.iter().any(|row| row.role == TypeRole::Expected && at(row, written)
                && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.String")));
        }
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && at(row, "(check)")
            && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "boolean")));
        assert_eq!(
            rows.iter()
                .filter(|row| row.role == TypeRole::Expected
                    && at(row, "index")
                    && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "int"))
                .count(),
            2
        );
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected && at(row, "new IllegalStateException()")
            && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "java.lang.Throwable")));
    }

    #[test]
    fn module_names_and_directive_operands_are_never_value_expressions() {
        let root = workspace_root().unwrap();
        let pins = vlie_oracle::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let version = java_version(&java).unwrap_or_default();
        if !pins.javac.pins(&version) {
            assert!(std::env::var_os("CI").is_none(), "CI requires pinned javac");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("module-info.java");
        let text = "module m { requires missing.module; exports missing.pack; \
            opens other.pack to unknown.module; uses missing.Service; \
            provides missing.Service with missing.Provider; }";
        fs::write(&source, text).unwrap();
        let rows = capture_javac_types(
            &java,
            &root.join(HELPER),
            &["-proc:none".into()],
            std::slice::from_ref(&source),
        )
        .unwrap();
        assert!(
            rows.is_empty(),
            "the rejected module has no value expressions: {rows:?}"
        );

        // A module annotation may have its own written value expressions.
        let text = "@SuppressWarnings(\"module\") module m { }";
        fs::write(&source, text).unwrap();
        let rows =
            capture_javac_types(&java, &root.join(HELPER), &["-proc:none".into()], &[source])
                .unwrap();
        assert!(
            rows.iter()
                .any(|row| &text[row.start..row.end] == "\"module\"")
        );
    }

    #[test]
    fn attributed_javac_types_include_generic_calls_and_rejected_sources() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeRole};

        let root = workspace_root().unwrap();
        let pins = vlie_oracle::jdk::pins(&root).unwrap();
        let java = find_java(None).unwrap();
        let Ok(version) = java_version(&java) else {
            assert!(
                std::env::var_os("CI").is_none(),
                "CI requires the pinned javac"
            );
            return;
        };
        if !pins.javac.pins(&version) {
            assert!(
                std::env::var_os("CI").is_none(),
                "CI requires pinned javac, found {version}"
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Attributed.java");
        let content = "class Attributed { static <T> T id(T t) { return t; } \
            void test() { var x = id(\"text\"); int i = x.length(); missing(); } }";
        fs::write(&source, content).unwrap();
        let options: Vec<OsString> = ["-proc:none", "--release", "17"]
            .into_iter()
            .map(OsString::from)
            .collect();
        let rows = capture_javac_types(&java, &root.join(HELPER), &options, &[source]).unwrap();
        let at_call = content.find("id(\"text\")").unwrap();
        let has_string = |shape: &SemanticShape| {
            matches!(shape,
            SemanticShape::Nominal { name, .. } if name == "java.lang.String")
        };
        assert!(
            rows.iter()
                .any(|row| row.role == TypeRole::Declaration && has_string(&row.ty.shape))
        );
        assert!(rows.iter().any(|row| row.role == TypeRole::Signature && row.start == at_call
            && matches!(&row.ty.shape, SemanticShape::Function { result, .. } if has_string(&result.shape))));
        assert!(rows.iter().any(|row| row.role == TypeRole::TypeArguments && row.start == at_call
            && matches!(&row.ty.shape, SemanticShape::Tuple { types } if types.len() == 1 && has_string(&types[0].shape))));
        assert!(rows.iter().any(|row| row.role == TypeRole::Expression
            && row.start == content.find("x.length()").unwrap()
            && matches!(&row.ty.shape, SemanticShape::Primitive { name } if name == "int")));
    }

    #[test]
    fn at_positions_move_down_with_the_code() {
        assert_eq!(
            shift_at("//! at: J00019@3:5, J01001@7:1\n", 1),
            "//! at: J00019@4:5 J01001@8:1\n"
        );
        assert_eq!(shift_at("//! expect: none\n", 1), "//! expect: none\n");
        assert_eq!(shift_at("//! at: J00019@3:5\n", 0), "//! at: J00019@3:5\n");
    }

    /// Every spelling the hash covers reaches javac.
    #[test]
    fn a_spaced_header_line_selects_the_same_javac_inputs() {
        let lines = [
            ("release", "17"),
            ("source", "8"),
            ("preview", "true"),
            ("xlint", "unchecked, rawtypes"),
            (
                "options",
                "-Werror -XXLanguage:+ForbidParenthesizedLhsInAssignments -Wextra",
            ),
            ("language-version", "2.2"),
            ("api-version", "2.0"),
            ("kotlin-compiler", "2.4.20"),
            ("processors", "lombok"),
            ("module-options", ":app -nowarn"),
            ("kotlin-module-name", "core-lib"),
            ("module-source-path", "none"),
            ("class-output", "none"),
        ];
        let read = |spell: fn(&str, &str) -> String| {
            let header: Vec<String> = lines.iter().map(|(k, v)| spell(k, v)).collect();
            CompilerInputs::read(&header).unwrap()
        };
        let expected = CompilerInputs {
            release: Some(17),
            source: Some(8),
            preview: true,
            xlint: vec!["unchecked".into(), "rawtypes".into()],
            options: vec!["-Werror".into()],
            processors: vec!["lombok".into()],
            module_options: vec![(":app".into(), vec!["-nowarn".into()])],
            kotlin_module_name: Some("core-lib".into()),
            kotlin_args: vec![
                "-XXLanguage:+ForbidParenthesizedLhsInAssignments".into(),
                "-Wextra".into(),
            ],
            language_version: Some("2.2".into()),
            api_version: Some("2.0".into()),
            kotlin_compiler: Some("2.4.20".into()),
            no_module_source_path: true,
            no_class_output: true,
        };
        assert_eq!(read(|k, v| format!("//! {k}: {v}\n")), expected);
        assert_eq!(read(|k, v| format!("//!{k}:{v}\n")), expected);
        assert_eq!(read(|k, v| format!("//!  {k} :  {v}\n")), expected);
    }

    /// The gold harness refuses each of these headers, so a verdict recorded
    /// with a default in place of one would judge another program.
    #[test]
    fn a_line_the_gold_harness_refuses_selects_no_compiler_inputs() {
        for lines in [
            &["//! release: 1.8"][..],
            &["//! release:"],
            &["//! source: eight"],
            &["//! preview: false"],
            &["//! release: 17", "//! release: 21"],
            &["//! preview: true", "//! preview: true"],
            &["//! class-output: out"],
            &["//! class-output: none", "//! class-output: none"],
            &["//! module-source-path: src"],
            &[
                "//! module-source-path: none",
                "//! module-source-path: none",
            ],
        ] {
            let header: Vec<String> = lines.iter().map(|l| format!("{l}\n")).collect();
            assert!(CompilerInputs::read(&header).is_err(), "{lines:?}");
        }
    }

    #[test]
    fn a_build_module_declares_the_module_its_descriptor_names() {
        let files = split_multi_file_fixture(
            "// ===== file: m/module-info.java =====\n\
             // MODULE: :main ->\n\
             open module a.b{ exports p; }\n\
             // ===== file: m/p/A.java =====\n\
             // MODULE: :main ->\n\
             package p;\n\
             // ===== file: t/p/T.java =====\n\
             // MODULE: :test -> :main\n\
             package p;\n",
            Language::Java,
        );
        assert_eq!(declared_module(&files, ":main"), Some("a.b"));
        assert_eq!(declared_module(&files, ":test"), None);
    }
}
