// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;

use std::collections::BTreeSet;
use std::{fs, io::Write as _, path::Path};
use vlie_runtime::filesystem;
use vlie_salsa::ExtensionHost as _;
use vlie_workspace_extensions::{ConfigNames, ExtensionTrust, collect_extensions, collect_scripts};

#[test]
fn confined_extension_reads_refuse_ungranted_paths_and_imports() {
    let workspace = tempfile::tempdir().unwrap();
    let outside_temp = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let outside = outside_temp.path().canonicalize().unwrap();
    let granted_temp = tempfile::tempdir().unwrap();
    let granted = granted_temp.path().canonicalize().unwrap();
    filesystem::install(root.clone(), vec![granted.clone()]).unwrap();
    let source = root.join("A.java");
    fs::write(&source, "old").unwrap();
    // Extension and fingerprint readers share the same boundary.
    assert_eq!(
        vlie_workspace_extensions::read_source_file(&source).unwrap(),
        "old"
    );
    assert!(
        vlie_workspace_extensions::read_source_file(&root)
            .unwrap_err()
            .contains("isn't a regular file")
    );
    let external = outside.join("outside.star");
    fs::write(&external, "secret").unwrap();
    assert!(vlie_workspace_extensions::read_source_file(&external).is_err());
    let link = root.join("linked");
    link_dir(outside_temp.path(), &workspace.path().join("linked")).unwrap();
    assert!(vlie_workspace_extensions::read_source_file(&link.join("outside.star")).is_err());
    fs::write(
        outside.join("lombok.config"),
        "lombok.addLombokGeneratedAnnotation = true",
    )
    .unwrap();
    fs::write(
        root.join("lombok.config"),
        format!("import {}", external.display()),
    )
    .unwrap();
    let config = vlie_workspace_extensions::read_extension_config(&root, &ConfigNames::bundled());
    assert_eq!(config.files.len(), 1);
    assert!(config.imported.is_empty());
    assert_eq!(
        config.watched_paths(),
        BTreeSet::from([root.join("lombok.config")])
    );

    // Missing authorized files stay watched; escaping names never enter the
    // watch set, including archives and paths containing a symlink.
    let jar = granted.join("config.jar");
    let mut zip = zip::ZipWriter::new(fs::File::create(&jar).unwrap());
    zip.start_file("base.config", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"from = archive\n").unwrap();
    zip.finish().unwrap();
    let outside_jar = outside.join("config.jar");
    fs::copy(&jar, &outside_jar).unwrap();
    let granted_config = granted.join("base.config");
    fs::write(&granted_config, "from = granted\n").unwrap();
    fs::write(
        root.join("lombok.config"),
        format!(
            concat!(
                "import {}\n",
                "import {}\n",
                "import {}!/base.config\n",
                "import {}!/base.config\n",
                "import {}\n",
                "import missing.config\n"
            ),
            external.display(),
            granted_config.display(),
            jar.display(),
            outside_jar.display(),
            link.join("outside.star").display()
        ),
    )
    .unwrap();
    let config = vlie_workspace_extensions::read_extension_config(&root, &ConfigNames::bundled());
    assert_eq!(
        config
            .imported
            .iter()
            .map(|file| file.text.as_ref())
            .collect::<Vec<_>>(),
        ["from = granted\n", "from = archive\n"]
    );
    assert_eq!(
        config.watched_paths(),
        BTreeSet::from([
            root.join("lombok.config"),
            granted_config,
            jar,
            root.join("missing.config")
        ])
    );

    // Exercise confined discovery before and after the extension directory
    // exists. File entries and directories without manifests are ignored.
    assert_eq!(
        ConfigNames::for_workspace(&root, ExtensionTrust::Trusted),
        ConfigNames::bundled()
    );
    let directory = root.join(".vlie/extensions");
    fs::create_dir_all(directory.join("z-plugin")).unwrap();
    fs::create_dir_all(directory.join("a-script")).unwrap();
    fs::create_dir_all(directory.join("empty")).unwrap();
    fs::write(directory.join("ignored.txt"), "not an extension").unwrap();
    fs::write(
        directory.join("z-plugin/vlie-extension.toml"),
        r#"
[extension]
id = "confined-plugin"
version = "0.1.0"
api = ">=1.0, <2.0"
kinds = ["plugin"]
[plugin]
entry = "main.star"
config = ["confined.config"]
[enable]
always = true
"#,
    )
    .unwrap();
    fs::write(
        directory.join("z-plugin/main.star"),
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();
    fs::write(
        directory.join("a-script/vlie-extension.toml"),
        r#"
[extension]
id = "confined-script"
version = "0.1.0"
api = ">=2.0, <3.0"
kinds = ["script"]
[script]
entry = "main.star"
name = "confined-script"
description = "A script"
"#,
    )
    .unwrap();
    fs::write(
        directory.join("a-script/main.star"),
        "def main(args):\n    return 1\n",
    )
    .unwrap();
    link_dir(&outside, &directory.join("escaping")).unwrap();
    assert!(ConfigNames::for_workspace(&root, ExtensionTrust::Trusted).contains("confined.config"));
    assert!(
        !ConfigNames::for_workspace(&root, ExtensionTrust::Untrusted).contains("confined.config")
    );
    let trusted = collect_extensions(&root, ExtensionTrust::Trusted);
    assert!(
        trusted
            .host
            .extensions()
            .iter()
            .any(|info| info.id == "confined-plugin")
    );
    assert_eq!(trusted.refused.len(), 1);
    assert!(trusted.refused[0].location.ends_with("escaping"));
    let untrusted = collect_extensions(&root, ExtensionTrust::Untrusted);
    assert_eq!(
        untrusted.skipped,
        [directory.join("a-script"), directory.join("z-plugin")]
    );
    assert!(
        !untrusted
            .host
            .extensions()
            .iter()
            .any(|info| info.id == "confined-plugin")
    );
    let scripts = collect_scripts(&root, ExtensionTrust::Trusted);
    assert!(scripts.scripts.contains_key("confined-script"));
    assert_eq!(scripts.refused.len(), 1);
    assert!(
        !collect_scripts(&root, ExtensionTrust::Untrusted)
            .scripts
            .contains_key("confined-script")
    );
}

#[cfg(unix)]
fn link_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn link_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("mklink failed"))
    }
}
