// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use vlie_core::Language;
    use vlie_fixtures::{
        build_modules, carries_javac_verdict, declared_module, split_multi_file_fixture,
    };

    /// An explicitly configured Kotlin compilation supplies javac's class path.
    #[test]
    fn mixed_fixtures_need_a_kotlin_module_name_for_a_javac_verdict() {
        let java = "// ===== file: A.java =====\nclass A {}\n";
        let mixed =
            "// ===== file: k/K.kt =====\nclass K\n// ===== file: A.java =====\nclass A {}\n";
        assert!(carries_javac_verdict(
            &split_multi_file_fixture(java, Language::Java),
            false
        ));
        assert!(!carries_javac_verdict(
            &split_multi_file_fixture(mixed, Language::Java),
            false
        ));
        assert!(carries_javac_verdict(
            &split_multi_file_fixture(mixed, Language::Java),
            true
        ));
        assert!(!carries_javac_verdict(
            &split_multi_file_fixture("class K", Language::Kotlin),
            false
        ));
    }

    #[test]
    fn a_comment_names_no_module() {
        let source = "// ===== file: module-info.java =====\n// MODULE: :app\n\
                      // a module line\n/** The module of\n * many. */\n\
                      open /* module b */ module a.b { }\n";
        let files = split_multi_file_fixture(source, Language::Java);
        assert_eq!(declared_module(&files, ":app"), Some("a.b"));
        let source = "// ===== file: module-info.java =====\n// MODULE: :app\n/* module c";
        let files = split_multi_file_fixture(source, Language::Java);
        assert_eq!(declared_module(&files, ":app"), None);
    }

    #[test]
    fn split_single_file_no_markers() {
        let files = split_multi_file_fixture("class Foo {}", Language::Java);
        assert_eq!(files.len(), 1);
        assert!(files[0].name.is_none());
        assert_eq!(files[0].language, Language::Java);
        assert_eq!(files[0].content, "class Foo {}");
    }

    #[test]
    fn split_multi_file_same_language() {
        let src =
            "// ===== file: A.java =====\nclass A {}\n// ===== file: B.java =====\nclass B {}\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].name.as_deref(), Some("A.java"));
        assert_eq!(files[0].language, Language::Java);
        assert_eq!(files[1].name.as_deref(), Some("B.java"));
    }

    #[test]
    fn split_multi_file_mixed_language() {
        let src = "// ===== file: Animal.java =====\nclass Animal {}\n// ===== file: Dog.kt =====\nclass Dog\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].language, Language::Java);
        assert_eq!(files[1].language, Language::Kotlin);
    }

    /// A `.kts` file is a Kotlin script, which resolves its own top-level
    /// declarations unlike a `.kt` file, so a fixture's script is analyzed
    /// as one.
    #[test]
    fn split_reads_a_kts_file_as_a_kotlin_script() {
        let src =
            "// ===== file: A.kt =====\nclass A\n// ===== file: build.kts =====\nval a = A()\n";
        let files = split_multi_file_fixture(src, Language::Kotlin);
        assert_eq!(files[0].language, Language::Kotlin);
        assert_eq!(files[1].language, Language::KotlinScript);
    }

    #[test]
    fn a_script_marker_overrides_the_fixture_language() {
        let src = "// ===== file: retry.kts =====\nval retries = 3\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files[0].language, Language::KotlinScript);
        assert!(!files[0].is_project_file());
        assert!(!carries_javac_verdict(&files, false));
    }

    #[test]
    fn split_reads_a_module_tag_after_the_file_marker() {
        let src = "// ===== file: A.kt =====\n// MODULE: lib\nclass A\n// ===== file: B.kt =====\nclass B\n";
        let files = split_multi_file_fixture(src, Language::Kotlin);
        assert_eq!(files[0].module_id.as_deref(), Some("lib"));
        assert_eq!(files[0].content, "class A\n");
        assert_eq!(files[0].first_line, 2);
        assert_eq!(files[1].module_id, None);
    }

    #[test]
    fn a_header_before_the_first_marker_is_no_file() {
        let src = "//! expect: none\n// ===== file: A.java =====\nclass A {}\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name.as_deref(), Some("A.java"));
        assert_eq!(files[0].first_line, 2);
    }

    #[test]
    #[should_panic(expected = "malformed `// MODULE` marker")]
    fn split_rejects_a_malformed_module_tag() {
        split_multi_file_fixture(
            "// ===== file: A.kt =====\n// MODULE lib\nclass A\n",
            Language::Kotlin,
        );
    }

    /// The analyzed text is the text the compiler gets, so a line ending
    /// after a marker is the one the fixture has.
    #[test]
    fn a_marked_file_keeps_its_line_endings() {
        let source = "//! expect: none\r\n// ===== file: A.java =====\r\n\
                      // MODULE: :a -> :b\r\nclass A {\r\n}\n\
                      // ===== file: B.java =====\nclass B {}\n\r\n";
        let files = split_multi_file_fixture(source, Language::Java);
        let read: Vec<(Option<&str>, &str, usize)> = files
            .iter()
            .map(|file| (file.name.as_deref(), file.content.as_str(), file.first_line))
            .collect();
        assert_eq!(
            read,
            [
                (Some("A.java"), "class A {\r\n}\n", 3),
                (Some("B.java"), "class B {}\n\r\n", 6),
            ]
        );
        assert_eq!(files[0].module_id.as_deref(), Some(":a"));
        assert_eq!(files[0].module_deps, Some(vec![":b".to_owned()]));
    }

    #[test]
    fn hexadecimal_bytes_have_no_sign() {
        let bytes = |text| {
            let source = format!("// ===== file: classpath/lib.jar =====\n{text}");
            split_multi_file_fixture(&source, Language::Java)[0]
                .prebuilt_jar()
                .unwrap()
                .1
        };
        assert_eq!(bytes("0a F5\n"), Some(vec![0x0a, 0xf5]));
        for text in ["+5", "0a+5", "-5", "0", "0g"] {
            assert_eq!(bytes(text), None, "{text:?}");
        }
    }

    /// A `classpath/<name>.jar` file is a JAR of its own bytes, never a
    /// project file or a JAR compiled from sources.
    #[test]
    fn a_prebuilt_jar_is_read_from_its_hexadecimal_bytes() {
        let src = "// ===== file: classpath/lib.jar =====\n50 4b\n0506\n\
                   // ===== file: classpath/bad.jar =====\nzz\n\
                   // ===== file: classpath/lib/p/A.java =====\nclass A {}\n";
        let files = split_multi_file_fixture(src, Language::Java);
        assert_eq!(
            files[0].prebuilt_jar(),
            Some(("lib.jar", Some(vec![0x50, 0x4b, 0x05, 0x06])))
        );
        assert!(!files[0].is_project_file());
        assert_eq!(files[0].class_path_jar(), None);
        assert_eq!(files[1].prebuilt_jar(), Some(("bad.jar", None)));
        assert_eq!(files[2].prebuilt_jar(), None);
    }

    #[test]
    fn split_unknown_extension_uses_default() {
        let src = "// ===== file: data.txt =====\nhello\n";
        let files = split_multi_file_fixture(src, Language::Kotlin);
        assert_eq!(files[0].language, Language::Kotlin);
    }

    #[test]
    fn a_comment_declares_no_module() {
        let files = split_multi_file_fixture(
            "// The test root repeats the module name of the main one.\n\
             // ===== file: a/module-info.java =====\n// MODULE: :main ->\n\
             module a.b { exports p; } // the module every test reads\n",
            Language::Java,
        );
        assert_eq!(declared_module(&files, ":main"), Some("a.b"));
        assert_eq!(declared_module(&files, ":test"), None);
    }

    /// A fixture compiles one build module at a time only when every file
    /// names its module and its dependencies and an order exists.
    #[test]
    fn build_modules_come_in_dependency_order_or_not_at_all() {
        let order = |source: &str| {
            let files = split_multi_file_fixture(source, Language::Java);
            build_modules(&files).map(|order| {
                order
                    .into_iter()
                    .map(|(module, _)| module.to_string())
                    .collect::<Vec<_>>()
            })
        };
        let b = "// ===== file: B.java =====\n// MODULE: :b -> :a\nclass B {}\n";
        let a = "// ===== file: A.java =====\n// MODULE: :a ->\nclass A {}\n";
        assert_eq!(
            order(&format!("{b}{a}")),
            Some(vec![":a".to_string(), ":b".to_string()])
        );
        for (case, other) in [
            ("a dependency no file is of", ""),
            (
                "a file of no module",
                "// ===== file: A.java =====\nclass A {}\n",
            ),
            (
                "unstated dependencies",
                "// ===== file: A.java =====\n// MODULE: :a\nclass A {}\n",
            ),
            (
                "a cycle",
                "// ===== file: A.java =====\n// MODULE: :a -> :b\nclass A {}\n",
            ),
        ] {
            assert_eq!(order(&format!("{b}{other}")), None, "{case}");
        }
    }
}
