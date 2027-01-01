// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_fixtures::parse_kotlin_testdata;

    use vlie_oracle::oracle::test_dependencies::*;
    use std::path::{Path, PathBuf};
    use vlie_oracle::oracle::KotlinStdlib;
    use vlie_sync_dispatch::sync::DependencyConfig;

    fn needs(raw: &str) -> bool {
        needs_annotations(&parse_kotlin_testdata(raw, "t.kt"))
    }

    #[test]
    fn an_import_or_a_qualified_name_needs_the_jar() {
        assert!(needs(
            "// FILE: J.java\nimport org.jetbrains.annotations.NotNull;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "// FILE: J.java\nimport org.jetbrains.annotations.*;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "// FILE: J.java\nclass J { void f(@org.jetbrains.annotations.Nullable String s) {} }\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "import org.jetbrains.annotations.NotNull\nfun f() {}\n"
        ));
    }

    #[test]
    fn a_mention_in_a_comment_or_a_string_needs_nothing() {
        assert!(!needs(
            "// uses org.jetbrains.annotations.NotNull\n/* org.jetbrains.annotations.Nullable */\nfun f() = \"org.jetbrains.annotations.NotNull\"\n"
        ));
        assert!(!needs(
            "val raw = \"\"\"\nimport org.jetbrains.annotations.NotNull\n\"\"\"\nval c = 'x'\n"
        ));
        assert!(!needs("fun f() = \"a \\\" org.jetbrains.annotations.X\"\n"));
        assert!(!needs(
            "class Xorg { val o = notorg.jetbrains.annotations.X }\n"
        ));
    }

    #[test]
    fn a_bundle_declaring_the_package_brings_its_own_definitions() {
        assert!(!needs(
            "// FILE: org/jetbrains/annotations/NotNull.java\npackage org.jetbrains.annotations;\npublic @interface NotNull {}\n// FILE: J.java\nimport org.jetbrains.annotations.NotNull;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
        assert!(needs(
            "// FILE: a/J.java\npackage org.jetbrains.annotations.extra;\nimport org.jetbrains.annotations.NotNull;\nclass J {}\n// FILE: k.kt\nfun f() {}\n"
        ));
    }

    #[test]
    fn the_jar_joins_the_classpaths_only_when_given() {
        let stdlib = KotlinStdlib {
            kotlinc: PathBuf::from("kotlinc"),
            jar: PathBuf::from("kotlin-stdlib.jar"),
            version: "2.4.20".to_string(),
            annotations: None,
        };
        let jar = Path::new("annotations-13.0.jar");
        let ids = |deps: Vec<DependencyConfig>| deps.into_iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(
            ids(test_dependencies(&stdlib, None)),
            ["org.jetbrains.kotlin:kotlin-stdlib:2.4.20"]
        );
        assert_eq!(
            ids(test_dependencies(&stdlib, Some(jar))),
            [
                "org.jetbrains.kotlin:kotlin-stdlib:2.4.20",
                "org.jetbrains:annotations:13.0"
            ]
        );
        let output = PathBuf::from("classes/m0");
        assert_eq!(
            kotlinc_classpath(Some(jar), std::slice::from_ref(&output)),
            [jar.to_path_buf(), output]
        );
        assert!(kotlinc_classpath(None, &[]).is_empty());
    }
}
