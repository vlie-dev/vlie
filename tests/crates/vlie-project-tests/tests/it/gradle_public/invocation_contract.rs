// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_sync_core::SyncOptions;
use vlie_test_support::lacks;
use super::sync_gradle;

/// Two Gradle tests seeded from the same prepared read-only store each
/// run in their own writable home, cannot see each other's state or the
/// user's home, and leave the read-only store untouched.
#[test]
fn two_gradle_tests_do_not_see_each_others_state() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let base = tmp.path().canonicalize().unwrap();

    let store = base.join("ro-store");
    std::fs::create_dir_all(&store).unwrap();
    let marker = store.join("seed-marker.txt");
    std::fs::write(&marker, "from-store").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut file_perms = std::fs::metadata(&marker).unwrap().permissions();
        file_perms.set_mode(0o444);
        std::fs::set_permissions(&marker, file_perms).unwrap();
        let mut dir_perms = std::fs::metadata(&store).unwrap().permissions();
        dir_perms.set_mode(0o555);
        std::fs::set_permissions(&store, dir_perms).unwrap();
    }

    let user_home = base.join("user-gradle-home");
    std::fs::create_dir_all(&user_home).unwrap();
    std::fs::write(user_home.join("user-secret.txt"), "host-state").unwrap();

    let write_project = |dir: &Path, settings: &str| {
        std::fs::create_dir_all(dir.join("src/main/java/p")).unwrap();
        std::fs::write(dir.join("settings.gradle"), settings).unwrap();
        std::fs::write(dir.join("build.gradle"), "plugins { id 'java' }\n").unwrap();
        std::fs::write(
            dir.join("src/main/java/p/A.java"),
            "package p; class A {}\n",
        )
        .unwrap();
    };

    let root_a = base.join("project-a");
    let root_b = base.join("project-b");
    write_project(
        &root_a,
        "rootProject.name = 'project-a'\n\
         assert gradle.gradleUserHomeDir.canonicalFile == new File(settingsDir.canonicalFile, '.gradle-home')\n\
         assert System.getenv('GRADLE_RO_DEP_CACHE') == null\n\
         assert new File(gradle.gradleUserHomeDir, 'seed-marker.txt').text == 'from-store'\n\
         assert !new File(gradle.gradleUserHomeDir, 'user-secret.txt').exists()\n\
         new File(gradle.gradleUserHomeDir, 'state-from-a.txt').text = 'only-in-a'\n",
    );
    write_project(
        &root_b,
        "rootProject.name = 'project-b'\n\
         assert gradle.gradleUserHomeDir.canonicalFile == new File(settingsDir.canonicalFile, '.gradle-home')\n\
         assert System.getenv('GRADLE_RO_DEP_CACHE') == null\n\
         assert new File(gradle.gradleUserHomeDir, 'seed-marker.txt').text == 'from-store'\n\
         assert !new File(gradle.gradleUserHomeDir, 'state-from-a.txt').exists()\n\
         assert !new File(gradle.gradleUserHomeDir, 'user-secret.txt').exists()\n\
         new File(gradle.gradleUserHomeDir, 'state-from-b.txt').text = 'only-in-b'\n",
    );

    // Seed both test homes from the same read-only store.
    vlie_test_support::seed_gradle_user_home_from(&store, &root_a.join(".gradle-home")).unwrap();
    vlie_test_support::seed_gradle_user_home_from(&store, &root_b.join(".gradle-home")).unwrap();

    let make_env = || -> vlie_sync_core::SyncEnvironment {
        std::env::vars_os()
            .chain([
                (
                    std::ffi::OsString::from("GRADLE_USER_HOME"),
                    user_home.as_os_str().to_os_string(),
                ),
                (
                    std::ffi::OsString::from("GRADLE_RO_DEP_CACHE"),
                    user_home.as_os_str().to_os_string(),
                ),
            ])
            .collect()
    };

    let mut options_a = SyncOptions::new(root_a.clone()).with_environment(make_env());
    options_a.offline = true;
    sync_gradle(&root_a, &options_a).unwrap();

    let mut options_b = SyncOptions::new(root_b.clone()).with_environment(make_env());
    options_b.offline = true;
    sync_gradle(&root_b, &options_b).unwrap();

    assert!(root_a.join(".gradle-home/state-from-a.txt").is_file());
    assert!(!root_a.join(".gradle-home/state-from-b.txt").exists());
    assert!(root_b.join(".gradle-home/state-from-b.txt").is_file());
    assert!(!root_b.join(".gradle-home/state-from-a.txt").exists());
    assert!(!store.join("state-from-a.txt").exists());
    assert!(!store.join("state-from-b.txt").exists());
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "from-store");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut dir_perms = std::fs::metadata(&store).unwrap().permissions();
        dir_perms.set_mode(0o755);
        std::fs::set_permissions(&store, dir_perms).unwrap();
        let mut file_perms = std::fs::metadata(&marker).unwrap().permissions();
        file_perms.set_mode(0o644);
        std::fs::set_permissions(&marker, file_perms).unwrap();
    }
}
