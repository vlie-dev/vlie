// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Platform archive selection across release-filtered, unrestricted,
//! preview-enabled, and multi-root Java compilations.

use vlie_salsa::VlieDatabase;

use super::*;

struct HostJdkFixture {
    home: PathBuf,
    feature: u8,
    ct_sym_8: PathBuf,
    host_image: PathBuf,
}

fn require_host_jdk_16_with_release_8() -> Option<HostJdkFixture> {
    let detected = vlie_stubs::detect_jdk();
    let detected_home = detected
        .path()
        .and_then(|p| p.ancestors().find(|dir| dir.join("release").is_file()))
        .map(Path::to_path_buf);
    let feature = detected_home
        .as_deref()
        .and_then(vlie_common::jdk_feature_version)
        .filter(|&v| v >= 16);
    let release_8_view = platform_view(Some(8));
    if vlie_common::testing::lacks(
        "a JDK 16+ with ct.sym release 8 (JAVA_HOME)",
        feature.is_some() && release_8_view.as_ref().is_some_and(|(_, r)| *r == Some(8)),
    ) {
        return None;
    }
    let (ct_sym_8, _) = release_8_view.unwrap();
    let (host_image, host_release) = platform_view(None).unwrap();
    assert_eq!(host_release, None);
    Some(HostJdkFixture {
        home: detected_home.unwrap(),
        feature: u8::try_from(feature.unwrap()).unwrap(),
        ct_sym_8,
        host_image,
    })
}

fn write_java(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn source_root(path: &str, kind: &str) -> vlie_project::sync::SourceRootConfig {
    vlie_project::sync::SourceRootConfig {
        path: path.to_string(),
        kind: kind.to_string(),
        language: Some("java".to_string()),
        generated: false,
        package_prefix: None,
        excludes: Vec::new(),
    }
}

fn compilation(
    name: &str,
    src_root: &str,
    scope: &str,
    depends_on: &[&str],
    java_release: Option<u8>,
    java_source: Option<u8>,
    java_compiler_args: Option<Vec<String>>,
    java_home: Option<String>,
) -> vlie_project::sync::CompilationConfig {
    vlie_project::sync::CompilationConfig {
        name: name.to_string(),
        source_roots: vec![src_root.to_string()],
        scopes: vec![scope.to_string()],
        depends_on: depends_on.iter().map(|s| (*s).to_string()).collect(),
        target_platform: Default::default(),
        kmp_depends_on: Vec::new(),
        kmp_variants: None,
        kmp_metadata_visibility: None,
        kmp_default_source_set: false,
        friend_compilations: Vec::new(),
        kotlin_compiler_args: None,
        java_release,
        java_source,
        java_compiler_args,
        java_compiler_command_line: false,
        java_home,
        java_output: None,
        other_outputs: Vec::new(),
        classpath: Vec::new(),
        source_filter: None,
        classpath_incomplete: false,
        generated_sources_incomplete: false,
    }
}

fn gradle_project(
    id: &str,
    module_release: Option<u8>,
    roots: Vec<vlie_project::sync::SourceRootConfig>,
    compilations: Vec<vlie_project::sync::CompilationConfig>,
) -> vlie_project::ProjectConfig {
    vlie_project::ProjectConfig {
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        version: vlie_project::sync::PROJECT_CONFIG_VERSION,
        synced_at: None,
        build_system: Some("gradle".to_string()),
        working_set: Vec::new(),
        modules: vec![vlie_project::ModuleConfig {
            dependency_refs: Vec::new(),
            id: id.to_string(),
            display_name: None,
            path: None,
            source_roots: roots,
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: Some(vlie_project::sync::CompilerConfig {
                java_release: module_release,
                java_source: None,
                java_target: None,
                kotlin_version: None,
                kotlin_api_version: None,
                kotlin_language_version: None,
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: Vec::new(),
                java_compiler_command_line: false,
                kotlin_compiler_args: Vec::new(),
            }),
            compilations,
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    }
}

fn platform_of(db: &VlieDatabase, module: &str, name: &str) -> Option<vlie_salsa::PlatformArchive> {
    let fc = db.file_compilations().unwrap();
    fc.compilations(db)
        .get(&vlie_salsa::CompilationId {
            module: smol_str::SmolStr::new(module),
            name: smol_str::SmolStr::new(name),
        })
        .and_then(|c| c.platform.clone())
}

/// Every error diagnostic on the indexed file ending in `suffix`, as
/// `(1-based line, code, message)`.
fn error_diagnostics_of(
    db: &VlieDatabase,
    vfs: &Vfs,
    suffix: &str,
) -> Vec<(usize, &'static str, String)> {
    let id = db
        .workspace()
        .unwrap()
        .files(db)
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).ends_with(suffix))
        .unwrap();
    let sf = db.lookup_file(id).unwrap();
    let text = sf.content(db);
    vlie_analysis::all_diagnostics(db, sf)
        .iter()
        .filter(|d| d.kind.default_severity() == vlie_common::Severity::Error)
        .map(|d| {
            let start = usize::from(d.range.start());
            let line = text[..start].bytes().filter(|&b| b == b'\n').count() + 1;
            (line, d.kind.code(), d.message().into_owned())
        })
        .collect()
}

/// REQ-9985, REQ-9714: a compilation that omits `--release` against the
/// same installed JDK as its release-8 siblings reads that JDK's full
/// runtime image, while its release-8 siblings stay filtered by `ct.sym`.
#[test]
fn unrestricted_test_compilation_retains_full_toolchain_apis_beside_release_8_main() {
    let Some(jdk) = require_host_jdk_16_with_release_8() else {
        return;
    };
    let home_str = jdk.home.to_string_lossy().into_owned();

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_java(
        root,
        "src/main/java/Lib.java",
        "public class Lib { public static String label() { return \"a\"; } }",
    );
    write_java(
        root,
        "src/testJava8/java/Java8NearMiss.java",
        "import java.nio.ByteBuffer;\n\
         import java.util.List;\n\
         class Java8NearMiss {\n\
             List<String> list() { return List.of(Lib.label()); }\n\
             ByteBuffer flip(ByteBuffer b) { return b.flip(); }\n\
         }\n",
    );
    write_java(
        root,
        "src/test/java/Use.java",
        "import java.nio.ByteBuffer;\n\
         import java.util.List;\n\
         class Use {\n\
             List<String> list() { return List.of(Lib.label()).stream().toList(); }\n\
             ByteBuffer flip(ByteBuffer b) { return b.flip(); }\n\
         }\n",
    );

    let config = gradle_project(
        ":",
        Some(8),
        vec![
            source_root("src/main/java", "source"),
            source_root("src/testJava8/java", "test"),
            source_root("src/test/java", "test"),
        ],
        vec![
            compilation(
                "main",
                "src/main/java",
                "main",
                &[],
                Some(8),
                None,
                None,
                Some(home_str.clone()),
            ),
            compilation(
                "testJava8",
                "src/testJava8/java",
                "test",
                &["main"],
                Some(8),
                None,
                None,
                Some(home_str.clone()),
            ),
            compilation(
                "test",
                "src/test/java",
                "test",
                &["main"],
                None,
                Some(jdk.feature),
                None,
                Some(home_str),
            ),
        ],
    );
    vlie_project::write_project_config(root, &config).unwrap();

    let scan = scan_classpath(&[root.to_path_buf()]);
    assert!(
        scan.0
            .iter()
            .any(|jar| jar.path == jdk.host_image && jar.release.is_none()),
        "unrestricted test compilation needs the full host runtime image in the classpath pool: {:?}",
        scan.0
    );
    assert!(
        scan.0
            .iter()
            .any(|jar| jar.path == jdk.ct_sym_8 && jar.release == Some(8)),
        "release-8 siblings still need ct.sym release 8 in the classpath pool: {:?}",
        scan.0
    );

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, root);
    let warnings = apply_classpath(&mut db, scan);
    assert!(warnings.is_empty(), "{warnings:?}");

    assert_eq!(
        platform_of(&db, ":", "main"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.ct_sym_8.clone(),
            release: Some(8),
        })
    );
    assert_eq!(
        platform_of(&db, ":", "testJava8"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.ct_sym_8,
            release: Some(8),
        })
    );
    assert_eq!(
        platform_of(&db, ":", "test"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.host_image,
            release: None,
        })
    );

    assert!(
        error_diagnostics_of(&db, &vfs, "Lib.java").is_empty(),
        "release-8 main library should be clean: {:?}",
        error_diagnostics_of(&db, &vfs, "Lib.java")
    );
    assert!(
        error_diagnostics_of(&db, &vfs, "Use.java").is_empty(),
        "unrestricted test compilation should see modern JDK APIs and covariant ByteBuffer.flip(): {:?}",
        error_diagnostics_of(&db, &vfs, "Use.java")
    );

    let java8_errors = error_diagnostics_of(&db, &vfs, "Java8NearMiss.java");
    assert!(
        java8_errors
            .iter()
            .any(|(line, code, _)| *line == 4 && *code == "J06005"),
        "release-8 testJava8 near miss must report J06005 on line 4 for List.of: {java8_errors:?}"
    );
    assert!(
        java8_errors.iter().any(|(line, code, msg)| {
            *line == 5 && *code == "J08001" && msg.contains("Buffer") && msg.contains("ByteBuffer")
        }),
        "release-8 testJava8 near miss must report J08001 Buffer->ByteBuffer type mismatch on line 5 for b.flip(): {java8_errors:?}"
    );
}

/// REQ-9714: an unrestricted sibling compilation without an explicit
/// `java_home` still reads the detected JDK's full runtime image beside a
/// release-8 sibling.
#[test]
fn unrestricted_compilation_without_java_home_retains_full_host_apis_beside_release_8_main() {
    let Some(jdk) = require_host_jdk_16_with_release_8() else {
        return;
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_java(
        root,
        "src/main/java/Java8NearMiss.java",
        "import java.util.List;\n\
         class Java8NearMiss { List<String> list() { return List.of(\"a\"); } }\n",
    );
    write_java(
        root,
        "src/test/java/Use.java",
        "import java.util.List;\n\
         class Use { List<String> list() { return List.of(\"a\").stream().toList(); } }\n",
    );

    let config = gradle_project(
        ":",
        Some(8),
        vec![
            source_root("src/main/java", "source"),
            source_root("src/test/java", "test"),
        ],
        vec![
            compilation(
                "main",
                "src/main/java",
                "main",
                &[],
                Some(8),
                None,
                None,
                None,
            ),
            compilation(
                "test",
                "src/test/java",
                "test",
                &[],
                None,
                Some(jdk.feature),
                None,
                None,
            ),
        ],
    );
    vlie_project::write_project_config(root, &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, root);
    let warnings = bootstrap_classpath_roots(&mut db, &[root.to_path_buf()]);
    assert!(warnings.is_empty(), "{warnings:?}");

    assert_eq!(
        platform_of(&db, ":", "main"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.ct_sym_8,
            release: Some(8),
        })
    );
    assert_eq!(
        platform_of(&db, ":", "test"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.host_image,
            release: None,
        })
    );
    assert!(
        error_diagnostics_of(&db, &vfs, "Use.java").is_empty(),
        "unrestricted test compilation should see modern JDK APIs: {:?}",
        error_diagnostics_of(&db, &vfs, "Use.java")
    );
    assert!(
        error_diagnostics_of(&db, &vfs, "Java8NearMiss.java")
            .iter()
            .any(|(line, code, _)| *line == 2 && *code == "J06005"),
        "release-8 main near miss must still report J06005 on line 2 for List.of: {:?}",
        error_diagnostics_of(&db, &vfs, "Java8NearMiss.java")
    );
}

/// Sibling of REQ-9985: a compilation with `--release <host> --enable-preview`
/// beside a release-8 sibling reads the host runtime image rather than
/// `ct.sym`, and does not synthesize a foreign `--system` option.
#[test]
fn preview_compilation_on_host_jdk_uses_runtime_image_beside_release_8_sibling() {
    let Some(jdk) = require_host_jdk_16_with_release_8() else {
        return;
    };

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    write_java(root, "src/main/java/Lib.java", "public class Lib {}");
    write_java(root, "src/preview/java/Preview.java", "class Preview {}");

    let config = gradle_project(
        ":",
        Some(8),
        vec![
            source_root("src/main/java", "source"),
            source_root("src/preview/java", "source"),
        ],
        vec![
            compilation(
                "main",
                "src/main/java",
                "main",
                &[],
                Some(8),
                None,
                None,
                None,
            ),
            compilation(
                "preview",
                "src/preview/java",
                "main",
                &[],
                Some(jdk.feature),
                None,
                Some(vec!["--enable-preview".to_string()]),
                None,
            ),
        ],
    );
    assert_eq!(jdk_view_release(&config), None);
    vlie_project::write_project_config(root, &config).unwrap();

    let scan = scan_classpath(&[root.to_path_buf()]);
    assert!(
        scan.0
            .iter()
            .any(|jar| jar.path == jdk.host_image && jar.release.is_none()),
        "preview compilation on host JDK needs the host runtime image: {:?}",
        scan.0
    );
    assert!(
        scan.0
            .iter()
            .any(|jar| jar.path == jdk.ct_sym_8 && jar.release == Some(8)),
        "release-8 sibling needs ct.sym release 8: {:?}",
        scan.0
    );

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, root);
    let warnings = apply_classpath(&mut db, scan);
    assert!(warnings.is_empty(), "{warnings:?}");

    assert_eq!(
        platform_of(&db, ":", "main"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.ct_sym_8,
            release: Some(8),
        })
    );
    assert_eq!(
        platform_of(&db, ":", "preview"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.host_image,
            release: None,
        })
    );

    let preview_file = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).ends_with("Preview.java"))
        .unwrap();
    assert_eq!(
        vlie_salsa::javac_options_of(&db, preview_file).system,
        None,
        "host runtime image must not synthesize a foreign --system option"
    );
}

/// Multi-root workspace: when the first modeled root is release-8 filtered and
/// a later root has an unrestricted Java compilation, `scan_classpath` keeps
/// the host runtime image as the default (first) archive in the pool while
/// preserving each root's compilation platform.
#[test]
fn multi_root_workspace_keeps_runtime_image_default_when_later_root_is_unrestricted() {
    let Some(jdk) = require_host_jdk_16_with_release_8() else {
        return;
    };

    let tmp_a = tempfile::TempDir::new().unwrap();
    let root_a = tmp_a.path();
    write_java(
        root_a,
        "src/main/java/Legacy.java",
        "import java.util.List;\n\
         class Legacy { List<String> list() { return List.of(\"a\"); } }\n",
    );
    let config_a = gradle_project(
        ":legacy",
        Some(8),
        vec![source_root("src/main/java", "source")],
        vec![compilation(
            "main",
            "src/main/java",
            "main",
            &[],
            Some(8),
            None,
            None,
            None,
        )],
    );
    vlie_project::write_project_config(root_a, &config_a).unwrap();

    let tmp_b = tempfile::TempDir::new().unwrap();
    let root_b = tmp_b.path();
    write_java(
        root_b,
        "src/main/java/Modern.java",
        "import java.util.List;\n\
         class Modern { List<String> list() { return List.of(\"a\").stream().toList(); } }\n",
    );
    let config_b = gradle_project(
        ":modern",
        None,
        vec![source_root("src/main/java", "source")],
        vec![compilation(
            "main",
            "src/main/java",
            "main",
            &[],
            None,
            Some(jdk.feature),
            None,
            None,
        )],
    );
    vlie_project::write_project_config(root_b, &config_b).unwrap();

    let roots = [root_a.to_path_buf(), root_b.to_path_buf()];
    let scan = scan_classpath(&roots);
    assert_eq!(
        scan.0.first().map(|j| (&j.path, j.release)),
        Some((&jdk.host_image, None)),
        "multi-root workspace default archive must be the host runtime image when a later root is unrestricted: {:?}",
        scan.0
    );
    assert!(
        scan.0
            .iter()
            .any(|jar| jar.path == jdk.ct_sym_8 && jar.release == Some(8)),
        "release-8 root still needs ct.sym release 8 in the classpath pool: {:?}",
        scan.0
    );

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, root_a);
    bootstrap_workspace(&mut db, &mut vfs, root_b);
    let warnings = apply_classpath(&mut db, scan);
    assert!(warnings.is_empty(), "{warnings:?}");

    assert_eq!(
        platform_of(&db, ":legacy", "main"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.ct_sym_8,
            release: Some(8),
        })
    );
    assert_eq!(
        platform_of(&db, ":modern", "main"),
        Some(vlie_salsa::PlatformArchive {
            path: jdk.host_image,
            release: None,
        })
    );
    assert!(
        error_diagnostics_of(&db, &vfs, "Modern.java").is_empty(),
        "unrestricted later root should see modern JDK APIs: {:?}",
        error_diagnostics_of(&db, &vfs, "Modern.java")
    );
    assert!(
        error_diagnostics_of(&db, &vfs, "Legacy.java")
            .iter()
            .any(|(line, code, _)| *line == 2 && *code == "J06005"),
        "release-8 first root must still report J06005 for List.of: {:?}",
        error_diagnostics_of(&db, &vfs, "Legacy.java")
    );
}
