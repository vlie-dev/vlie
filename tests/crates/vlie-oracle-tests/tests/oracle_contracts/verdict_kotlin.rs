// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_fixtures::split_multi_file_fixture;

    use vlie_oracle::verdict::kotlin::*;
    use std::fs;
    use std::path::Path;
    use vlie_core::Language;
    use vlie_fixtures::inferred_types::CompilerTypeRow;

    #[test]
    fn missing_package_part_index_is_materialized_from_embedded_metadata() {
        let root = vlie_oracle::oracle::workspace_root().unwrap();
        let pins = vlie_oracle::jdk::pins(&root).unwrap();
        let java = vlie_oracle::verdict::find_java(None).unwrap();
        let helper = root.join(HELPER);
        let scratch = tempfile::tempdir().unwrap();
        let compilers = Compilers::new(&java, &helper, scratch.path());
        let version = &pins.kotlinc.version;
        let sources = [
            ("Single.kt", "package embedded\nfun answer() = \"text\"\n"),
            (
                "First.kt",
                "@file:JvmName(\"Api\")\n@file:JvmMultifileClass\npackage embedded\nfun one() = 1\n",
            ),
            (
                "Second.kt",
                "@file:JvmName(\"Api\")\n@file:JvmMultifileClass\npackage embedded\nfun two() = 2\n",
            ),
        ];
        let classes = scratch.path().join("classes");
        let mut args = vec!["-d".into(), classes.to_string_lossy().into_owned()];
        for (name, source) in sources {
            let path = scratch.path().join(name);
            fs::write(&path, source).unwrap();
            args.push(path.to_string_lossy().into_owned());
        }
        assert!(compilers.compile(version, &args).unwrap().succeeded);
        let metadata = classes.join("META-INF");
        for entry in fs::read_dir(&metadata).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "kotlin_module") {
                fs::remove_file(path).unwrap();
            }
        }
        let single = classes.join("embedded/SingleKt.class");
        let original = fs::read(&single).unwrap();
        let consumer = scratch.path().join("Consumer.kt");
        fs::write(
            &consumer,
            "import embedded.answer\nimport embedded.one\nimport embedded.two\nfun use() = answer().length + one() + two()\n",
        )
        .unwrap();
        let args = vec![
            "-d".into(),
            scratch.path().join("out").to_string_lossy().into_owned(),
            "-classpath".into(),
            classes.to_string_lossy().into_owned(),
            consumer.to_string_lossy().into_owned(),
        ];
        assert!(!compilers.compile(version, &args).unwrap().succeeded);
        compilers
            .materialize_package_parts(version, &classes)
            .unwrap();
        assert_eq!(fs::read(single).unwrap(), original);
        let output = compilers.compile(version, &args).unwrap();
        assert!(output.succeeded, "{}", output.text);
    }

    #[test]
    fn compiler_crash_preserves_partial_capture_and_retires_worker() {
        let root = vlie_oracle::oracle::workspace_root().unwrap();
        let pins = vlie_oracle::jdk::pins(&root).unwrap();
        let java = vlie_oracle::verdict::find_java(None).unwrap();
        let helper = root.join(HELPER);
        let scratch = tempfile::tempdir().unwrap();
        let compilers = Compilers::new(&java, &helper, scratch.path());
        let version = &pins.kotlinc.version;
        let malformed = scratch.path().join("Broken.kt");
        fs::write(&malformed, "fun f() { when (val y: Any) { else -> 1 } }\n").unwrap();
        let args = vec![
            "-d".into(),
            scratch
                .path()
                .join("broken-out")
                .to_string_lossy()
                .into_owned(),
            malformed.to_string_lossy().into_owned(),
        ];
        let rejected = compilers.compile_with_types(version, &args).unwrap();
        assert!(!rejected.succeeded);
        if version == "2.5.0" {
            assert!(
                rejected
                    .capture_note
                    .as_deref()
                    .is_some_and(|note| note.contains("FirJavaWhenExhaustivenessWarningChecker"))
            );
            assert_eq!(compilers.idle_workers(version), 0);
        }
        let healthy = scratch.path().join("Healthy.kt");
        fs::write(&healthy, "fun f() = 1\n").unwrap();
        let args = vec![
            "-d".into(),
            scratch
                .path()
                .join("healthy-out")
                .to_string_lossy()
                .into_owned(),
            healthy.to_string_lossy().into_owned(),
        ];
        let accepted = compilers.compile_with_types(version, &args).unwrap();
        assert!(accepted.succeeded && accepted.capture_note.is_none());
        assert!(!accepted.types.is_empty());
    }

    #[test]
    fn fir_type_plugin_reads_attributed_rejected_file() {
        use vlie_fixtures::inferred_types::{SemanticShape, TypeNullability, TypeRole};

        let root = vlie_oracle::oracle::workspace_root().expect("workspace root");
        let pins = vlie_oracle::jdk::pins(&root).expect("reference pins");
        let java = vlie_oracle::verdict::find_java(None).expect("reference java");
        let helper = root.join(HELPER);
        let scratch = tempfile::tempdir().expect("compiler probe directory");
        let compilers = Compilers::new(&java, &helper, scratch.path());
        let source = r#"fun <T> id(t: T): T = t
fun example(x: Any?): String {
    println("😀")
    val a = id("text")
    if (x is String) return id(x).substring(1)
    return a
}
val getterText: String get() = "getter"
fun runBlock(block: () -> Unit) {}
fun commentRange() { runBlock { println("body") // trailing comment
} }
fun assignments() { var value: String = "initial"; value = "rhs" }
fun rejected() { val mismatch: Int = "text" }
"#;
        let input = scratch.path().join("Types.kt");
        fs::write(&input, source).expect("write source");
        let version = &pins.kotlinc.version;
        let home = compilers.home(version).expect("reference kotlinc");
        let plugin = type_plugin(&java, &home, &helper, &scratch.path().join("plugin"))
            .expect("compile reference FIR plugin");
        let records = scratch.path().join("records");
        fs::write(&records, []).expect("prepare records");
        let mut args = vec![
            "-d".to_string(),
            scratch.path().join("out").to_string_lossy().into_owned(),
            input.to_string_lossy().into_owned(),
        ];
        args.extend(type_args(&plugin, &records));
        let output = compilers
            .compile(version, &args)
            .expect("compile rejected source");
        assert!(
            !output.succeeded,
            "the fixture deliberately has a type mismatch"
        );
        let rows = read_type_rows(&records).expect("read attributed types");
        let offset = |byte: usize| source[..byte].encode_utf16().count();
        let string = |row: &CompilerTypeRow| {
            matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.String")
                && row.ty.nullability == TypeNullability::NotNull
        };
        let id_call = source.find("id(\"text\")").expect("generic call");
        let local = source.find("val a").expect("inferred local") + 4;
        let getter = source.find("\"getter\"").expect("property getter result");
        let rhs = source.find("\"rhs\"").expect("assignment right-hand side");
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expected
                && row.start == offset(rhs)
                && row.end == offset(rhs + "\"rhs\"".len())
                && string(row)),
            "assignment inherits expected type from attributed left-hand side"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expected
                && row.start == offset(getter)
                && row.end == offset(getter + "\"getter\"".len())
                && string(row)),
            "getter inherits its property's expected type"
        );
        let body = source.find("println(\"body\")").expect("lambda body");
        let body_end = body + "println(\"body\")".len();
        assert!(rows.iter().any(|row| row.role == TypeRole::Expression
            && row.start == offset(body)
            && row.end == offset(body_end)));
        assert!(
            !rows.iter().any(|row| row.role == TypeRole::Expression
                && row.start == offset(body)
                && row.end > offset(body_end)),
            "a lambda body range excludes its trailing comment"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Declaration
                && row.start == offset(local)
                && row.end == offset(local + 1)
                && string(row)),
            "inferred declaration: {rows:?}"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expression
                && row.start == offset(id_call)
                && string(row)),
            "generic call return"
        );
        assert!(
            rows.iter().any(|row| row.role == TypeRole::TypeArguments
                && row.start == offset(id_call)
                && matches!(&row.ty.shape, SemanticShape::Tuple { types } if types.len() == 1)),
            "inferred type arguments"
        );
        assert!(rows.iter().any(|row| row.role == TypeRole::Signature
            && row.start == offset(id_call) && matches!(&row.ty.shape, SemanticShape::Function { result, .. }
                if matches!(&result.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.String"))), "substituted signature");
        let smart = source.find("id(x)").expect("smart cast use") + 3;
        assert!(
            rows.iter().any(|row| row.role == TypeRole::Expression
                && row.start == offset(smart)
                && row.end == offset(smart + 1)
                && string(row)),
            "post-smart-cast expression"
        );
        let mismatch = source.rfind("\"text\"").expect("mismatched expression");
        assert!(rows.iter().any(|row| row.role == TypeRole::Expected
            && row.start == offset(mismatch) && matches!(&row.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.Int")), "expected type on rejected expression");
    }

    fn units_of(source: &str) -> Vec<Unit> {
        units(&split_multi_file_fixture(source, Language::Kotlin)).unwrap()
    }

    #[test]
    fn a_dependency_compiles_before_the_module_that_reads_it() {
        let units = units_of(
            "// ===== file: app/A.kt =====\n// MODULE: app -> lib\nclass A\n\
             // ===== file: lib/B.kt =====\n// MODULE: lib ->\nclass B\n\
             // ===== file: test/T.kt =====\n// MODULE: test -> friend:app\nclass T\n",
        );
        let order: Vec<&str> = units.iter().map(|u| u.out.as_str()).collect();
        assert_eq!(order, ["module_lib", "module_app", "module_test"]);
        assert_eq!(units[1].deps, ["module_lib"]);
        assert_eq!(units[2].friends, ["module_app"]);
        assert!(units.iter().all(|u| u.fragments.is_empty()));
    }

    #[test]
    fn comments_before_the_first_marker_leave_the_module_graph_whole() {
        let units = units_of(
            "// A header comment.\n\
             // ===== file: app/A.kt =====\n// MODULE: app -> lib\nclass A\n\
             // ===== file: lib/B.kt =====\n// MODULE: lib\nclass B\n",
        );
        let order: Vec<&str> = units.iter().map(|u| u.out.as_str()).collect();
        assert_eq!(order, ["module_lib", "module_app"]);
    }

    #[test]
    fn modules_without_edges_compile_apart() {
        let units = units_of(
            "// ===== file: A.kt =====\n// MODULE: :a\nclass A\n\
             // ===== file: B.kt =====\n// MODULE: :b\nclass A\n",
        );
        assert_eq!(units.len(), 2);
        assert!(units.iter().all(|u| u.deps.is_empty()));
    }

    #[test]
    fn the_files_of_one_module_compile_together() {
        let files = split_multi_file_fixture(
            "// ===== file: A.kt =====\n// MODULE: a ->\nclass A\n\
             // ===== file: B.kt =====\n// MODULE: a\nclass B\n",
            Language::Kotlin,
        );
        assert_eq!(units(&files), None);
    }

    #[test]
    fn a_module_declaration_names_its_source_root() {
        assert_eq!(java_source_root("/src/module-info.java"), "/src");
        assert_eq!(java_source_root("/src/a/A.java"), "/src/a/A.java");
    }

    #[test]
    fn an_option_of_a_bundled_plugin_loads_it() {
        let home = Path::new("kotlinc");
        let args = [
            "-P".to_string(),
            "plugin:org.jetbrains.kotlin.assignment:annotation=a.Marker".to_string(),
        ];
        assert_eq!(
            plugin_args(home, &args),
            ["-Xplugin=kotlinc/lib/assignment-compiler-plugin.jar"]
        );
        let joined = "-P=plugin:org.jetbrains.kotlin.samWithReceiver:annotation=a.Marker";
        assert_eq!(
            plugin_args(home, &[joined.to_string()]),
            ["-Xplugin=kotlinc/lib/sam-with-receiver-compiler-plugin.jar"]
        );
        assert!(plugin_args(home, &["-nowarn".to_string()]).is_empty());
    }

    #[test]
    fn modules_a_refines_edge_joins_are_fragments_of_one_compilation() {
        let units = units_of(
            "// ===== file: c/C.kt =====\n// MODULE: common ->\nexpect class C\n\
             // ===== file: j/J.kt =====\n// MODULE: jvm -> refines:common\nactual class C\n",
        );
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].files, [0, 1]);
        let refines: Vec<_> = units[0]
            .fragments
            .iter()
            .map(|f| (f.name.as_str(), f.refines.len()))
            .collect();
        assert_eq!(refines, [("common", 0), ("jvm", 1)]);
    }
}
