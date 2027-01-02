// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/// Every place a configuration can come from is named, the missing ones
/// too, and none once the directory has a configuration of its own.
#[test]
fn inherited_configuration_places_end_at_the_directorys_own() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("group/app");
    std::fs::create_dir_all(&root).unwrap();
    let user = base.path().join("home/config.toml");
    let places =
        || vlie_project_model::config::inherited_config_files_with_user(&root, Some(user.clone()));
    let expected: Vec<_> = root
        .ancestors()
        .skip(1)
        .map(|above| above.join(vlie_project_model::config::CONFIG_FILE_NAME))
        .chain([user.clone()])
        .collect();
    assert_eq!(places(), expected);
    // Which of them is there makes no difference.
    std::fs::write(
        base.path()
            .join(vlie_project_model::config::CONFIG_FILE_NAME),
        "",
    )
    .unwrap();
    assert_eq!(places(), expected);
    std::fs::write(root.join(vlie_project_model::config::CONFIG_FILE_NAME), "").unwrap();
    assert!(places().is_empty());
}

use std::fs;

use std::path::Path;
use vlie_core::JavaVersion;
use vlie_project_model::config::*;

#[test]
fn user_configuration_keys_match_project_schema() {
    // Compare the schema declarations directly so the production parser
    // needs no test-only deserializer entry point.
    let source = include_str!("../../../../../crates/workspace/vlie-project-model/src/config.rs");
    let syntax = syn::parse_file(source).unwrap();
    let mut keys = Vec::new();
    for item in syntax.items {
        let syn::Item::Struct(raw) = item else {
            continue;
        };
        if raw.ident != "RawSchemaProbe" && raw.ident != "RawConfig" {
            continue;
        }
        for field in raw.fields {
            // Renaming or flattening a field would change the serde schema.
            for attribute in field.attrs {
                if attribute.path().is_ident("serde") {
                    attribute
                        .parse_nested_meta(|meta| {
                            assert!(meta.path.is_ident("default"));
                            Ok(())
                        })
                        .unwrap();
                }
            }
            let name = field.ident.unwrap().to_string();
            if name != "daemon" {
                keys.push(name);
            }
        }
    }
    keys.sort_unstable();
    let mut expected = vlie_config::PROJECT_CONFIG_KEYS.to_vec();
    expected.sort_unstable();
    assert_eq!(keys, expected);

    for key in expected {
        let text = format!("{key} = false");
        assert!(parse(&text, Path::new(".vlie.toml")).is_err(), "{key}");
    }
}

#[test]
fn find_config_file_uses_user_file_after_ancestor_search() {
    let tmp = tempfile::TempDir::new().unwrap();
    let user = tmp.path().join("config.toml");
    fs::write(&user, "[project]\njava_version = 21").unwrap();
    // Keep the user path to check that an ancestor file supersedes it.
    assert_eq!(
        find_config_file_with_user(tmp.path(), Some(user.clone())),
        Some(user.clone())
    );
    let project = tmp.path().join(CONFIG_FILE_NAME);
    fs::write(&project, "").unwrap();
    assert_eq!(
        find_config_file_with_user(tmp.path(), Some(user)),
        Some(project)
    );
}

#[test]
fn parse_strips_utf8_bom_and_compares_user_config_canonically() {
    let parsed = parse(
        "\u{feff}[project]\njava_version = 17\n",
        Path::new(".vlie.toml"),
    )
    .unwrap();
    assert_eq!(parsed.project.java_version, Some(JavaVersion(17)));

    let tmp = tempfile::TempDir::new().unwrap();
    let file = tmp.path().join("config.toml");
    fs::write(&file, "").unwrap();
    let dotdot = tmp.path().join("sub/../config.toml");
    fs::create_dir(tmp.path().join("sub")).unwrap();
    assert!(paths_refer_to_same_file(&file, &dotdot));
    #[cfg(unix)]
    {
        let link = tmp.path().join("config-link.toml");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(paths_refer_to_same_file(&file, &link));
    }
}
