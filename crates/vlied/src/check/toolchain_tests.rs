// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use vlie_common::DiagnosticKind;

use super::*;

/// version's stub for another.
pub(crate) fn gate_class(major: u16) -> Vec<u8> {
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
    bytes.extend_from_slice(&major.to_be_bytes());
    bytes.extend_from_slice(&6u16.to_be_bytes());
    let padding = "v".repeat(usize::from(major));
    for (tag, value) in [
        (7u8, None),
        (1, Some("com/example/Gate")),
        (7, None),
        (1, Some("java/lang/Object")),
        (1, Some(padding.as_str())),
    ] {
        bytes.push(tag);
        match value {
            Some(text) => {
                bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
                bytes.extend_from_slice(text.as_bytes());
            }
            None => {
                let index: u16 = if bytes.len() < 20 { 2 } else { 4 };
                bytes.extend_from_slice(&index.to_be_bytes());
            }
        }
    }
    // public super, this #1, super #3, no interfaces, fields, methods
    // or attributes.
    for word in [0x0021u16, 1, 3, 0, 0, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}

pub(crate) fn gate_project(major: u16, toolchain: u16) -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("src/main/java/app")).unwrap();
    std::fs::write(
        tmp.path().join("src/main/java/app/Use.java"),
        "package app;\nimport com.example.Gate;\nclass Use { Gate gate; }\n",
    )
    .unwrap();
    let classes = tmp.path().join("deps/classes");
    std::fs::create_dir_all(classes.join("com/example")).unwrap();
    std::fs::write(classes.join("com/example/Gate.class"), gate_class(major)).unwrap();
    // A JDK home its build names, whose image Vlie needn't read: the
    // version its javac reads is the version of the JDK.
    let home = tmp.path().join(format!("jdk-{toolchain}"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(
        home.join("release"),
        format!("JAVA_VERSION=\"{toolchain}\"\n"),
    )
    .unwrap();
    let model = format!(
        r#"{{
  "version": 2,
  "build_system": "maven",
  "modules": [{{
"id": ":app",
"source_roots": [{{"path": "src/main/java", "kind": "source", "language": "java"}}],
"dependencies": [{{
  "id": "gate", "group": "g", "artifact": "gate", "version": "1",
  "path": "{}", "scope": "compile"
}}],
"compilations": [
  {{"name": "main", "source_roots": ["src/main/java"], "scopes": ["compile"],
    "java_source": 17, "java_home": "{}"}}
]
  }}]
}}"#,
        classes.display(),
        home.display()
    );
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();
    tmp
}

/// The unreadable-class diagnostics `vlie check` gives for a source that
/// imports a class of major version `major`, in a compilation its build
/// compiles with the toolchain JDK of feature version `toolchain`.
fn gate_unreadable_on_toolchain(major: u16, toolchain: u16) -> Vec<String> {
    let tmp = gate_project(major, toolchain);
    let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
    outcome
        .diagnostics
        .iter()
        .filter(|d| d.path.ends_with("Use.java"))
        .filter(|d| {
            matches!(
                d.diagnostic.kind,
                DiagnosticKind::ClassFileUnreadable | DiagnosticKind::UnresolvedImport
            )
        })
        .map(|d| d.diagnostic.code().to_string())
        .collect()
}

/// REQ-6916, REQ-6917, REQ-6956: the legacy builds of the Java corpus
/// compile on the JDK their build runs, which accepts their source and
/// target, so they report neither J33013 nor J33014; the same module
/// pinned to JDK 25 reports what javac 25 rejects on its own build file.
/// Reduced from joda-time's `pom.xml` (source and target 1.5),
/// cglib's `cglib/pom.xml` (1.6), reactive-streams-jvm's
/// `api/build.gradle` (`sourceCompatibility = 1.6` on Gradle 6.0.1, whose
/// unforked compile runs on Gradle's JDK 8), and a Maven test-only module
/// whose `test` compilation alone states level 7.
#[test]
fn corpus_legacy_builds_check_levels_against_their_own_compiler() {
    let jdks = tempfile::tempdir().unwrap();
    for (jdk, version) in [("8", "1.8.0_292"), ("25", "25.0.5")] {
        let home = jdks.path().join(jdk);
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join("release"), format!("JAVA_VERSION=\"{version}\"")).unwrap();
    }
    let jdk = |version: &str| jdks.path().join(version);
    let legacy = |level: u8| {
        serde_json::json!({"java_source": level,
                           "java_compiler_args": ["-target", format!("1.{level}")]})
    };
    let pinned = |mut task: serde_json::Value, version: &str| {
        task["java_home"] = serde_json::json!(jdk(version));
        task
    };
    let none = serde_json::json!({});
    // Build system, module directory, build file, the module's compiler
    // settings, its one compilation's name and settings, and how many
    // of the two codes it reports.
    let cases = [
        // joda-time: the root module, unpinned, at 1.5.
        (
            "maven",
            ".",
            "pom.xml",
            Some(legacy(5)),
            "main",
            none.clone(),
            0,
        ),
        // cglib: a child module, unpinned, at 1.6.
        (
            "maven",
            "cglib",
            "cglib/pom.xml",
            Some(legacy(6)),
            "main",
            none,
            0,
        ),
        // reactive-streams-jvm: Gradle's JDK 8 compiles 1.6.
        (
            "gradle",
            "api",
            "api/build.gradle",
            None,
            "main",
            pinned(legacy(6), "8"),
            0,
        ),
        (
            "gradle",
            "api",
            "api/build.gradle",
            None,
            "main",
            pinned(legacy(6), "25"),
            2,
        ),
        // A test-only module with no options and no compiler at 7.
        ("maven", "it", "it/pom.xml", None, "test", legacy(7), 0),
        (
            "maven",
            "it",
            "it/pom.xml",
            None,
            "test",
            pinned(legacy(7), "25"),
            2,
        ),
    ];
    for (case, (build, path, descriptor, compiler, name, mut task, expected)) in
        cases.into_iter().enumerate()
    {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let source_root = if path == "." {
            "src".to_string()
        } else {
            format!("{path}/src")
        };
        std::fs::create_dir_all(root.join(&source_root)).unwrap();
        std::fs::write(root.join(descriptor), "").unwrap();
        std::fs::write(root.join(&source_root).join("A.java"), "class A {}").unwrap();
        task["name"] = serde_json::json!(name);
        task["source_roots"] = serde_json::json!([source_root]);
        task["scopes"] = serde_json::json!([]);
        let mut module = serde_json::json!({
            "id": format!(":m{case}"), "path": path,
            "source_roots": [{"path": source_root, "kind": "source", "language": "java"}],
            "compilations": [task]
        });
        if let Some(compiler) = compiler {
            module["compiler"] = compiler;
        }
        std::fs::create_dir(root.join(".vlie")).unwrap();
        let model =
            serde_json::json!({"version": 2, "build_system": build, "modules": [module]});
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let outcome = run_check(root, None, Some(1)).unwrap();
        let removed: Vec<_> = outcome
            .diagnostics
            .iter()
            .filter(|d| matches!(d.diagnostic.code(), "J33013" | "J33014"))
            .collect();
        assert_eq!(
            removed.len(),
            expected,
            "case {case}: {:?}",
            removed
                .iter()
                .map(|d| d.diagnostic.code())
                .collect::<Vec<_>>()
        );
        for diagnostic in removed {
            assert_eq!(diagnostic.path, Path::new(descriptor), "case {case}");
        }
    }
}

/// Two tasks can share every flag while only one compiler rejects them.
#[test]
fn legacy_options_follow_the_task_compiler_and_report_on_the_relative_pom() {
    let tmp = tempfile::tempdir_in(".").unwrap();
    let root = Path::new(".").join(tmp.path().file_name().unwrap());
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(root.join("pom.xml"), "").unwrap();
    for (dir, version) in [("main", 8), ("test", 25)] {
        std::fs::create_dir(root.join(dir)).unwrap();
        std::fs::write(
            root.join(dir).join("release"),
            format!("JAVA_VERSION=\"{version}\""),
        )
        .unwrap();
        std::fs::write(
            root.join(dir).join("A.java"),
            format!("package {dir}; class A {{}}"),
        )
        .unwrap();
    }
    let home = root.canonicalize().unwrap();
    for (compiler, expected) in [(None, 0), (Some(home.join("test")), 2)] {
        let model = serde_json::json!({
            "version": 2, "build_system": "maven",
            "modules": [{"id": ":app", "path": ".",
                "compiler": {"java_source": 7, "java_compiler_args": ["-target", "1.7"]},
                "source_roots": [
                    {"path": "main", "kind": "source", "language": "java"},
                    {"path": "test", "kind": "test", "language": "java"}
                ],
                "compilations": [
                    {"name": "main", "source_roots": ["main"], "scopes": [],
                     "java_home": home.join("main")},
                    {"name": "test", "source_roots": ["test"], "scopes": [],
                     "java_home": compiler}
                ]
            }]
        });
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let outcome = run_check(&root, None, Some(1)).unwrap();
        let errors: Vec<_> = outcome
            .diagnostics
            .iter()
            .filter(|d| matches!(d.diagnostic.code(), "J33013" | "J33014"))
            .collect();
        assert_eq!(errors.len(), expected, "compiler {compiler:?}");
        for error in errors {
            assert_eq!(error.path.as_os_str(), "pom.xml");
        }
    }
}

/// The Java 8 tests of httpcomponents-client import the Java 7 base
/// class of a multi-release archive while a Java 17 compilation reads
/// its Java 16 variant, and each compilation judges only the copy it
/// reads: a truncated copy is J04005 (REQ-4304) and one of a version its
/// compiler can't read J06009 (REQ-6040), for that compilation alone.
#[test]
fn multi_release_imports_use_the_compilations_own_class_files() {
    // The archives' inputs stay outside each workspace, which would
    // otherwise index them as sources.
    let inputs = tempfile::tempdir().unwrap();
    let build = inputs.path();
    let tool = |name: &str, args: &[&std::ffi::OsStr]| {
        std::process::Command::new(name)
            .current_dir(build)
            .args(args)
            .status()
    };
    // A release file alone would leave the Java 8 compiler reading
    // java.lang.Object from the host JDK's newer runtime image.
    std::fs::write(
        build.join("Object.java"),
        "package java.lang; public class Object {}",
    )
    .unwrap();
    let javac = tool(
        "javac",
        &["--release", "8", "-d", "runtime", "Object.java"].map(std::ffi::OsStr::new),
    );
    if javac.is_err() && std::env::var_os("CI").is_none() {
        return;
    }
    assert!(javac.unwrap().success());
    std::fs::write(build.join("manifest"), "Multi-Release: true\n\n").unwrap();
    let truncated = gate_class(51)[..8].to_vec();
    let cases = [
        (gate_class(51), gate_class(60), &[][..]),
        (
            truncated.clone(),
            gate_class(60),
            &[("legacy", "J04005")][..],
        ),
        (gate_class(51), truncated, &[("modern", "J04005")][..]),
        (gate_class(51), gate_class(70), &[("modern", "J06009")][..]),
    ];
    for (case, (base, versioned, expected)) in cases.into_iter().enumerate() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let classes = build.join(format!("classes{case}"));
        for (prefix, bytes) in [("", base), ("META-INF/versions/16", versioned)] {
            let dir = classes.join(prefix).join("com/example");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("Gate.class"), bytes).unwrap();
        }
        let gate = root.join("gate.jar");
        let rt = root.join("legacy/jre/lib/rt.jar");
        std::fs::create_dir_all(rt.parent().unwrap()).unwrap();
        let os = std::ffi::OsStr::new;
        for (args, contents) in [
            (
                vec![os("cfm"), gate.as_os_str(), os("manifest")],
                classes.as_os_str(),
            ),
            (vec![os("cf"), rt.as_os_str()], os("runtime")),
        ] {
            let args = [&args[..], &[os("-C"), contents, os(".")]].concat();
            assert!(tool("jar", &args).unwrap().success());
        }
        let mut modules = Vec::new();
        for (name, jdk, release) in [("legacy", 8, None), ("modern", 17, Some(17))] {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("release"), format!("JAVA_VERSION=\"{jdk}\"")).unwrap();
            std::fs::write(
                dir.join("Proxy.java"),
                format!(
                    "package {name};\nimport com.example.Gate;\nclass Proxy {{ Gate socket; }}"
                ),
            )
            .unwrap();
            modules.push(serde_json::json!({
                "id": name, "path": name,
                "source_roots": [{"path": name, "kind": "source", "language": "java"}],
                "dependencies": [{"id": "gate", "group": "g", "artifact": "gate",
                                  "version": "1", "path": gate, "scope": "compile"}],
                "compilations": [{"name": "main", "source_roots": [name],
                                  "scopes": ["compile"], "java_source": 8,
                                  "java_release": release, "java_home": dir}]
            }));
        }
        std::fs::create_dir(root.join(".vlie")).unwrap();
        let model =
            serde_json::json!({"version": 2, "build_system": "maven", "modules": modules});
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let outcome = run_check(root, None, Some(1)).unwrap();
        assert_eq!(outcome.files_indexed, 2, "case {case}");
        let errors: BTreeSet<(String, &str)> = outcome
            .diagnostics
            .iter()
            .filter(|d| d.severity == vlie_common::Severity::Error)
            .map(|d| {
                let module = d.path.iter().next().unwrap().to_string_lossy().into_owned();
                (module, d.diagnostic.code())
            })
            .collect();
        let expected: BTreeSet<(String, &str)> = expected
            .iter()
            .map(|&(module, code)| (module.to_string(), code))
            .collect();
        assert_eq!(errors, expected, "case {case}");
    }
}

/// REQ-9472: a compilation its build compiles with JDK 27's javac reads
/// class files up to major version 71 and one past it, as that javac
/// does, and still can't read one above.
#[test]
fn a_toolchain_jdk_reads_its_own_class_file_versions() {
    assert_eq!(gate_unreadable_on_toolchain(71, 27), Vec::<String>::new());
    assert_eq!(gate_unreadable_on_toolchain(72, 27), Vec::<String>::new());
    assert_eq!(gate_unreadable_on_toolchain(73, 27), ["J06009", "J06009"]);
}

/// BUG-1011 / REQ-9472: a compilation on an older toolchain JDK with
/// `--release 8` reads JDK classes from the detected JDK's `ct.sym`
/// without rejecting their host-JDK header version as `J06009` or
/// warning `J33045`, while still rejecting a dependency class file
/// newer than the toolchain's javac reads.
#[test]
fn older_toolchain_reads_ct_sym_release_without_version_rejection() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::create_dir_all(tmp.path().join("src/main/java/app")).unwrap();
    std::fs::write(
        tmp.path().join("src/main/java/app/Use.java"),
        "package app;\nimport com.example.Gate;\nclass Use {\n    String name = \"ok\";\n    Gate gate;\n}\n",
    )
    .unwrap();
    let home = tmp.path().join("jdk-11");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("release"), "JAVA_VERSION=\"11.0.28\"\n").unwrap();

    let check = |major: u16| -> Vec<String> {
        let classes = tmp.path().join(format!("deps-{major}/classes"));
        std::fs::create_dir_all(classes.join("com/example")).unwrap();
        std::fs::write(classes.join("com/example/Gate.class"), gate_class(major)).unwrap();
        let model = format!(
            r#"{{
  "version": 2,
  "build_system": "maven",
  "modules": [{{
"id": ":app",
"source_roots": [{{"path": "src/main/java", "kind": "source", "language": "java"}}],
"dependencies": [{{
  "id": "gate", "group": "g", "artifact": "gate", "version": "1",
  "path": "{}", "scope": "compile"
}}],
"compilations": [
  {{"name": "main", "source_roots": ["src/main/java"], "scopes": ["compile"],
    "java_release": 8, "java_home": "{}"}}
]
  }}]
}}"#,
            classes.display(),
            home.display()
        );
        std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
        std::fs::write(tmp.path().join(".vlie/project.json"), model).unwrap();

        let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
        outcome
            .diagnostics
            .iter()
            .filter(|d| d.path.ends_with("Use.java"))
            .filter(|d| {
                matches!(
                    d.diagnostic.kind,
                    DiagnosticKind::ClassFileUnreadable
                        | DiagnosticKind::ClassFileBigMajorVersion
                        | DiagnosticKind::UnresolvedImport
                )
            })
            .map(|d| d.diagnostic.code().to_string())
            .collect()
    };

    // Java 8 dependency class (major 52) and `ct.sym` JDK classes both
    // read cleanly under JDK 11's javac.
    assert_eq!(check(52), Vec::<String>::new());
    // A real Java 25 dependency class (major 69) is still rejected by JDK 11's javac.
    assert_eq!(check(69), ["J06009", "J06009"]);
}

/// BUG-1012: a module that patches `java.base` through per-compilation
/// `--patch-module` must receive `ModulePlacement::Patch` (no `J25016`),
/// and a sibling module with no edge to `java.base` must resolve string
/// literals, boxed primitives, `.class` literals, and implicit `Object`
/// supertypes to the JDK platform types rather than leaking the patched
/// module's `DeclOrigin::Source` `java.lang.*` declarations.
#[test]
fn per_compilation_patch_module_and_isolated_java_lang_identity() {
    let tmp = tempfile::TempDir::new().unwrap();
    let base_root = tmp.path().join("src/java.base/share/classes");
    let locale_root = tmp.path().join("src/jdk.localedata/share/classes");
    std::fs::create_dir_all(base_root.join("java/lang")).unwrap();
    std::fs::create_dir_all(locale_root.join("sun/text")).unwrap();
    std::fs::write(
        base_root.join("java/lang/Object.java"),
        "package java.lang;\npublic class Object {}\n",
    )
    .unwrap();
    std::fs::write(
        base_root.join("java/lang/String.java"),
        "package java.lang;\npublic final class String {}\n",
    )
    .unwrap();
    std::fs::write(
        locale_root.join("sun/text/MyBundle.java"),
        r#"package sun.text;
public class MyBundle {
Object[][] getContents() {
    Object o = "hello";
    Integer n = 42;
    Class<?> c = MyBundle.class;
    return new Object[][] { { "k", "v" }, { o, n }, { c, this } };
}
}
"#,
    )
    .unwrap();
    let model = serde_json::json!({
        "version": 2,
        "build_system": "openjdk",
        "module_edges_complete": true,
        "modules": [
            {
                "id": "java.base",
                "source_roots": [{
                    "path": base_root.display().to_string(),
                    "kind": "source",
                    "language": "java"
                }],
                "compilations": [{
                    "name": "main",
                    "source_roots": [base_root.display().to_string()],
                    "scopes": [],
                    "java_source": 17,
                    "java_compiler_args": [
                        "--patch-module",
                        format!("java.base={}", base_root.display())
                    ]
                }]
            },
            {
                "id": "jdk.localedata",
                "source_roots": [{
                    "path": locale_root.display().to_string(),
                    "kind": "source",
                    "language": "java"
                }],
                "compilations": [{
                    "name": "main",
                    "source_roots": [locale_root.display().to_string()],
                    "scopes": [],
                    "java_source": 17,
                    "java_compiler_args": [
                        "--patch-module",
                        format!("jdk.localedata={}", locale_root.display())
                    ]
                }]
            }
        ]
    });
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::write(
        tmp.path().join(".vlie/project.json"),
        serde_json::to_string_pretty(&model).unwrap(),
    )
    .unwrap();

    let outcome = run_check(tmp.path(), None, Some(1)).unwrap();
    let errors: Vec<(String, String)> = outcome
        .diagnostics
        .iter()
        .filter(|d| d.severity == vlie_common::Severity::Error)
        .map(|d| {
            (
                d.path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                format!("{}: {}", d.diagnostic.code(), d.diagnostic.message()),
            )
        })
        .collect();
    assert_eq!(
        errors,
        Vec::<(String, String)>::new(),
        "expected zero errors in isolated patched OpenJDK-like modules"
    );
}

