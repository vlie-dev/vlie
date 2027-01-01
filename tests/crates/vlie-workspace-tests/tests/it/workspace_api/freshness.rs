// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_workspace::{BootstrapFingerprint, BootstrapSettings};

/// REQ-6222: an editor may name its folder by another path than the
/// canonical one, such as a symbolic link, or a Windows path without the
/// verbatim prefix. The inputs are the same files, so nothing changed.
#[test]
fn a_fingerprint_taken_through_another_path_of_the_root_is_current() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    std::fs::create_dir(&root).unwrap();
    let config = root.join(".vlie.toml");
    std::fs::write(&config, "[analysis]\njobs = 2\n").unwrap();
    #[cfg(unix)]
    let named = {
        let link = directory.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        link
    };
    #[cfg(not(unix))]
    let named = root.clone();
    assert_ne!(named, root.canonicalize().unwrap());

    let fingerprint = BootstrapFingerprint::before(&named);
    assert!(fingerprint.is_current(), "no input changed");
    std::fs::write(&config, "[analysis]\njobs = 3\n").unwrap();
    assert!(!fingerprint.is_current(), "the configuration changed");
}

/// REQ-6222: a command session stays warm between calls that name its
/// folder, or that folder's configuration, by different paths.
#[test]
fn bootstrap_settings_agree_across_the_paths_of_one_folder() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    std::fs::create_dir(&root).unwrap();
    let text = "[lint]\nexclude = [\"gen/**\"]\n";
    std::fs::write(root.join(".vlie.toml"), text).unwrap();
    #[cfg(unix)]
    let named = {
        let link = directory.path().join("link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        link
    };
    #[cfg(not(unix))]
    let named = root.clone();
    let canonical = root.canonicalize().unwrap();
    assert_ne!(named, canonical);

    let settings = BootstrapSettings::read(&canonical, None);
    assert!(settings == BootstrapSettings::read(&named, None));
    for folder in [&named, &canonical] {
        let config = folder.join(".vlie.toml");
        assert!(settings == BootstrapSettings::read(&canonical, Some(&config)));
        assert!(settings == BootstrapSettings::read(&named, Some(&config)));
    }

    // The same text in another folder has globs of that folder.
    let other = directory.path().join(".vlie.toml");
    std::fs::write(&other, text).unwrap();
    assert!(settings != BootstrapSettings::read(&canonical, Some(&other)));
}

/// REQ-6222: a configuration above two links to one folder can give each
/// of them path-scoped settings of its own.
#[cfg(unix)]
#[test]
fn bootstrap_settings_tell_links_apart_that_path_globs_do() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    let links = directory.path().join("links");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&links).unwrap();
    let (first, second) = (links.join("first"), links.join("second"));
    std::os::unix::fs::symlink(&root, &first).unwrap();
    std::os::unix::fs::symlink(&root, &second).unwrap();
    let agree = |text: &str| {
        std::fs::write(links.join(".vlie.toml"), text).unwrap();
        BootstrapSettings::read(&first, None) == BootstrapSettings::read(&second, None)
    };
    assert!(agree("[analysis]\njobs = 2\n"));
    assert!(!agree("[lint]\nexclude = [\"first/gen/**\"]\n"));

    // Another path of that configuration's folder tells nothing apart.
    let alias = directory.path().join("alias");
    std::os::unix::fs::symlink(&links, &alias).unwrap();
    let settings = BootstrapSettings::read(&first, None);
    let (named, config) = (alias.join("first"), alias.join(".vlie.toml"));
    assert!(settings == BootstrapSettings::read(&named, None));
    assert!(settings == BootstrapSettings::read(&first, Some(&config)));
    assert!(settings == BootstrapSettings::read(&named, Some(&links.join(".vlie.toml"))));
}

/// REQ-6222: a configuration above a symbolic link belongs to the folder
/// opened through the link, and so does the folder the link leads to.
#[cfg(unix)]
#[test]
fn a_fingerprint_follows_the_link_its_folder_was_named_by() {
    let directory = tempfile::tempdir().unwrap();
    let (first, second) = (directory.path().join("1"), directory.path().join("2"));
    let links = directory.path().join("links");
    for folder in [&first, &second, &links] {
        std::fs::create_dir(folder).unwrap();
    }
    let link = links.join("folder");
    std::os::unix::fs::symlink(&first, &link).unwrap();
    let config = links.join(".vlie.toml");
    std::fs::write(&config, "[analysis]\njobs = 2\n").unwrap();

    let fingerprint = BootstrapFingerprint::before(&link);
    assert!(fingerprint.is_current(), "no input changed");
    std::fs::write(&config, "[analysis]\njobs = 3\n").unwrap();
    assert!(!fingerprint.is_current(), "the configuration changed");

    let fingerprint = BootstrapFingerprint::before(&link);
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&second, &link).unwrap();
    assert!(!fingerprint.is_current(), "the link leads elsewhere");
}

#[test]
fn malformed_model_still_tracks_convention_changes_and_broken_config_edits() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie").join("project.json"), "not valid json").unwrap();
    let config = root.join(".vlie.toml");
    std::fs::write(&config, "[analysis\nbroken = 1\n").unwrap();

    let before = BootstrapSettings::read(root, Some(&config));

    // Adding a Maven descriptor changes convention detection even with a malformed model.
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    let after_pom = BootstrapSettings::read(root, Some(&config));
    assert!(before != after_pom);

    // Editing one invalid `.vlie.toml` into a different invalid `.vlie.toml` invalidates.
    std::fs::write(&config, "[analysis\nbroken = 2\n").unwrap();
    let after_config = BootstrapSettings::read(root, Some(&config));
    assert!(after_pom != after_config);
}
