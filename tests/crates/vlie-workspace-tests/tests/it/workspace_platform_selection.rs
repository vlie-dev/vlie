// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::workspace_bootstrap_fixture::{java_module, project};
use std::path::PathBuf;
use vlie_workspace::bootstrap::{platform::*, resolve_modules};

#[test]
fn missing_toolchain_image_is_reported() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("release"), "JAVA_VERSION=\"99\"\n").unwrap();
    let (platform, warning) = PlatformCache::default().toolchain_platform(tmp.path(), Some(11));
    let warning = warning.expect("the declared alternate JDK has no runtime image");
    assert_eq!(warning.home, tmp.path());
    assert!(warning.reason.contains("lib/modules"), "{warning}");
    assert!(warning.reason.contains("jre/lib/rt.jar"), "{warning}");
    assert!(warning.to_string().contains("vlie sync --resync"));
    assert_eq!(
        platform,
        platform_view(Some(11))
            .map(|(path, release)| vlie_salsa::PlatformArchive { path, release })
    );
}

/// The release file is optional for selecting a readable runtime image.
#[test]
fn a_release_less_toolchain_with_a_readable_image_is_used() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    let image = lib.join("rt.jar");
    zip::ZipWriter::new(std::fs::File::create(&image).unwrap())
        .finish()
        .unwrap();

    let (platform, warning) = PlatformCache::default().toolchain_platform(tmp.path(), Some(8));
    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(
        platform,
        Some(vlie_salsa::PlatformArchive {
            path: image,
            release: None
        })
    );
}

#[test]
fn a_toolchain_platform_is_the_modules_system() {
    let archive = |path: &str, release: Option<u16>| vlie_salsa::PlatformArchive {
        path: PathBuf::from(path),
        release,
    };
    let workspace = archive("/jdk25/lib/modules", None);
    let parse = |args: &[&str]| {
        vlie_salsa::JavacOptions::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    };
    let jdk21_image = archive("/jdk21/lib/modules", None);
    let jdk21 = Some(&jdk21_image);
    let jdk25 = Some(&workspace);
    let toolchain = [jdk21, jdk21];
    assert_eq!(
        toolchain_system(parse(&["-source", "11"]), toolchain, Some(&workspace))
            .system
            .as_deref(),
        Some("/jdk21/lib/modules")
    );
    assert_eq!(
        toolchain_system(parse(&["-source", "11"]), [jdk25], Some(&workspace)).system,
        None
    );
    assert_eq!(
        toolchain_system(parse(&[]), [jdk21, jdk25], Some(&workspace)).system,
        None
    );
    assert_eq!(
        toolchain_system(parse(&["--system", "none"]), toolchain, Some(&workspace))
            .system
            .as_deref(),
        Some("none")
    );
    // ADR-0645: `ct.sym` at a release is `--release`'s view, no system.
    let release_17 = archive("/jdk25/lib/ct.sym", Some(17));
    assert_eq!(
        toolchain_system(parse(&[]), [Some(&release_17)], Some(&workspace)).system,
        None
    );
}

/// The JDK is read at a release only when every Java module compiles with
/// `--release`, at the highest of them, because one classpath serves all.
#[test]
fn jdk_view_release_needs_a_release_on_every_java_module() {
    let both = project(vec![
        java_module("a", Some(11), None),
        java_module("b", Some(17), Some(17)),
    ]);
    assert_eq!(
        jdk_view_release_across([&both], &mut PlatformCache::default()),
        Some(17)
    );

    let one_source_only = project(vec![
        java_module("a", Some(17), None),
        java_module("b", None, Some(17)),
    ]);
    assert_eq!(
        jdk_view_release_across([&one_source_only], &mut PlatformCache::default()),
        None
    );

    let empty = project(Vec::new());
    assert_eq!(
        jdk_view_release_across([&empty], &mut PlatformCache::default()),
        None
    );
}

/// javac 8 reads the whole boot class path before the class path, so the
/// archives beside `rt.jar` come before every dependency, and one that a
/// dependency list names as well keeps its boot position.
#[test]
fn jdk_8_boot_companions_come_before_the_class_path() {
    use vlie_project_model::{CompilationConfig, DependencyConfig};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let home = root.join("jdk");
    let lib = home.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::create_dir_all(root.join("app/src/main/java")).unwrap();
    let image = lib.join("rt.jar");
    let jce = lib.join("jce.jar");
    let jsse = lib.join("jsse.jar");
    let dep = root.join("crypto.jar");
    for jar in [&image, &jce, &jsse, &dep] {
        zip::ZipWriter::new(std::fs::File::create(jar).unwrap())
            .finish()
            .unwrap();
    }
    let mut module = java_module("app", None, Some(8));
    module.compilations = vec![CompilationConfig {
        name: "main".into(),
        source_roots: vec!["app/src/main/java".into()],
        scopes: vec!["compile".into()],
        java_home: Some(home.to_string_lossy().into_owned()),
        ..Default::default()
    }];
    module.dependencies = [&dep, &jce]
        .into_iter()
        .map(|path| DependencyConfig {
            id: path.to_string_lossy().into_owned(),
            group: "g".into(),
            artifact: "crypto".into(),
            version: "1".into(),
            classifier: None,
            path: path.to_string_lossy().into_owned(),
            source_path: None,
            scope: "compile".into(),
            direct: true,
        })
        .collect();
    vlie_sync_core::write_project_config(&root, &project(vec![module])).unwrap();
    let resolved = resolve_modules(&root);
    assert_eq!(resolved.synced_root_count, 1);
    let compilation = &resolved.modules[0].compilations["main"];
    assert_eq!(compilation.platform.as_ref().unwrap().path, image);
    assert_eq!(compilation.archives.as_deref().unwrap(), [jce, jsse, dep]);
}

#[test]
fn platform_cache_keeps_toolchain_warnings_per_language_level() {
    let dir = tempfile::tempdir().unwrap();
    let mut cache = PlatformCache::with_host_feature(Some(17));
    let old = cache.toolchain_platform(dir.path(), Some(11));
    assert_eq!(old.1.as_ref().unwrap().home, dir.path());

    // Repairing the feature metadata cannot revise an already inspected
    // selection during this scan. Distinct levels probe independently.
    std::fs::write(dir.path().join("release"), "JAVA_VERSION=\"17\"\n").unwrap();
    assert_eq!(cache.toolchain_platform(dir.path(), Some(11)), old);
    assert_eq!(cache.toolchain_platform(dir.path(), Some(17)), (None, None));
    assert_eq!(cache.toolchain_platform(dir.path(), None), (None, None));
}

/// A corrupt image at an alternate toolchain home reports the failed
/// archive, choosing the same fallback as an absent image.
#[test]
fn corrupt_toolchain_image_warns_and_falls_back() {
    let tmp = tempfile::tempdir().unwrap();
    let lib = tmp.path().join("lib");
    std::fs::create_dir(&lib).unwrap();
    std::fs::write(tmp.path().join("release"), "JAVA_VERSION=\"99\"\n").unwrap();
    let image = lib.join("rt.jar");
    std::fs::write(&image, "not a ZIP archive").unwrap();
    let (platform, warning) =
        PlatformCache::with_host_feature(Some(17)).toolchain_platform(tmp.path(), Some(11));
    let warning = warning.expect("the corrupt alternate JDK must be reported");
    assert_eq!(warning.home, tmp.path());
    assert!(!warning.reason.is_empty());
    assert!(!warning.reason.contains("no runtime image found"));
    assert_eq!(
        platform,
        platform_view(Some(11))
            .map(|(path, release)| vlie_salsa::PlatformArchive { path, release })
    );
}
