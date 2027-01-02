// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_vfs::{ExclusionSet, walk_unignored_sources};

#[test]
fn review_generated_source_build_config_is_excluded_with_or_without_type() {
    let exclusions = ExclusionSet::new();
    let path = Path::new("target/generated-sources/model/build.gradle.kts");
    assert!(exclusions.is_excluded(path));
    assert!(exclusions.is_excluded_with_type(path, false));
}

#[test]
fn builtins_exclude_directories() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("build/test.txt");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn builtins_exclude_target() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("target/debug/main");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn not_excluded_regular_file() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("src/Main.java");
    assert!(!exclusions.is_excluded(&path));
}

#[test]
fn is_build_config_java() {
    let exclusions = ExclusionSet::new();
    assert!(exclusions.is_build_config(&PathBuf::from("build.gradle")));
    assert!(exclusions.is_build_config(&PathBuf::from("build.gradle.kts")));
    assert!(exclusions.is_build_config(&PathBuf::from("settings.gradle")));
    assert!(exclusions.is_build_config(&PathBuf::from("settings.gradle.kts")));
    assert!(exclusions.is_build_config(&PathBuf::from("pom.xml")));
    assert!(exclusions.is_build_config(&PathBuf::from("gradle.properties")));
    assert!(!exclusions.is_build_config(&PathBuf::from("Main.java")));
}

/// Regression: a Gradle "precompiled script plugin" — any arbitrarily
/// named `*.gradle.kts`/`*.gradle` file, conventionally under
/// `buildSrc/src/main/kotlin/` (or `groovy/`) — is still a Gradle build
/// script, not application source, even though its name doesn't match
/// the two canonically-rooted `build.gradle(.kts)`/`settings.gradle
/// (.kts)` names. Matching only those two left mockito's
/// `buildSrc/.../mockito.java-conventions.gradle.kts` (and 14 sibling
/// convention scripts) indexed as ordinary Kotlin source, whose
/// top-level statements are not valid outside script mode — reporting
/// hundreds of "this token cannot start a declaration" (K01020).
#[test]
fn is_build_config_recognizes_arbitrarily_named_precompiled_script_plugins() {
    let exclusions = ExclusionSet::new();
    assert!(exclusions.is_build_config(&PathBuf::from(
        "buildSrc/src/main/kotlin/mockito.java-conventions.gradle.kts"
    )));
    assert!(
        exclusions.is_build_config(&PathBuf::from("buildSrc/src/main/groovy/my-plugin.gradle"))
    );
    assert!(exclusions.is_excluded(&PathBuf::from(
        "buildSrc/src/main/kotlin/mockito.java-conventions.gradle.kts"
    )));
}

/// Regression test: `is_build_config` existed with its own tests but was
/// never actually consulted by `is_excluded`/`is_excluded_with_type` — a
/// `build.gradle.kts`/`settings.gradle.kts` build script (recognized as
/// indexable Kotlin/Groovy *source* purely by file extension) was
/// analyzed like ordinary application code wherever a source walk
/// reached it directly (not nested under an already-excluded directory),
/// flooding results with diagnostics from Gradle's own DSL extensions
/// vlie has no model for — a false-positive source, not a real project
/// bug.
#[test]
fn is_excluded_treats_build_scripts_as_excluded() {
    let exclusions = ExclusionSet::new();
    assert!(exclusions.is_excluded(&PathBuf::from("build.gradle.kts")));
    assert!(exclusions.is_excluded(&PathBuf::from("settings.gradle.kts")));
    assert!(exclusions.is_excluded(&PathBuf::from("submodule/build.gradle")));
    assert!(exclusions.is_excluded_with_type(&PathBuf::from("build.gradle.kts"), false));
    assert!(!exclusions.is_excluded(&PathBuf::from("src/Main.java")));
}

#[test]
fn glob_match_directory_pattern() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("node_modules/package/index.js");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn directory_patterns_match_complete_components() {
    let exclusions = ExclusionSet::new();
    for name in ["bin", "out", "build", "target"] {
        for source in ["A.java", "B.kt"] {
            let excluded = PathBuf::from(name).join(source);
            let included = PathBuf::from(format!(".tmp123{name}")).join(source);
            assert!(exclusions.is_excluded(&excluded));
            assert!(!exclusions.is_excluded(&included), "{included:?}");
            assert!(!exclusions.is_excluded_with_type(&included, false));
        }
    }
    assert!(exclusions.prunes_dir(Path::new("bin")));
    assert!(!exclusions.prunes_dir(Path::new(".tmp123bin")));
}

#[test]
fn is_excluded_with_type_file() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("src/Main.java");
    assert!(!exclusions.is_excluded_with_type(&path, false));
}

#[test]
fn is_excluded_with_type_directory() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("build/file.txt");
    assert!(exclusions.is_excluded_with_type(&path, true));
}

#[test]
fn exclude_jar_files() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("lib/something.jar");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn exclude_class_files() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("target/classes/Main.class");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn exclude_gradle_directory() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from(".gradle/8.5/fileChanges");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn exclude_idea_directory() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from(".idea/modules.xml");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn exclude_git_directory() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from(".git/config");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn exclude_vlie_directory() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from(".vlie/cache");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn default_exclusion_set() {
    let exclusions = ExclusionSet::new();
    let path = PathBuf::from("node_modules/lodash/index.js");
    assert!(exclusions.is_excluded(&path));
}

#[test]
fn generated_source_root_directory_itself_is_not_excluded() {
    let exclusions = ExclusionSet::new();
    let tmp = tempfile::tempdir().unwrap();
    for dir in vlie_core::GENERATED_SOURCE_DIRS {
        let trimmed = dir.trim_end_matches('/');
        assert!(!exclusions.is_excluded_with_type(Path::new(trimmed), true));
        assert!(!exclusions.prunes_dir(Path::new(trimmed)));

        let nested = tmp.path().join(trimmed);
        std::fs::create_dir_all(&nested).unwrap();
        assert!(!exclusions.is_excluded(&nested), "{nested:?}");
        assert!(!exclusions.is_excluded_with_type(&nested, true));
        assert!(!exclusions.prunes_dir(&nested));
    }

    // Build output roots are excluded as directories but not pruned, while
    // compiled-output subdirectories are both excluded and pruned.
    for root in ["target", "build"] {
        assert!(exclusions.is_excluded_with_type(Path::new(root), true));
        assert!(!exclusions.prunes_dir(Path::new(root)));
        let classes = PathBuf::from(root).join("classes");
        assert!(exclusions.is_excluded_with_type(&classes, true));
        assert!(exclusions.prunes_dir(&classes));
    }
}

#[test]
fn walk_unignored_sources_preserves_error_kind() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    let err = walk_unignored_sources(&missing).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let locked = dir.path().join("locked");
        std::fs::create_dir(&locked).unwrap();
        let orig = locked.metadata().unwrap().permissions();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let denied = std::fs::read_dir(&locked).is_err();
        let result = walk_unignored_sources(&locked);
        std::fs::set_permissions(&locked, orig).unwrap();
        if denied {
            assert_eq!(
                result.unwrap_err().kind(),
                std::io::ErrorKind::PermissionDenied
            );
        }
    }
}

#[test]
fn failed_source_walk_logs_completed_count() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("missing");
    let log = tempfile::NamedTempFile::new().unwrap();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.reopen().unwrap())
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        assert!(walk_unignored_sources(&root).is_err());
    });
    let stderr = std::fs::read_to_string(log.path()).unwrap();
    let fields = format!(
        "walk_unignored_sources{{stage=\"vfs_scan\" root={} file_count=0}}",
        root.display()
    );
    assert!(
        stderr
            .lines()
            .any(|line| line.contains(&fields) && line.contains("close")),
        "{stderr}"
    );
}

#[test]
fn walk_unignored_sources_honors_gitignore_and_builtins() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join(".gitignore"), "gen/\n").unwrap();
    for rel in [
        "build.gradle.kts",
        "src/layout/Panel.java",
        "src/A.java",
        "src/B.kt",
        "src/c.kts",
        "gen/G.java",
        "target/T.java",
        "target/generated-sources/Generated.java",
        "README.md",
    ] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    let found: Vec<PathBuf> = walk_unignored_sources(root)
        .unwrap()
        .into_iter()
        .map(|(path, _)| path.strip_prefix(root).unwrap().to_path_buf())
        .collect();
    assert_eq!(
        found,
        vec![
            PathBuf::from("build.gradle.kts"),
            PathBuf::from("src/A.java"),
            PathBuf::from("src/B.kt"),
            PathBuf::from("src/c.kts"),
            PathBuf::from("src/layout/Panel.java"),
        ]
    );
}

#[test]
fn walk_unignored_sources_lets_the_nearest_ignore_rule_decide() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for rel in ["sub/Kept.java", "sub/Dropped.java", "sub/deep/Other.java"] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    // The ancestor's rules apply below a root that doesn't hold them,
    // and a nearer file takes one of them back.
    std::fs::write(root.join(".gitignore"), "\u{feff}*.java\n").unwrap();
    std::fs::write(root.join("sub/.gitignore"), "!Kept.java\n").unwrap();
    let found: Vec<PathBuf> = walk_unignored_sources(&root.join("sub"))
        .unwrap()
        .into_iter()
        .map(|(path, _)| path.strip_prefix(root).unwrap().to_path_buf())
        .collect();
    assert_eq!(found, vec![PathBuf::from("sub/Kept.java")]);
}

#[test]
fn nested_generated_source_descendants_remain_walkable() {
    let exclusions = ExclusionSet::new();
    for path in [
        "/p/build/generated/ksp/main/kotlin",
        "/p/target/generated-test-sources/annotations",
        "/p/target/generated-sources/apt/sub",
    ] {
        assert!(!exclusions.prunes_dir(Path::new(path)), "{path}");
    }
    for path in [
        "/p/build/generated-backup/ksp",
        "/p/target/generated-source/apt",
        "/p/build/classes/java",
    ] {
        assert!(exclusions.prunes_dir(Path::new(path)), "{path}");
    }
}

#[cfg(unix)]
#[test]
fn source_walk_does_not_follow_file_or_directory_symlinks() {
    let root = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let external = outside.path().join("External.kt");
    std::fs::write(&external, "class External").unwrap();
    std::os::unix::fs::symlink(&external, root.path().join("Alias.kt")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("dir")).unwrap();
    let own = root.path().join("Own.java");
    std::fs::write(&own, "class Own {}").unwrap();
    let paths = vlie_vfs::walk_unignored_sources(root.path()).unwrap();
    assert_eq!(paths, [(own, vlie_vfs::FileLanguage::Java)]);
}

#[cfg(unix)]
#[test]
fn unreadable_nested_directory_returns_its_io_error_when_access_is_denied() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let nested = tmp.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let original = nested.metadata().unwrap().permissions();
    std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o0)).unwrap();
    let denied = std::fs::read_dir(&nested).is_err();
    let result = walk_unignored_sources(tmp.path());
    std::fs::set_permissions(&nested, original).unwrap();
    if denied {
        assert_eq!(
            result.unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );
    } else {
        // Privileged test runners can read mode-000 directories. Verify
        // that the permitted walk still succeeds under that policy.
        assert!(result.unwrap().is_empty());
    }
}

#[cfg(windows)]
#[test]
fn windows_path_components_apply_exclusions_and_generated_exceptions() {
    let exclusions = ExclusionSet::new();
    assert!(exclusions.prunes_dir(Path::new(r"C:\w\target\classes")));
    assert!(!exclusions.prunes_dir(Path::new(r"C:\w\target\generated-sources\apt")));
    assert!(!exclusions.is_excluded(Path::new(r"C:\w\targeting\A.java")));
}
